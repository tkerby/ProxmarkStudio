use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[cfg(target_os = "ios")]
extern "C" {
    fn studio_workspace() -> *const std::ffi::c_char;
    fn studio_pending_folder() -> *const std::ffi::c_char;
    fn studio_finish_folder(commit: i32);
    fn studio_pick_workspace(reset: i32) -> i32;
}

#[cfg(target_os = "ios")]
fn selected_folder(_home: &Path) -> Option<PathBuf> {
    let path = unsafe { studio_workspace() };
    if path.is_null() {
        return None;
    }
    Some(PathBuf::from(
        unsafe { std::ffi::CStr::from_ptr(path) }.to_str().ok()?,
    ))
}

#[cfg(not(target_os = "ios"))]
fn selected_folder(home: &Path) -> Option<PathBuf> {
    fs::read_to_string(home.join("workspace.path"))
        .ok()
        .map(PathBuf::from)
}

fn output_folder(parent: &Path) -> std::io::Result<PathBuf> {
    if !parent.is_absolute() || !parent.is_dir() {
        return Err(std::io::Error::other("Storage location unavailable"));
    }
    let folder = if parent.ends_with("Proxmark Studio") {
        parent.to_owned()
    } else {
        parent.join("Proxmark Studio")
    };
    fs::create_dir_all(&folder)?;
    if folder.symlink_metadata()?.is_symlink() {
        return Err(std::io::Error::other(
            "Choose a folder without a workspace symlink",
        ));
    }
    Ok(folder)
}

pub fn initialize(
    app: &tauri::AppHandle,
    home: &Path,
) -> Result<(PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let internal = home.join(".proxmark3");
    let local = if cfg!(target_os = "ios") {
        app.path().document_dir()?
    } else {
        internal.clone()
    };
    let workspace = selected_folder(home)
        .and_then(|parent| output_folder(&parent).ok())
        .unwrap_or_else(|| local.clone());
    fs::create_dir_all(&workspace)?;
    configure_paths(&internal, &workspace)?;
    Ok((workspace, local))
}

// The embedded client loads these preferences on first open. Resolve the
// container anew on every launch because iOS can relocate it after updates.
fn configure_paths(internal: &Path, workspace: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let path = internal.join("preferences.json");
    if path.is_symlink() {
        return Err("Cannot update a symlinked preferences file".into());
    }
    let mut settings: serde_json::Map<String, serde_json::Value> = match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(settings) => settings,
            Err(_) => {
                // A truncated preferences file must not prevent startup.
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos();
                atomic_write(&internal.join(format!("preferences-{stamp}.bak")), &bytes)?;
                Default::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(error.into()),
    };
    settings.insert("FileType".into(), "settings".into());
    for key in [
        "file.default.savepath",
        "file.default.dumppath",
        "file.default.tracepath",
    ] {
        settings.insert(key.into(), serde_json::to_value(workspace)?);
    }
    atomic_write(&path, &serde_json::to_vec_pretty(&settings)?)?;
    Ok(())
}

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn copy_missing(source: &Path, target: &Path) -> std::io::Result<()> {
    if source.is_symlink() || target.is_symlink() {
        return Ok(());
    }
    if source.is_dir() {
        if target.exists() && !target.is_dir() {
            return Ok(());
        }
        fs::create_dir_all(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_missing(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else if source.is_file() && !target.exists() {
        let mut input = fs::File::open(source)?;
        let mut output = match fs::File::create_new(target) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
            Err(e) => return Err(e),
        };
        if let Err(e) = std::io::copy(&mut input, &mut output) {
            drop(output);
            let _ = fs::remove_file(target);
            return Err(e);
        }
    }
    Ok(())
}

pub fn seed_resources(internal: &Path, workspace: &Path) -> std::io::Result<()> {
    if internal == workspace {
        return Ok(());
    }
    for name in crate::resources::RESOURCE_DIRS {
        let source = internal.join(name);
        if !source.is_dir() {
            continue;
        }
        if workspace
            .canonicalize()?
            .starts_with(source.canonicalize()?)
        {
            return Err(std::io::Error::other(
                "Choose a folder outside the client resources",
            ));
        }
        copy_missing(&source, &workspace.join(name))?;
    }
    Ok(())
}

fn activate(state: &crate::state::AppState, parent: Option<&Path>) -> Result<(), String> {
    let next = match parent {
        Some(path) => output_folder(path).map_err(|e| e.to_string())?,
        None => state.local_workspace.clone(),
    };
    let mut current = state.workspace.lock().map_err(|e| e.to_string())?;
    if state.http.lock().map_err(|e| e.to_string())?.is_some() {
        return Err("Stop the workspace HTTP server before changing folders.".into());
    }
    seed_resources(&state.pm3_dir, &next).map_err(|e| e.to_string())?;
    configure_paths(&state.pm3_dir, &next).map_err(|e| e.to_string())?;
    let update = || -> Result<(), String> {
        tauri_plugin_proxmark3::client::set_output_folder(&next)?;
        #[cfg(not(target_os = "ios"))]
        {
            let path = state.home.join("workspace.path");
            if let Some(parent) = parent {
                atomic_write(&path, parent.to_string_lossy().as_bytes())
                    .map_err(|e| e.to_string())?;
            } else if path.exists() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };
    if let Err(error) = update() {
        let _ = configure_paths(&state.pm3_dir, &current);
        let _ = tauri_plugin_proxmark3::client::set_output_folder(&current);
        return Err(error);
    }
    *current = next;
    Ok(())
}

#[tauri::command]
pub async fn choose_workspace(app: tauri::AppHandle, reset: bool) -> Result<bool, String> {
    #[cfg(not(target_os = "ios"))]
    let parent = if reset {
        None
    } else {
        let Some(path) = crate::files::pick_export_directory().await? else {
            return Ok(false);
        };
        Some(PathBuf::from(path))
    };
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<crate::state::AppState>();
        #[cfg(target_os = "ios")]
        {
            static PICKER: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let _picker = PICKER
                .try_lock()
                .map_err(|_| "A folder picker is already open")?;
            match unsafe { studio_pick_workspace(i32::from(reset)) } {
                0 => return Ok(false),
                1 => (),
                _ => return Err("Could not access the selected folder.".into()),
            }
            let ptr = unsafe { studio_pending_folder() };
            let path = if ptr.is_null() {
                None
            } else {
                Some(PathBuf::from(
                    unsafe { std::ffi::CStr::from_ptr(ptr) }
                        .to_string_lossy()
                        .as_ref(),
                ))
            };
            let result = activate(&state, path.as_deref());
            unsafe { studio_finish_folder(i32::from(result.is_ok())) };
            result.map(|_| true)
        }
        #[cfg(not(target_os = "ios"))]
        activate(&state, parent.as_deref()).map(|_| true)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Older clients saved beside .proxmark3. Copy only known output formats on
// explicit request, leaving both original files and any collisions intact.
fn recover_outputs(home: &Path, workspace: &Path) -> std::io::Result<usize> {
    let mut count = 0;
    for source in [home.to_owned(), home.join(".proxmark3")] {
        if source == workspace {
            continue;
        }
        for item in fs::read_dir(source)? {
            let item = item?;
            let path = item.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !item.file_type()?.is_file()
                || name.starts_with('.')
                || name.eq_ignore_ascii_case("preferences.json")
                || !matches!(
                    extension.as_str(),
                    "bin"
                        | "json"
                        | "eml"
                        | "mfd"
                        | "pm3"
                        | "trace"
                        | "wav"
                        | "dic"
                        | "hex"
                        | "nfc"
                )
            {
                continue;
            }
            let target = workspace.join(name);
            let mut input = fs::File::open(&path)?;
            let mut output = match fs::File::create_new(&target) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            if let Err(error) =
                std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all())
            {
                drop(output);
                let _ = fs::remove_file(target);
                return Err(error);
            }
            count += 1;
        }
    }
    Ok(count)
}

#[tauri::command]
pub async fn recover_workspace(
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<usize, String> {
    let home = state.home.clone();
    let workspace = state.workspace();
    tauri::async_runtime::spawn_blocking(move || recover_outputs(&home, &workspace))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_and_recover_without_overwriting_existing_files() {
        let home = std::env::temp_dir().join(format!("studio-test-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let internal = home.join(".proxmark3");
        fs::create_dir(&internal).unwrap();
        let workspace = output_folder(&home).unwrap();
        let scripts = internal.join("pyscripts/examples");
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("example.py"), b"base").unwrap();
        seed_resources(&internal, &workspace).unwrap();
        let copy = workspace.join("pyscripts/examples/example.py");
        assert_eq!(fs::read(&copy).unwrap(), b"base");
        fs::write(&copy, b"edited").unwrap();
        seed_resources(&internal, &workspace).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"edited");
        let prefs = internal.join("preferences.json");
        fs::write(
            &prefs,
            br#"{"client.timeout":42,"file.default.dumppath":"obsolete"}"#,
        )
        .unwrap();
        configure_paths(&internal, &workspace).unwrap();
        let values: serde_json::Value = serde_json::from_slice(&fs::read(prefs).unwrap()).unwrap();
        assert_eq!(values["client.timeout"], 42);
        for key in ["savepath", "dumppath", "tracepath"] {
            assert_eq!(
                values[format!("file.default.{key}")],
                workspace.to_str().unwrap()
            );
        }
        fs::write(home.join("old.bin"), b"old").unwrap();
        fs::write(internal.join("other.json"), b"{}").unwrap();
        fs::write(workspace.join("old.bin"), b"new").unwrap();
        assert_eq!(recover_outputs(&home, &workspace).unwrap(), 1);
        assert_eq!(recover_outputs(&home, &workspace).unwrap(), 0);
        assert_eq!(fs::read(workspace.join("old.bin")).unwrap(), b"new");
        assert!(!workspace.join("preferences.json").exists());
        let state = crate::state::AppState::new(home.clone(), internal.clone(), internal.clone());
        activate(&state, Some(&home)).unwrap();
        assert_eq!(state.workspace(), workspace);
        assert_eq!(output_folder(&workspace).unwrap(), workspace);
        activate(&state, None).unwrap();
        assert_eq!(state.workspace(), internal);
        fs::remove_dir_all(home).unwrap();
    }
}
