// The pinned client gates file discovery on interpreter support. Keep its
// native search paths and listing format even in builds without Python.
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const path = join(process.argv[2], 'proxmark3/client/src/cmdscript.c')
const source = readFileSync(path, 'utf8')
const original = String.raw`#ifdef HAVE_PYTHON
    PrintAndLogEx(NORMAL, "\n" _YELLOW_("[ Python scripts ]"));
    return searchAndList(PYTHON_SCRIPTS_SUBDIR, ".py");
#else
    return ret;
#endif`
const updated = String.raw`#ifdef HAVE_PYTHON
    PrintAndLogEx(NORMAL, "\n" _YELLOW_("[ Python scripts ]"));
#else
    PrintAndLogEx(NORMAL, "\n" _YELLOW_("[ Python scripts - listing only, Python unavailable ]"));
#endif
    return searchAndList(PYTHON_SCRIPTS_SUBDIR, ".py");`

if (!source.includes(updated)) {
  if (!source.includes(original)) throw new Error('Review CmdScriptList for this plugin version')
  writeFileSync(path, source.replace(original, updated))
}
