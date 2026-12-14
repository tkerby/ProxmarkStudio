use std::path::PathBuf;
use std::sync::Mutex;

use crate::bridge::BridgeHandle;
use crate::http_server::HttpHandle;

pub struct AppState {
    pub home: PathBuf,
    pub workspace: Mutex<PathBuf>,
    pub local_workspace: PathBuf,
    pub pm3_dir: PathBuf,
    pub bridge: Mutex<Option<BridgeHandle>>,
    pub http: Mutex<Option<HttpHandle>>,
}

impl AppState {
    pub fn workspace(&self) -> PathBuf {
        self.workspace
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn new(home: PathBuf, workspace: PathBuf, local_workspace: PathBuf) -> Self {
        let pm3_dir = home.join(".proxmark3");
        Self {
            home,
            workspace: Mutex::new(workspace),
            local_workspace,
            pm3_dir,
            bridge: Mutex::new(None),
            http: Mutex::new(None),
        }
    }
}
