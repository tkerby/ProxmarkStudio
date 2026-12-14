// Serialize workspace updates with the pinned client's command dispatcher.
// The standalone plugin does not expose its session mutex.
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const src = join(process.argv[2], 'src')
const bridge = join(src, 'bridge.rs')
const lib = join(src, 'lib.rs')
const source = readFileSync(bridge, 'utf8')
const api = readFileSync(lib, 'utf8')
const method = `
pub fn set_output_folder(path: &Path) -> Result<(), String> {
    extern "C" {
        fn setDefaultPath(kind: c_int, path: *const c_char) -> bool;
    }
    let path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    let _guard = lock();
    // savePaths_t in client/src/ui.h: spDefault, spDump, spTrace.
    for kind in 0..3 {
        if !unsafe { setDefaultPath(kind, path.as_ptr()) } {
            return Err("Could not update client save paths".into());
        }
    }
    Ok(())
}
`
const exportLine = '    pub use crate::bridge::set_output_folder;'
if (!source.includes('fn lock()') || !api.includes('pub mod client {')) {
  throw new Error('Review the client locking API for this plugin version')
}
if (!source.includes(method)) writeFileSync(bridge, source + method)
if (!api.includes(exportLine)) writeFileSync(lib, api.replace('pub mod client {', 'pub mod client {\n' + exportLine))
