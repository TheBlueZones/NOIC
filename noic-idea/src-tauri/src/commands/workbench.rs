//! Local CLI → a specific live workbench. Neither window selection nor completion depends on focus.
use crate::{state::AppState, windows};
use ide_cli::{Response, workbench::Invocation};
use ide_command::desktop_command;
use ide_core::{IdeError, IdeResult};
use parking_lot::{Condvar, Mutex};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    mpsc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State, WebviewWindow, ipc::Channel};

struct Pending {
    label: String,
    result: mpsc::SyncSender<Value>,
}

#[derive(Default)]
pub(crate) struct Bridge {
    ready: Mutex<HashMap<String, Option<PathBuf>>>,
    changed: Condvar,
    clients: Mutex<HashMap<String, Channel<String>>>,
    next: AtomicU32,
    pending: Mutex<HashMap<u32, Pending>>,
}

impl Bridge {
    pub(crate) fn wait_projects(&self, roots: &[PathBuf], timeout: Duration) -> bool {
        self.wait_until(timeout, |ready| roots.iter().all(|root| ready.values().flatten().any(|path| path == root)))
    }
    fn wait_until(&self, timeout: Duration, complete: impl Fn(&HashMap<String, Option<PathBuf>>) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        let mut ready = self.ready.lock();
        loop {
            if complete(&ready) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            self.changed.wait_until(&mut ready, deadline);
        }
    }

    fn ready(&self, label: &str, root: Option<PathBuf>) {
        self.ready.lock().insert(label.to_owned(), root);
        self.changed.notify_all();
    }

    pub(crate) fn disconnect(&self, label: &str) {
        self.clients.lock().remove(label);
        self.ready.lock().remove(label);
        self.changed.notify_all();
        self.pending.lock().retain(|_, pending| pending.label != label);
    }

    fn finish(&self, label: &str, id: u32, result: Value) -> bool {
        let mut pending = self.pending.lock();
        if !pending.get(&id).is_some_and(|p| p.label == label) {
            return false;
        }
        pending.remove(&id).is_some_and(|p| p.result.send(result).is_ok())
    }
}

// A per-webview channel, not an event name any webview or plugin can publish to.
#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) fn workbench_connect(
    window: WebviewWindow,
    bridge: State<'_, Bridge>,
    requests: Channel<String>,
) -> IdeResult<()> {
    if !windows::is_main_window(window.label()) {
        return Err(IdeError::invalid("only a workbench can receive CLI requests"));
    }
    bridge.disconnect(window.label());
    bridge.clients.lock().insert(window.label().into(), requests);
    Ok(())
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) fn workbench_finish(
    window: WebviewWindow,
    bridge: State<'_, Bridge>,
    id: u32,
    result: String,
) -> IdeResult<bool> {
    let reply = if result.len() > 900_000 {
        json!({"ok":false,"error":{"code":"too_large","message":"Narrow the query or request a smaller page"}})
    } else {
        serde_json::from_str(&result).map_err(|_| IdeError::invalid("invalid workbench result"))?
    };
    Ok(bridge.finish(window.label(), id, reply))
}

ide_command::desktop_domain!(
    workbench_connect,
    workbench_ready,
    workbench_new,
    workbench_cycle,
    workbench_resize,
    workbench_finish
);

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) async fn workbench_new(window: WebviewWindow, timeout_ms: u32) -> IdeResult<String> {
    let app = window.app_handle().clone();
    // Only the new window's first frontend announcement completes creation. Never block AppKit.
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _background = crate::macos::BackgroundRequest::enter();
        let fresh = windows::create_window(&app, None)?;
        let label = fresh.label();
        let ready =
            app.state::<Bridge>().wait_until(Duration::from_millis(u64::from(timeout_ms.min(60_000))), |windows| {
                windows.get(label) == Some(&None)
            });
        if !ready || !fresh.is_visible().unwrap_or(false) {
            return Err(IdeError::internal("new workbench did not become ready; inspect window list"));
        }
        Ok(label.to_owned())
    })
    .await
    .map_err(|e| IdeError::internal(e.to_string()))?
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) fn workbench_cycle(window: WebviewWindow, forward: bool) -> IdeResult<String> {
    let app = window.app_handle();
    let target = windows::cycle_destination(app, window.label(), forward)
        .filter(|w| windows::is_main_window(w.label()) && w.label() != window.label())
        .ok_or_else(|| IdeError::invalid("no other local project window"))?;
    if app.state::<AppState>().remote_dev.get(target.label()).is_some() {
        return Err(IdeError::invalid("cannot switch to a remote window"));
    }
    #[cfg(target_os = "macos")]
    let _background = crate::macos::BackgroundRequest::enter();
    windows::focus(&target);
    if !target.is_visible().unwrap_or(false) {
        return Err(IdeError::internal("destination window is not visible"));
    }
    #[cfg(target_os = "macos")]
    if app.state::<windows::WindowsState>().groups.lock().group(target.label()).is_some()
        && !crate::macos::shown_tab(&target, &[])
    {
        return Err(IdeError::internal("destination tab is not selected"));
    }
    Ok(target.label().to_owned())
}

#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) fn workbench_ready(
    window: WebviewWindow,
    bridge: State<'_, Bridge>,
    root: Option<PathBuf>,
) -> IdeResult<()> {
    if !windows::is_main_window(window.label()) {
        return Err(IdeError::invalid("not a workbench"));
    }
    bridge.ready(window.label(), root);
    Ok(())
}

/// AppKit points, not the primary monitor's backing pixels. Do not activate or unhide a window.
#[desktop_command(trust = always)]
#[tauri::command]
#[specta::specta]
pub(crate) fn workbench_resize(window: WebviewWindow, width: u32, height: u32) -> IdeResult<(u32, u32)> {
    if !windows::is_main_window(window.label()) || width < 480 || height < 320 {
        return Err(IdeError::invalid("select a project window and a size of at least 480 by 320"));
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let _main = objc2::MainThreadMarker::new().ok_or_else(|| IdeError::invalid("not on the main thread"))?;
        let ptr = window.ns_window().map_err(|e| IdeError::invalid(e.to_string()))?;
        let win = unsafe { &*ptr.cast::<objc2_app_kit::NSWindow>() };
        if !win.isVisible()
            || win.isMiniaturized()
            || win.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
        {
            return Err(IdeError::invalid("select a visible non-fullscreen window"));
        }
        let area = win.screen().ok_or_else(|| IdeError::invalid("window is not on a display"))?.visibleFrame();
        let width = f64::from(width).min(area.size.width);
        let height = f64::from(height).min(area.size.height);
        let old = win.frame();
        let left = old.origin.x.clamp(area.origin.x, area.origin.x + (area.size.width - width));
        let top =
            (old.origin.y + old.size.height - height).clamp(area.origin.y, area.origin.y + (area.size.height - height));
        win.setFrame_display(NSRect::new(NSPoint::new(left, top), NSSize::new(width, height)), true);
        let actual = win.frame().size;
        return Ok((actual.width.round() as u32, actual.height.round() as u32));
    }
    #[cfg(not(target_os = "macos"))]
    Err(IdeError::invalid("native resize requires macOS"))
}

fn error(exit: u8, code: &str, message: &str) -> Response {
    Response::Report { code: exit, payload: json!({"ok":false, "error":{"code":code, "message":message}}) }
}

// A separate approval from project trust. The socket exposes no operation for writing grants.
fn approved(config: &Path, project: &Path) -> Vec<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(dir) = config.canonicalize() else { return Vec::new() };
        if dir.starts_with(project) {
            return Vec::new();
        }
        let file = dir.join("cli-approvals.json");
        let (Ok(parent), Ok(meta)) = (dir.metadata(), file.symlink_metadata()) else { return Vec::new() };
        if !meta.is_file()
            || meta.len() > 65536
            || meta.nlink() != 1
            || meta.mode() & 0o077 != 0
            || meta.uid() != parent.uid()
            || parent.mode() & 0o022 != 0
        {
            return Vec::new();
        }
        let Some(mut grants) = std::fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<HashMap<PathBuf, Vec<String>>>(&bytes).ok())
        else {
            return Vec::new();
        };
        return grants.remove(project).unwrap_or_default();
    }
    #[cfg(not(unix))]
    Vec::new()
}

fn checked_directory(root: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let dir = dunce::canonicalize(root.join(name)).map_err(|_| "directory does not exist")?;
    let relative = dir.strip_prefix(root).map_err(|_| "directory is outside this project")?;
    if !dir.is_dir() || relative.components().any(|s| s.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("expected a non-hidden directory inside the project");
    }
    Ok(dir)
}

fn checked_file(root: &Path, file: &str) -> Result<PathBuf, &'static str> {
    let file = dunce::canonicalize(root.join(file)).map_err(|_| "file does not exist")?;
    let relative = file.strip_prefix(root).map_err(|_| "file is outside this project")?;
    let meta = std::fs::metadata(&file).map_err(|_| "cannot read file metadata")?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err("linked files need interactive review");
    }
    if !meta.is_file() || relative.components().any(|p| p.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("expected a non-hidden regular project file");
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let secret = !name.ends_with(".java")
        && name.split(['.', '_', '-']).any(|part| {
            matches!(
                part,
                "credential"
                    | "credentials"
                    | "secret"
                    | "secrets"
                    | "password"
                    | "passwords"
                    | "token"
                    | "tokens"
                    | "auth"
            )
        });
    if secret
        || matches!(
            name.as_str(),
            "id_rsa"
                | "id_ed25519"
                | "settings.xml"
                | "cli-approvals.json"
                | "gradle.properties"
                | "project-trust.json"
        )
        || [".pem", ".key", ".pfx", ".p12", ".jks", ".keystore", ".kdbx", ".ppk", ".gpg", ".asc", ".env"]
            .iter()
            .any(|ext| name.ends_with(ext))
    {
        return Err("credential files are not available over CLI");
    }
    Ok(file)
}

pub(crate) fn dispatch(app: &AppHandle, mut call: Invocation) -> Response {
    let started = Instant::now();
    if let Err(message) = call.validate() {
        return error(2, "invalid_arguments", &message);
    }
    let target = match call.project.as_deref().map(dunce::canonicalize).transpose() {
        Ok(path) => path,
        Err(_) => return error(3, "no_target", "project is not accessible"),
    };
    let bridge = app.state::<Bridge>();
    let mut choices = app
        .webview_windows()
        .into_keys()
        .filter(|label| windows::is_main_window(label) && call.window.as_ref().is_none_or(|w| w == label))
        .map(|label| {
            let root = windows::window_project_path(app, &label);
            (label, root)
        })
        .filter(|(_, root)| target.is_none() || target == *root)
        .collect::<Vec<_>>();
    if call.method == "window.list" {
        choices.sort_by(|a, b| a.0.cmp(&b.0));
        let clients = bridge.clients.lock();
        let ready = bridge.ready.lock();
        let rows: Vec<_> = choices.into_iter().map(|(label, root)| json!({
            "window":label,"project":root,"connected":clients.contains_key(&label),"ready":ready.get(&label)==Some(&root),
        })).collect();
        return Response::Report { code: 0, payload: json!({"ok":true,"result":rows}) };
    }
    let [(label, root)] = choices.as_slice() else {
        return if choices.is_empty() {
            error(3, "no_target", "no open window matches all selectors")
        } else {
            error(3, "ambiguous_target", "multiple windows; specify --window as well")
        };
    };
    if root.as_ref().is_some_and(|p| !p.is_absolute()) {
        return error(4, "forbidden", "remote workbenches are not local CLI targets");
    }
    for key in ["path", "otherPath", "directory"] {
        let Some(value) = call.params.get_mut(key) else {
            continue;
        };
        let (Some(root), Some(path)) = (root.as_ref(), value.as_str()) else {
            return error(2, "invalid_arguments", "paths require an open project and a file or directory name");
        };
        let checked = if key == "directory" { checked_directory(root, path) } else { checked_file(root, path) };
        match checked {
            Ok(file) => *value = json!(file),
            Err(reason) => return error(4, "forbidden", reason),
        }
    }
    let trusted =
        app.try_state::<AppState>().and_then(|s| s.project(label).ok()).is_some_and(|p| p.is_trusted() && !p.light);
    let id = bridge.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(1);
    let deadline =
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() + u128::from(call.timeout_ms);
    let grants = match (trusted, root) {
        (true, Some(root)) => ide_host::data_dirs::config_dir(&app.config().identifier)
            .ok()
            .map(|config| approved(&config, root))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let message = json!({"id":id,"window":label,"project":root,"trusted":trusted,"grants":grants,"method":call.method,"params":call.params,"deadlineMs":deadline});
    let client = {
        let clients = bridge.clients.lock();
        let Some(client) = clients.get(label) else {
            return error(5, "not_ready", "target workbench has not connected");
        };
        bridge.pending.lock().insert(id, Pending { label: label.clone(), result: tx });
        client.clone()
    };
    if client.send(message.to_string()).is_err() {
        bridge.pending.lock().remove(&id);
        return error(5, "not_ready", "target closed before dispatch");
    }
    let reply = rx.recv_timeout(Duration::from_millis(call.timeout_ms).saturating_sub(started.elapsed()));
    bridge.pending.lock().remove(&id);
    let mut payload = match reply {
        Ok(payload) => payload,
        Err(mpsc::RecvTimeoutError::Disconnected) => return error(3, "target_closed", "window closed or reloaded"),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return error(6, "timeout", "completion unknown; check state before retrying");
        }
    };
    if !payload["ok"].is_boolean() {
        return error(7, "invalid_reply", "invalid workbench result");
    }
    payload["window"] = json!(label);
    payload["project"] = json!(root);
    payload["elapsedMs"] = json!(started.elapsed().as_millis());
    let code = if payload["ok"] == true {
        0
    } else {
        match payload["error"]["code"].as_str() {
            Some("invalid_arguments" | "unknown_action") => 2,
            Some("no_target" | "target_changed") => 3,
            Some("forbidden" | "confirmation_required" | "untrusted") => 4,
            Some("unavailable" | "no_editor" | "not_ready" | "busy") => 5,
            Some("timeout") => 6,
            _ => 7,
        }
    };
    Response::Report { code, payload }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_live_workbenches_complete_group_open() {
        let bridge = Bridge::default();
        let roots = [PathBuf::from("/a/orders"), PathBuf::from("/b/orders")];
        bridge.ready("main", Some(roots[0].clone()));
        assert!(!bridge.wait_projects(&roots, Duration::ZERO));
        bridge.ready("project-1", Some(roots[1].clone()));
        assert!(bridge.wait_projects(&roots, Duration::ZERO));
        bridge.disconnect("project-1");
        assert!(!bridge.wait_until(Duration::ZERO, |ready| ready.contains_key("project-1")));
        bridge.ready("project-1", None);
        assert!(bridge.wait_until(Duration::ZERO, |ready| ready.get("project-1") == Some(&None)));
        assert!(!bridge.wait_projects(&roots, Duration::ZERO));
    }

    #[test]
    fn replies_are_scoped_to_live_windows_and_consumed_once() {
        let bridge = Bridge::default();
        let (tx, rx) = mpsc::sync_channel(1);
        bridge.pending.lock().insert(42, Pending { label: "main".into(), result: tx });
        assert!(!bridge.finish("other", 42, Value::Null));
        assert!(bridge.finish("main", 42, json!({"ok":true})));
        assert_eq!(rx.try_recv().unwrap()["ok"], true);
        assert!(!bridge.finish("main", 42, Value::Null));
        let (tx, rx) = mpsc::sync_channel(1);
        bridge.pending.lock().insert(43, Pending { label: "main".into(), result: tx });
        bridge.disconnect("main");
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[cfg(unix)]
    #[test]
    fn execution_grants_require_a_private_file_outside_the_target_project() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(temp.path()).unwrap();
        let project = dir.join("demo");
        let config = dir.join("config");
        std::fs::create_dir(&config).unwrap();
        let file = config.join("cli-approvals.json");
        std::fs::write(&file, json!({(project.to_string_lossy()):["build"]}).to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(approved(&config, &project), ["build"]);
        assert!(approved(&config, &dir.join("demo2")).is_empty());
        assert!(approved(&config, &dir).is_empty());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(approved(&config, &project).is_empty());
    }

    #[test]
    fn an_open_project_does_not_authorize_other_roots_or_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("project");
        std::fs::create_dir(&root).unwrap();
        let private = [
            "../Other.java",
            ".env",
            "rsa.pem",
            "gradle.properties",
            "application-SECRETS.yml",
            "credentials.json",
            "settings.xml",
            "token.local",
            "project-trust.json",
            "cli-approvals.json",
        ];
        for file in ["Main.java", "Token.java"].into_iter().chain(private) {
            std::fs::write(root.join(file), "").unwrap();
        }
        assert_eq!(checked_file(&root, "Main.java").unwrap(), root.join("Main.java"));
        assert!(checked_file(&root, "Token.java").is_ok());
        for file in private.into_iter().chain([".", "missing"]) {
            assert!(checked_file(&root, file).is_err());
        }
        std::fs::create_dir(root.join(".settings")).unwrap();
        assert_eq!(checked_directory(&root, ".").unwrap(), root);
        for dir in [".settings", "..", "Main.java", "not-a-directory"] {
            assert!(checked_directory(&root, dir).is_err());
        }
        #[cfg(unix)]
        {
            std::fs::hard_link(root.join("../Other.java"), root.join("linked.java")).unwrap();
            assert!(checked_file(&root, "linked.java").is_err());
            std::os::unix::fs::symlink("../Other.java", root.join("link")).unwrap();
            assert!(checked_file(&root, "link").is_err());
            std::os::unix::fs::symlink("..", root.join("parent")).unwrap();
            assert!(checked_directory(&root, "parent").is_err());
        }
    }
}
