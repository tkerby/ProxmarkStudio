use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[cfg(target_os = "ios")]
extern "C" {
    fn studio_workspace() -> *const std::ffi::c_char;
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
    let folder = parent.join("Proxmark Studio");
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
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let internal = home.join(".proxmark3");
    let local = if cfg!(target_os = "ios") {
        app.path().document_dir()?
    } else {
        internal.clone()
    };
    let workspace = selected_folder(home)
        .and_then(|parent| output_folder(&parent).ok())
        .unwrap_or(local);
    fs::create_dir_all(&workspace)?;
    configure_paths(&internal, &workspace)?;
    Ok(workspace)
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

#[tauri::command]
pub async fn choose_workspace(
    state: tauri::State<'_, crate::state::AppState>,
    reset: bool,
) -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    {
        let _ = state;
        let result = tauri::async_runtime::spawn_blocking(move || unsafe {
            studio_pick_workspace(i32::from(reset))
        })
        .await
        .map_err(|e| e.to_string())?;
        return match result {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Could not access the selected folder.".into()),
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        let path = state.home.join("workspace.path");
        if reset {
            if path.exists() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
        } else {
            let Some(parent) = crate::files::pick_export_directory().await? else {
                return Ok(false);
            };
            output_folder(Path::new(&parent)).map_err(|e| e.to_string())?;
            atomic_write(&path, parent.as_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }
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
    let workspace = state.workspace.clone();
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
        fs::remove_dir_all(home).unwrap();
    }
}
