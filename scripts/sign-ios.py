#!/usr/bin/env python3
"""Sign a Proxmark Studio device .app with a local development or Ad Hoc profile."""
import argparse
import datetime
import hashlib
import pathlib
import plistlib
import re
import shutil
import subprocess
import tempfile

def run(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE).stdout


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('app', type=pathlib.Path)
    parser.add_argument('profile', type=pathlib.Path)
    parser.add_argument('--bundle-id', required=True,
                        help='Bundle ID registered for your chosen profile')
    parser.add_argument('--identity', required=True,
                        help='40-character certificate SHA-1 from security find-identity')
    parser.add_argument('--output', type=pathlib.Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    require(not output.exists(), 'Output already exists; choose another filename.')
    require(output.parent.is_dir(), 'Output directory must already exist.')
    require(args.app.is_dir() and args.app.suffix == '.app', 'Select an extracted device .app.')
    identity = args.identity.replace(':', '').upper()
    require(re.fullmatch(r'[0-9A-F]{40}', identity), 'Use the certificate SHA-1, not its name.')
    require(re.fullmatch(r'[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+', args.bundle_id),
            'Invalid bundle ID.')

    profile = plistlib.loads(run('/usr/bin/security', 'cms', '-D', '-i', str(args.profile)))
    require('iOS' in profile.get('Platform', []), 'Choose an iOS profile.')
    require(profile['ExpirationDate'] > datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None),
            'The provisioning profile has expired.')
    require(profile.get('ProvisionedDevices') or profile.get('ProvisionsAllDevices'),
            'Choose a device-installable development or Ad Hoc profile, not an App Store profile.')
    allowed_certs = {hashlib.sha1(cert).hexdigest().upper()
                     for cert in profile.get('DeveloperCertificates', [])}
    require(identity in allowed_certs, 'This profile does not authorize the selected certificate.')
    identities = run('/usr/bin/security', 'find-identity', '-v', '-p', 'codesigning').decode()
    require(identity in identities.upper(),
            'Selected signing identity is unavailable. Install its certificate and private key locally, '
            'or generate a new certificate and matching profile in Xcode.')

    permitted = profile['Entitlements']
    prefix, separator, _ = permitted['application-identifier'].partition('.')
    require(separator and prefix in profile.get('ApplicationIdentifierPrefix', []),
            'Unexpected App ID prefix in profile.')
    app_id = prefix + '.' + args.bundle_id
    allowed_id = permitted['application-identifier']
    require(allowed_id == app_id or
            (allowed_id.endswith('*') and app_id.startswith(allowed_id[:-1])),
            'The chosen bundle ID is not authorized by this profile.')
    team = permitted['com.apple.developer.team-identifier']
    require(team in profile.get('TeamIdentifier', []), 'Unexpected team identifier in profile.')
    entitlements = {'application-identifier': app_id,
                    'com.apple.developer.team-identifier': team,
                    'get-task-allow': permitted.get('get-task-allow', False)}
    groups = permitted.get('keychain-access-groups', [])
    if any(g == app_id or (g.endswith('*') and app_id.startswith(g[:-1])) for g in groups):
        entitlements['keychain-access-groups'] = [app_id]

    print('Profile:', profile.get('Name'), flush=True)
    print('Application identifier:', app_id, flush=True)
    print('Ensure your iPhone UDID is covered by this profile before installing.', flush=True)
    with tempfile.TemporaryDirectory(prefix='proxmark-sign-') as directory:
        root = pathlib.Path(directory)
        app = root / 'Payload' / args.app.name
        shutil.copytree(args.app, app, symlinks=True)
        require(not any(path.is_symlink() for path in app.rglob('*')),
                'Unexpected symlink in app bundle.')
        require(not any(app.rglob('*.appex')) and not (app / 'Frameworks').exists(),
                'Unexpected nested code; use Xcode to sign nested bundles.')
        info_path = app / 'Info.plist'
        info = plistlib.loads(info_path.read_bytes())
        require('iPhoneOS' in info.get('CFBundleSupportedPlatforms', []), 'Expected an iOS device build.')
        for key in ('NSBluetoothAlwaysUsageDescription', 'NSLocalNetworkUsageDescription'):
            require(info.get(key), f'Missing usage description: {key}')
        info['CFBundleIdentifier'] = args.bundle_id
        info_path.write_bytes(plistlib.dumps(info, fmt=plistlib.FMT_BINARY))
        shutil.copyfile(args.profile, app / 'embedded.mobileprovision')
        entitlement_path = root / 'entitlements.plist'
        entitlement_path.write_bytes(plistlib.dumps(entitlements))
        run('/usr/bin/codesign', '--force', '--sign', identity, '--identifier', args.bundle_id,
            '--entitlements', str(entitlement_path), '--generate-entitlement-der', str(app))
        run('/usr/bin/codesign', '--verify', '--deep', '--strict', '--verbose=2', str(app))
        actual = plistlib.loads(run('/usr/bin/codesign', '--display', '--entitlements', '-',
                                   '--xml', str(app)))
        require(actual == entitlements, 'Signed entitlements differ from the requested entitlements.')
        require((app / 'embedded.mobileprovision').read_bytes() == args.profile.read_bytes(),
                'Embedded profile mismatch.')
        staged = root / 'signed.ipa'
        run('/usr/bin/ditto', '-c', '-k', '--keepParent', str(root / 'Payload'), str(staged))
        # Exclusive creation protects an existing output even if it appeared during signing.
        with output.open('xb') as destination, staged.open('rb') as source:
            shutil.copyfileobj(source, destination)
    print('Created:', output)
    print('Local signature verification passed; installation still requires a covered device and valid Apple trust.')


if __name__ == '__main__':
    main()
