#[cfg(target_os = "ios")]
extern "C" {
    fn studio_read_clipboard() -> *mut std::ffi::c_char;
    fn studio_write_clipboard(text: *const std::ffi::c_char);
    fn studio_free_clipboard(text: *mut std::ffi::c_char);
}

#[tauri::command]
pub async fn terminal_clipboard(text: Option<String>) -> Result<String, String> {
    #[cfg(target_os = "ios")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            if let Some(text) = text {
                let value = std::ffi::CString::new(text).map_err(|e| e.to_string())?;
                unsafe { studio_write_clipboard(value.as_ptr()) };
                return Ok(String::new());
            }
            let ptr = unsafe { studio_read_clipboard() };
            if ptr.is_null() {
                return Err("Clipboard text unavailable".into());
            }
            let value = unsafe { std::ffi::CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned();
            unsafe { studio_free_clipboard(ptr) };
            Ok(value)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = text;
        Err("Use the system clipboard".into())
    }
}
