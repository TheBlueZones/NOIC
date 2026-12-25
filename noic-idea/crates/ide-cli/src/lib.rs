//! The `openidea` command.
//!
//! The command is the app's own executable run in CLI mode: it parses its
//! arguments ([`args`]), sends one [`Request`] to the running app over a local
//! socket ([`socket`]) and exits. [`install`] links the bundle's launcher
//! script into a directory on `PATH`.

pub mod args;
pub mod install;
pub mod socket;
pub mod workbench;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Bumped when [`Request`] changes incompatibly; an app still running an older
/// version answers with an error instead of misreading it.
pub const PROTOCOL_VERSION: u32 = 1;

/// A file or folder to open, with an optional 1-based position in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Absolute.
    pub path: PathBuf,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

/// Higher-level CLI commands handled synchronously by the running desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Workbench { call: workbench::Invocation },
    GroupCreate {
        #[serde(default)]
        json: bool,
        name: String,
        paths: Vec<PathBuf>,
    },
    GroupList {
        #[serde(default)]
        json: bool,
    },
    GroupRename {
        #[serde(default)]
        json: bool,
        from: String,
        to: String,
    },
    GroupFocus {
        #[serde(default)]
        json: bool,
        name: String,
    },
    GitDiff {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        base: String,
        file: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
    },
    ReqList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<PathBuf>,
        #[serde(default)]
        json: bool,
    },
    ReqOpen {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<PathBuf>,
        #[serde(default)]
        json: bool,
    },
    ReqStatus {
        #[serde(default)]
        json: bool,
    },
    ReqBaseSet {
        repo: PathBuf,
        base: String,
        #[serde(default)]
        json: bool,
    },
    ReqDiff {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        #[serde(default)]
        json: bool,
    },
    ReqPrecheck {
        #[serde(default)]
        json: bool,
    },
    CrContext {
        #[serde(default)]
        json: bool,
    },
    CrList {
        #[serde(default)]
        json: bool,
    },
    CrQueue {
        #[serde(default)]
        json: bool,
    },
    CrNavigate {
        project: PathBuf,
        signature: String,
        #[serde(default = "default_nav_mode")]
        mode: String,
        #[serde(default)]
        wait_reveal: bool,
        #[serde(default)]
        json: bool,
    },
    CrWriteback {
        item: String,
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
        note: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<String>,
        #[serde(default)]
        json: bool,
    },
}

fn default_nav_mode() -> String {
    "diff".into()
}

/// What the command asks the running app to do. No targets: bring the app to the front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    pub targets: Vec<Target>,
    #[serde(default)]
    pub diff: bool,
    /// Files open in a window of their own.
    #[serde(default)]
    pub new_window: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

impl Request {
    pub fn open(targets: Vec<Target>) -> Self {
        Self { version: PROTOCOL_VERSION, targets, diff: false, new_window: false, action: None }
    }

    pub fn action(action: Action) -> Self {
        Self { version: PROTOCOL_VERSION, targets: Vec::new(), diff: false, new_window: false, action: Some(action) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Response {
    Ok,
    Report { code: u8, payload: serde_json::Value },
    Output { text: String },
    Error { message: String },
}

/// A GUI subsystem executable inherits redirected handles, but needs its parent's
/// console for interactive help and errors. Batch launchers wait for this process.
#[cfg(windows)]
pub fn attach_console() {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType};
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };
    // SAFETY: attaches only this CLI process, without allocating a new console.
    unsafe {
        let redirected = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|kind| {
            let handle = GetStdHandle(kind);
            (kind, handle, matches!(GetFileType(handle), FILE_TYPE_DISK | FILE_TYPE_PIPE))
        });
        AttachConsole(ATTACH_PARENT_PROCESS);
        for (kind, handle, keep) in redirected {
            if keep {
                SetStdHandle(kind, handle);
            }
        }
    }
}
