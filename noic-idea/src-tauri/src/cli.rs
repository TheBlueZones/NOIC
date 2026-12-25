//! The `openidea` command: this executable in CLI mode (started by the bundle's
//! launcher script with [`CLI_FLAG`]), the socket the app answers it on, and
//! installing the command on `PATH`.

use ide_cli::args::{self, Command};
use ide_cli::{Action, Request, Response, socket};
use ide_core::{IdeError, IdeResult};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// First argument from `Contents/Resources/bin/openidea`.
const CLI_FLAG: &str = "--cli";
/// How long a starting app has to open its socket.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a CLI group action waits (off the main thread) for `main` startup reopen/restore.
const STARTUP_READY_TIMEOUT: Duration = Duration::from_secs(20);

/// Runs as the `openidea` command when started with [`CLI_FLAG`]; returns the exit code.
fn requests_json(args:&[String])->bool {
    ide_cli::workbench::is_structured(args) || (args.first().is_some_and(|s| matches!(s.as_str(),"group"|"req"|"cr"))
        && args.iter().take_while(|s| s.as_str()!="--").any(|s| s=="--json"))
}

pub fn run(identifier: &str) -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(CLI_FLAG) {
        return None;
    }
    let args: Vec<String> = args.collect();
    #[cfg(target_os = "linux")]
    if desktop_entry_launch(&args, std::io::IsTerminal::is_terminal(&std::io::stdout())) {
        return Some(exec_app(&args));
    }
    #[cfg(windows)]
    ide_cli::attach_console();
    let structured = requests_json(&args);
    Some(match client(identifier, &args) {
        Ok(code) => i32::from(code),
        Err(message) if structured => {
            let (code, kind) = if message == "Noic IDEA Java is not running" { (3, "not_running") }
                else if message.starts_with("cannot reach") { (7, "transport") }
                else { (2, "invalid_arguments") };
            println!("{}", serde_json::json!({"ok":false, "error":{"code":kind,"message":message}}));
            code
        }
        Err(message) => {
            eprintln!("openidea: {message}");
            1
        }
    })
}

/// The desktop entry starts `openidea` and `openidea --new-window` by name, so the command
/// installed in `~/.local/bin` receives them when it shadows the packaged `/usr/bin/openidea`.
/// Those launches, the bare one only when no terminal is attached, go to the app itself.
#[cfg(any(target_os = "linux", test))]
fn desktop_entry_launch(args: &[String], terminal: bool) -> bool {
    match args {
        [] => !terminal,
        [flag] => flag == "--new-window",
        _ => false,
    }
}

/// Replaces this process with the app, started with `args` as the desktop entry gives them.
#[cfg(target_os = "linux")]
fn exec_app(args: &[String]) -> i32 {
    use std::os::unix::process::CommandExt;
    let error = match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe).args(args).exec(),
        Err(e) => e,
    };
    eprintln!("openidea: cannot start Noic IDEA Java: {error}");
    1
}

fn client(identifier: &str, args: &[String]) -> Result<u8, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("no working directory: {e}"))?;
    let command = args::parse(args, &cwd)?;
    let (request, auto_start) = match command {
        Command::Help => {
            print!("{}", args::USAGE);
            return Ok(0);
        }
        Command::Version => {
            println!("Noic IDEA Java {} (based on OpenIDEA)", env!("CARGO_PKG_VERSION"));
            println!("Build #{}", option_env!("OPENIDEA_BUILD").unwrap_or("dev"));
            return Ok(0);
        }
        Command::Open(targets) => (Request::open(targets), true),
        Command::OpenInNewWindow(targets) => (Request { new_window: true, ..Request::open(targets) }, true),
        Command::Diff(targets) => (Request { diff: true, ..Request::open(targets) }, true),
        Command::Action(action) => {
            let start = matches!(action, Action::GroupCreate { .. } | Action::ReqOpen { .. });
            (Request::action(action), start)
        }
    };
    let socket = socket::socket_path(identifier).ok_or("no cache directory for the Noic IDEA Java socket")?;
    let response = match socket::send(&socket, &request) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            if !auto_start {
                return Err("Noic IDEA Java is not running".into());
            }
            start_app()?;
            send_when_started(&socket, &request)?
        }
        sent => sent.map_err(|e| format!("cannot reach Noic IDEA Java: {e}"))?,
    };
    match response {
        Response::Ok => Ok(0),
        Response::Report { code, payload } => {
            println!("{payload}");
            Ok(code)
        }
        Response::Output { text } => {
            if !text.is_empty() {
                print!("{text}");
                if !text.ends_with('\n') {
                    println!();
                }
            }
            Ok(0)
        }
        Response::Error { message } if requests_json(args) => {
            let timeout = message.contains("timed out");
            let code = if timeout { "timeout" } else { "action_failed" };
            println!("{}",serde_json::json!({"ok":false,"error":{"code":code,"message":message}}));
            Ok(if timeout { 6 } else { 7 })
        }
        Response::Error { message } => Err(message),
    }
}

#[cfg(target_os = "macos")]
fn start_app_bundle_args(bundle: &Path, no_activate: bool) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    if no_activate {
        args.push("-g".into());
        args.push("--env".into());
        args.push("OPENIDEA_NO_ACTIVATE=1".into());
    }
    args.push("-a".into());
    args.push(bundle.as_os_str().to_owned());
    args
}

/// Starts the app detached from this terminal: through Launch Services for a
/// bundle, else (a development build) this executable without [`CLI_FLAG`].
fn start_app() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let image = if cfg!(target_os = "linux") { std::env::var_os("APPIMAGE").map(PathBuf::from) } else { None };
    let exe = ide_cli::install::stable_executable(&exe, image.as_deref()).map_err(|e| e.to_string())?;
    let mut command = match app_bundle(&exe) {
        Some(bundle) => {
            let mut open = std::process::Command::new("/usr/bin/open");
            #[cfg(target_os = "macos")]
            {
                open.args(start_app_bundle_args(&bundle, crate::macos::no_activate()));
            }
            #[cfg(not(target_os = "macos"))]
            {
                open.arg("-a").arg(bundle);
            }
            open
        }
        None => std::process::Command::new(&exe),
    };
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    ide_core::process::host_env(&mut command);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0008 | 0x0000_0200);
    command.spawn().map(drop).map_err(|e| format!("cannot start Noic IDEA Java: {e}"))
}

fn send_when_started(socket: &Path, request: &Request) -> Result<Response, String> {
    let start = Instant::now();
    loop {
        match socket::send(socket, request) {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                if start.elapsed() > START_TIMEOUT {
                    return Err("Noic IDEA Java did not start in time".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            sent => return sent.map_err(|e| format!("cannot reach Noic IDEA Java: {e}")),
        }
    }
}

/// `….app` of the bundle executable `exe` (`….app/Contents/MacOS/openidea`).
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let bundle = exe.parent()?.parent()?.parent()?;
    (cfg!(target_os = "macos") && bundle.extension().is_some_and(|e| e == "app")).then(|| bundle.to_path_buf())
}

/// Answers the `openidea` command for this app: its targets open like paths from Finder.
pub fn serve(app: &AppHandle, identifier: &str) {
    let Some(socket) = socket::socket_path(identifier) else { return };
    let app = app.clone();
    let served = socket::serve(&socket, move |request| {
        if let Some(action) = request.action {
            return handle_action(&app, action);
        }
        let handle = app.clone();
        match app.run_on_main_thread(move || {
            #[cfg(target_os="macos")]
            let _background = crate::macos::BackgroundRequest::enter();
            if request.diff {
                let mut targets = request.targets.into_iter();
                if let (Some(left), Some(right)) = (targets.next(), targets.next()) {
                    let base = targets.next().map(|base| base.path.into());
                    crate::windows::open_diff_files(
                        &handle,
                        crate::windows::DiffFilesLaunch { left: left.path.into(), right: right.path.into(), base },
                    );
                }
            } else {
                crate::windows::open_targets(&handle, request.targets, request.new_window);
            }
        }) {
            Ok(()) => Response::Ok,
            Err(e) => Response::Error { message: format!("Noic IDEA Java cannot open windows: {e}") },
        }
    });
    if let Err(e) = served {
        tracing::warn!("cannot listen for the openidea command on {}: {e}", socket.display());
    }
}

fn wait_for_startup_barrier(
    barrier: &crate::windows::StartupBarrier,
    timeout: Duration,
) -> Result<(), String> {
    if barrier.wait_timeout(timeout) {
        Ok(())
    } else {
        Err("Noic IDEA Java timed out waiting for startup session restore to finish".into())
    }
}

fn handle_action(app: &AppHandle, action: Action) -> Response {
    if let Action::Workbench { call } = action {
        return crate::commands::workbench::dispatch(app, call);
    }
    let needs_startup_ready = matches!(
        action,
        Action::GroupCreate { .. }
            | Action::GroupList { .. }
            | Action::GroupRename { .. }
            | Action::GroupFocus { .. }
            | Action::ReqOpen { .. }
            | Action::CrNavigate { .. }
    );
    if needs_startup_ready {
        let windows_state = app.state::<crate::windows::WindowsState>();
        if let Err(message) = wait_for_startup_barrier(&windows_state.startup, STARTUP_READY_TIMEOUT) {
            return Response::Error { message };
        }
    }

    // Handle `CrNavigate` specially so optional `--wait-reveal` blocks off the main thread.
    if let Action::CrNavigate { project, signature, mode, wait_reveal, json } = action {
        let (tx, rx) = std::sync::mpsc::sync_channel::<IdeResult<crate::req_workbench::types::NavigateResult>>(1);
        let handle = app.clone();
        if let Err(e) = app.run_on_main_thread(move || {
            #[cfg(target_os="macos")]
            let _background = crate::macos::BackgroundRequest::enter();
            let _ = tx.send(crate::req_workbench::navigate_by_signature(&handle, &project, &signature, &mode));
        }) {
            return Response::Error { message: format!("Noic IDEA Java cannot execute cr navigate: {e}") };
        }
        let nav = match rx.recv_timeout(Duration::from_secs(18)) {
            Ok(Ok(nav)) => nav,
            Ok(Err(err)) => return Response::Error { message: err.message },
            Err(_) => return Response::Error { message: "Noic IDEA Java timed out executing cr navigate".into() },
        };
        let nav = if wait_reveal {
            crate::req_workbench::wait_for_navigate_reveal(app, nav, Duration::from_secs(6))
        } else {
            nav
        };
        let text = if json {
            serde_json::to_string_pretty(&nav).unwrap_or_default()
        } else {
            format!(
                "accepted={} revealed={} ({}) target={} {}:{}:{}",
                nav.accepted,
                nav.revealed,
                nav.reveal_status,
                nav.target_signature,
                nav.target_file,
                nav.target_side,
                nav.target_line
            )
        };
        return Response::Output { text };
    }

    // Run read-only / state-only `req` & `cr` actions directly on the CLI socket worker thread
    // so they never stall the macOS main UI thread.
    let direct_result: Option<IdeResult<String>> = match &action {
        Action::ReqList { root, json } => Some(crate::req_workbench::list_requirements(app, root.as_deref()).map(|list| {
            if *json {
                serde_json::to_string_pretty(&list).unwrap_or_default()
            } else if list.is_empty() {
                "No requirements found.".into()
            } else {
                list.iter()
                    .map(|r| {
                        format!(
                            "[{}] {} ({}) worktrees={} todos={}/{}{}",
                            r.stage.as_str(),
                            r.short_name,
                            r.req_id.as_deref().unwrap_or("-"),
                            r.worktree_count,
                            r.done_todo_count,
                            r.done_todo_count + r.open_todo_count,
                            if r.read_only { " [只读归档]" } else { "" }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        })),
        Action::ReqStatus { json } => Some(crate::req_workbench::get_overview(app).map(|ov| {
            if *json {
                serde_json::to_string_pretty(&ov).unwrap_or_default()
            } else if let Some(ref a) = ov.active {
                format!(
                    "Active: [{}] {} ({}) | repos={} | CR total={}",
                    a.summary.stage.as_str(),
                    a.summary.short_name,
                    a.summary.req_id.as_deref().unwrap_or("-"),
                    a.worktrees.len(),
                    ov.cr.as_ref().map(|c| c.counts.total).unwrap_or(0)
                )
            } else {
                "No active requirement workspace.".into()
            }
        })),
        Action::ReqBaseSet { repo, base, json } => {
            Some(crate::req_workbench::set_personal_base(app, repo, base).map(|info| {
                if *json {
                    serde_json::to_string_pretty(&info).unwrap_or_default()
                } else {
                    format!("{} ({:?}): {}", info.repo_name, info.status, info.status_message)
                }
            }))
        }
        Action::ReqDiff { repo, json } => Some(crate::req_workbench::get_overview(app).map(|ov| {
            let target_canon = repo.as_deref().map(|p| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
            let filtered: Vec<_> = ov
                .diffs
                .into_iter()
                .filter(|d| target_canon.as_deref().is_none_or(|t| Path::new(&d.base_info.repo_root) == t))
                .collect();
            if *json {
                serde_json::to_string_pretty(&filtered).unwrap_or_default()
            } else {
                filtered
                    .iter()
                    .map(|d| {
                        format!(
                            "{} [{:?}] {} | {} file(s) (+{} -{})",
                            d.base_info.repo_name,
                            d.base_info.status,
                            d.base_info.scope_description,
                            d.files.len(),
                            d.total_added,
                            d.total_removed
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        })),
        Action::ReqPrecheck { json } => Some(crate::req_workbench::get_overview(app).and_then(|ov| {
            let report = ov.precheck.ok_or_else(|| IdeError::invalid("当前无活动需求工作区"))?;
            if *json {
                Ok(serde_json::to_string_pretty(&report).unwrap_or_default())
            } else {
                Ok(format!(
                    "Precheck {}: ready={} blockers={} warnings={}",
                    report.short_name,
                    report.ready_to_archive,
                    report.blockers.len(),
                    report.warnings.len()
                ))
            }
        })),
        Action::CrContext { json } => Some(crate::req_workbench::get_workbench_context(app).map(|ctx| {
            if *json {
                serde_json::to_string_pretty(&ctx).unwrap_or_default()
            } else {
                format!(
                    "req={} cr={}/{} queue={} view={}",
                    ctx.active_requirement.as_ref().map(|r| r.short_name.as_str()).unwrap_or("-"),
                    ctx.cr_counts.approved,
                    ctx.cr_counts.total,
                    ctx.pending_queue_count,
                    ctx.live_view.as_ref().and_then(|v| v.active_file.as_deref()).unwrap_or("-")
                )
            }
        })),
        Action::CrList { json } => Some(crate::req_workbench::get_overview(app).and_then(|ov| {
            let cr = ov.cr.ok_or_else(|| IdeError::invalid("当前无活动 CR 会话"))?;
            if *json {
                Ok(serde_json::to_string_pretty(&cr).unwrap_or_default())
            } else {
                Ok(cr
                    .items
                    .iter()
                    .map(|i| {
                        format!(
                            "#{} [{}|{}] {} ({}) {}",
                            i.order_index,
                            i.lane.label_zh(),
                            i.status.label_zh(),
                            i.full_signature,
                            i.rel_path,
                            i.item_id
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        })),
        Action::CrQueue { json } => Some(crate::req_workbench::get_overview(app).and_then(|ov| {
            let cr = ov.cr.ok_or_else(|| IdeError::invalid("当前无活动 CR 会话"))?;
            if *json {
                Ok(serde_json::to_string_pretty(&cr.modification_queue).unwrap_or_default())
            } else if cr.modification_queue.is_empty() {
                Ok("Modification queue is empty.".into())
            } else {
                Ok(cr
                    .modification_queue
                    .iter()
                    .map(|q| format!("{} [{}] {} :: {}", q.request_id, q.status, q.full_signature, q.instruction))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        })),
        Action::CrWriteback { item, agent, task, note, files, request_id, status, json } => {
            Some(crate::req_workbench::cli_agent_writeback(
                app,
                item,
                agent,
                task.as_deref(),
                note,
                files,
                request_id.as_deref(),
                status.as_deref(),
            )
            .map(|rec| {
                if *json {
                    serde_json::to_string_pretty(&rec).unwrap_or_default()
                } else {
                    format!(
                        "writeback recorded by {} -> status=已改待复核 ({} file(s))",
                        rec.agent_id,
                        rec.files.len()
                    )
                }
            }))
        }
        _ => None,
    };
    if let Some(result) = direct_result {
        return match result {
            Ok(text) => if text.is_empty() { Response::Ok } else { Response::Output { text } },
            Err(err) => Response::Error { message: err.message },
        };
    }

    let json_group = matches!(&action, Action::GroupCreate { json:true,.. } | Action::GroupRename { json:true,.. } | Action::GroupFocus { json:true,.. });
    let needs_persist = matches!(action, Action::GroupCreate { .. } | Action::GroupRename { .. } | Action::ReqOpen { .. });
    let (tx, rx) = std::sync::mpsc::sync_channel::<(IdeResult<String>, Vec<PathBuf>)>(1);
    let handle = app.clone();
    if let Err(e) = app.run_on_main_thread(move || {
            #[cfg(target_os="macos")]
            let _background = crate::macos::BackgroundRequest::enter();
        let mut expected = Vec::new();
        let result = match action {
            Action::GroupCreate { name, paths, json } => {
                let result = crate::window_groups::cli_group_create(&handle, &name, &paths);
                if json {
                    expected = paths;
                }
                result
            }
            Action::GroupList { json } => crate::window_groups::cli_group_list(&handle, json),
            Action::GroupRename { from, to, .. } => crate::window_groups::cli_group_rename(&handle, &from, &to),
            Action::GroupFocus { name, .. } => crate::window_groups::cli_group_focus(&handle, &name),
            Action::GitDiff { project, base, file, line, column } => {
                crate::windows::open_git_diff(&handle, project, base, file, line, column)
            }
            Action::ReqOpen { query, root, json } => {
                crate::req_workbench::open_requirement(&handle, &query, root.as_deref()).map(|detail| {
                    if json {
                        expected = detail.worktrees.iter().map(|w| PathBuf::from(&w.worktree_path)).collect();
                        serde_json::to_string_pretty(&detail).unwrap_or_default()
                    } else {
                        format!(
                            "requirement \"{}\" opened in group \"{}\" ({} worktree(s)){}",
                            detail.summary.short_name,
                            detail.group_name,
                            detail.worktrees.len(),
                            if detail.summary.read_only { " [只读归档]" } else { "" }
                        )
                    }
                })
            }
            Action::ReqList { .. }
            | Action::ReqStatus { .. }
            | Action::ReqBaseSet { .. }
            | Action::ReqDiff { .. }
            | Action::ReqPrecheck { .. }
            | Action::CrContext { .. }
            | Action::CrList { .. }
            | Action::CrQueue { .. }
            | Action::CrWriteback { .. }
            | Action::CrNavigate { .. }
            | Action::Workbench { .. } => unreachable!("handled on the socket thread"),
        };
        let result = if json_group { result.and_then(|_| crate::window_groups::cli_group_list(&handle,true)) } else { result };
        let _ = tx.send((result, expected));
    }) {
        return Response::Error { message: format!("Noic IDEA Java cannot execute CLI action: {e}") };
    }
    let (result, mut expected) = match rx.recv_timeout(Duration::from_secs(18)) {
        Ok(result) => result,
        Err(_) => return Response::Error { message: "Noic IDEA Java timed out executing CLI action".into() },
    };
    match result {
        Ok(text) => {
            if needs_persist
                && let Err(err) = tauri::async_runtime::block_on(crate::window_groups::persist(app))
            {
                return Response::Error { message: format!("action ran, but saving window groups failed: {}", err.message) };
            }
            for root in &mut expected {
                if let Ok(path) = dunce::canonicalize(&*root) {
                    *root = path;
                }
            }
            if !expected.is_empty()
                && !app.state::<crate::commands::workbench::Bridge>().wait_projects(&expected, STARTUP_READY_TIMEOUT)
            {
                return Response::Report { code:6, payload:serde_json::json!({"ok":false,"error":{"code":"timeout","message":"Group opened but one or more projects are not ready. Check window list for trust or startup state."}}) };

            }
            if text.is_empty() { Response::Ok } else { Response::Output { text } }
        }
        Err(err) => Response::Error { message: err.message },
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_errors_as_json_for_group_and_review_but_not_literal_paths() {
        for domain in ["group", "req", "cr"] {
            assert!(requests_json(&[domain.into(),"list".into(),"--json".into()]));
            assert!(!requests_json(&[domain.into(),"list".into(),"--".into(),"--json".into()]));
        }
    }

    #[test]
    fn bundle_of_the_app_executable() {
        let exe = Path::new("/Applications/OpenIDEA.app/Contents/MacOS/openidea");
        let expected = cfg!(target_os = "macos").then(|| PathBuf::from("/Applications/OpenIDEA.app"));
        assert_eq!(app_bundle(exe), expected);
        assert_eq!(app_bundle(Path::new("/repo/target/debug/openidea")), None);
    }

    #[test]
    fn desktop_entry_launches_go_to_the_app() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(desktop_entry_launch(&args(&[]), false));
        assert!(!desktop_entry_launch(&args(&[]), true));
        assert!(desktop_entry_launch(&args(&["--new-window"]), true));
        assert!(desktop_entry_launch(&args(&["--new-window"]), false));
        assert!(!desktop_entry_launch(&args(&["--new-window", "project"]), true));
        assert!(!desktop_entry_launch(&args(&["project"]), false));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn start_app_bundle_args_propagates_no_activate_env_on_macos() {
        let bundle = Path::new("/tmp/Noic IDEA Java.app");
        let bg: Vec<String> =
            start_app_bundle_args(bundle, true).into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(bg, vec!["-g", "--env", "OPENIDEA_NO_ACTIVATE=1", "-a", "/tmp/Noic IDEA Java.app"]);

        let fg: Vec<String> =
            start_app_bundle_args(bundle, false).into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(fg, vec!["-a", "/tmp/Noic IDEA Java.app"]);
    }

    #[test]
    fn startup_barrier_wait_times_out_cleanly_and_wakes_on_ready() {
        let barrier = std::sync::Arc::new(crate::windows::StartupBarrier::default());
        assert!(!barrier.is_ready());
        let err = wait_for_startup_barrier(&barrier, Duration::from_millis(25)).unwrap_err();
        assert!(err.contains("timed out waiting for startup session restore"));

        let signal = barrier.clone();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            signal.mark_ready();
        });
        assert!(wait_for_startup_barrier(&barrier, Duration::from_secs(2)).is_ok());
        assert!(barrier.is_ready());
        handle.join().unwrap();
    }
}
