use crate::api::{self, Api, Reply};
use crate::attachments::{self, Photo};
use crate::chat::{rows, text};
use crate::workbench::{Page, Write};
use eframe::egui;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc,
};
use std::time::Duration;

#[path = "watch.rs"]
mod watch;
use watch::WatchGuard;

#[path = "connection.rs"]
mod connection;
pub use connection::{Activation, Connection};

#[path = "first_model.rs"]
mod first_model;
pub use first_model::{FirstModel, NewSession, Recipient};

#[path = "idea.rs"]
mod idea;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Start,
    Status,
    Cancel(u64),
}

impl Login {
    fn perform(self, api: &Api) -> Reply {
        match self {
            Self::Start => api.post("login", &json!({"service":"chatgpt"})),
            Self::Status => api.get("login"),
            Self::Cancel(attempt) => api.post("login/cancel", &json!({"attempt": attempt})),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Trash {
    Preview(String, u64),
    Move(String, String),
    Undo(String, String),
    List,
    Restore(String, String),
}

impl Trash {
    fn perform(&self, api: &Api) -> Reply {
        match self {
            Self::List => api.get("workbench/trash"),
            Self::Preview(id, _) | Self::Move(id, _) if !api::valid_session_id(id) => Err("会话编号无效".into()),
            Self::Preview(id, _) => api.get(&format!("sessions/{id}/removal")),
            Self::Move(id, revision) => api.post(
                &format!("sessions/{id}/delete"),
                &json!({"revision":revision,"preserve_id":true,"receipt":true}),
            ),
            Self::Restore(id, revision) | Self::Undo(id, revision) => {
                api.post("workbench/restore", &json!({"id":id,"revision":revision}))
            }
        }
    }
}

pub enum Action {
    Home(Option<String>),
    Open(String),
    Send(Value, Recipient),
    Unqueue(Value),
    Branch(u64),
    Export(api::export::Export),
    Picture(String),
    Session(&'static str, Value),
    Flag(String, &'static str, bool),
    Global(&'static str, Value),
    Search(u64, String),
    Archived,
    Trash(Trash),
    Tasks,
    #[cfg(feature = "window-test")]
    Settings,
    Models,
    Inspect(u64, Page),
    Write(u64, Write),
    SignIn(Login),
    VerifyChatGPT(Value),
    Storage(u64),
    Activate(Connection),
    RefreshDefaults,
    Refresh,
}

pub enum Update {
    Retained(bool),
    Overview(Value),
    Snapshot(Value),
    Event(Value),
    Picture(String, Result<Vec<u8>, &'static str>),
    State(Value),
    #[cfg(feature = "window-test")]
    Settings(Value),
    Models(Reply),
    Inspection(u64, Reply),
    PreviewImage(u64, crate::workbench::LoadedImage),
    Written(u64, Reply),
    Search(u64, Reply),
    Archived(Reply),
    Trash(Trash, Reply),
    Tasks(Reply),
    SignIn(Login, Reply),
    ChatGPTCheck(Value, Reply),
    Storage(u64, Reply),
    Activated(String, Activation),
    DefaultsFailed,
    Sent,
    Withdrawn(Value, Vec<(String, Photo)>),
    Branched(String),
    Exported(Result<std::path::PathBuf, String>),
    Recovering(bool),
    Offline(String),
    Rejected(String),
    LoadFailed(String),
    Error(String),
}

impl Action {
    fn failure(&self) -> fn(String) -> Update {
        match self {
            Self::Send(..) | Self::Unqueue(_) | Self::Branch(_) => Update::Rejected,
            Self::Home(_) | Self::Open(_) => Update::LoadFailed,
            _ => Update::Error,
        }
    }
}

// Tag both replies and event streams so switching sessions cannot append late output to another chat.
pub struct Bridge {
    commands: mpsc::Sender<(u64, Action)>,
    replies: mpsc::Receiver<(u64, Update)>,
    view: u64,
    current: Arc<AtomicU64>,
}

#[derive(Clone)]
struct Sink {
    tx: mpsc::Sender<(u64, Update)>,
    ctx: egui::Context,
    view: u64,
}
impl Sink {
    fn send(&self, message: Update) {
        if self.tx.send((self.view, message)).is_ok() {
            self.ctx.request_repaint();
        }
    }
    fn send_global(&self, message: Update) {
        if self.tx.send((u64::MAX, message)).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

enum SlowJob {
    Inspect(u64, Page),
    Write(u64, Write),
    Models(Option<String>),
}

enum BackgroundJob {
    SignIn(Login),
    Tasks,
    Archived,
    Trash(Trash),
    Picture(String),
}

fn spawn_slow_worker(api: Api, current: Arc<AtomicU64>, jobs: mpsc::Receiver<(Sink, Option<String>, SlowJob)>) {
    std::thread::spawn(move || {
        for (sink, id, job) in jobs {
            if !matches!(job, SlowJob::Write(..)) && sink.view != current.load(Ordering::Acquire) {
                continue;
            }
            match job {
                SlowJob::Inspect(generation, page) => {
                    let reply = id
                        .as_deref()
                        .ok_or_else(|| "未打开会话".into())
                        .and_then(|id| page.load(&api, id));
                    let image = reply
                        .as_ref()
                        .ok()
                        .filter(|data| data["kind"] == "image")
                        .and_then(|data| data["path"].as_str())
                        .map(str::to_owned);
                    sink.send(Update::Inspection(generation, reply));
                    if let (Some(path), Some(id)) = (image, id)
                        && sink.view == current.load(Ordering::Acquire)
                    {
                        let result = crate::workbench::Picture::load(&sink.ctx, &api, &id, &path);
                        sink.send(Update::PreviewImage(generation, result));
                    }
                }
                SlowJob::Write(ticket, op) => {
                    let reply = id
                        .as_deref()
                        .ok_or_else(|| "未打开会话".into())
                        .and_then(|id| op.apply(&api, id));
                    sink.send(Update::Written(ticket, reply));
                }
                SlowJob::Models(project) => {
                    let reply = match id {
                        Some(id) => api.get(&format!("sessions/{id}/models")),
                        None => api.query("models", &[location(project.as_deref())]),
                    };
                    sink.send(Update::Models(reply));
                }
            }
        }
    });
}

// A cold library can take longer than a keystroke. Drop superseded searches before disk I/O,
// and leave the task list, pictures and message controls responsive during the first scan.
fn spawn_search_worker(api: Api, current: Arc<AtomicU64>, jobs: mpsc::Receiver<(Sink, u64, String)>) {
    std::thread::spawn(move || {
        while let Ok(mut job) = jobs.recv() {
            for newer in jobs.try_iter() {
                job = newer;
            }
            let (sink, generation, query) = job;
            if sink.view == current.load(Ordering::Acquire) {
                sink.send(Update::Search(generation, api.query("search", &[("q", &query)])));
            }
        }
    });
}

fn spawn_background_worker(
    api: Api,
    current: Arc<AtomicU64>,
    jobs: mpsc::Receiver<(Sink, Option<String>, BackgroundJob)>,
) {
    std::thread::spawn(move || {
        for (sink, id, job) in jobs {
            if matches!(job, BackgroundJob::Picture(_)) && sink.view != current.load(Ordering::Acquire) {
                continue;
            }
            match job {
                BackgroundJob::SignIn(op) => sink.send_global(Update::SignIn(op, op.perform(&api))),
                BackgroundJob::Tasks => sink.send(Update::Tasks(api.get("workbench/tasks").map(idea::include))),
                BackgroundJob::Trash(op) => {
                    let result = op.perform(&api);
                    sink.send(Update::Trash(op, result));
                }
                BackgroundJob::Archived => {
                    let reply = api.get("workbench/tasks").and_then(|mut data| {
                        let mut items = data
                            .get_mut("items")
                            .and_then(Value::as_array_mut)
                            .map(std::mem::take)
                            .ok_or("服务未返回完整的归档列表")?;
                        items.retain(|row| row["archived"] == true);
                        let mut result = Value::Object(Default::default());
                        result["hits"] = Value::Array(items);
                        Ok(result)
                    });
                    sink.send(Update::Archived(reply));
                }
                BackgroundJob::Picture(name) => {
                    if let Some(id) = id.as_deref() {
                        let data = api.picture(id, &name);
                        sink.send(Update::Picture(name, data));
                    }
                }
            }
        }
    });
}

impl Bridge {
    pub fn connect(ctx: &egui::Context) -> Self {
        let (commands, requests) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let current = Arc::new(AtomicU64::new(0));
        let shared_view = current.clone();
        let mut sink = Sink {
            tx,
            ctx: ctx.clone(),
            view: u64::MAX,
        };
        std::thread::spawn(move || {
            let api = match Api::start(api::core_command()) {
                Ok(api) => api,
                Err(e) => {
                    sink.send_global(Update::Offline(e));
                    return;
                }
            };
            sink.send_global(Update::Retained(api.retained));
            let (slow_tx, slow_rx) = mpsc::channel();
            let (bg_tx, bg_rx) = mpsc::channel();
            let (search_tx, search_rx) = mpsc::channel();
            spawn_search_worker(api.clone(), shared_view.clone(), search_rx);
            spawn_slow_worker(api.clone(), shared_view.clone(), slow_rx);
            spawn_background_worker(api.clone(), shared_view, bg_rx);
            let mut worker = Worker {
                api,
                project: None,
                id: None,
                live: None,
                sink: sink.clone(),
                slow: slow_tx,
                background: bg_tx,
                search: search_tx,
            };
            loop {
                match requests.recv_timeout(Duration::from_secs(45)) {
                    Ok((view, action)) => {
                        sink.view = view;
                        worker.sink.view = view;
                        let failure = Action::failure(&action);
                        if let Err(e) = worker.handle(action) {
                            sink.send(failure(e));
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if worker.api.get("ping").is_err() {
                            // Always deliver fatal worker-exit disconnects regardless of concurrent view switches.
                            sink.send_global(Update::Offline("本地服务已关闭".into()));
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self {
            commands,
            replies,
            view: 0,
            current,
        }
    }
    pub fn go(&mut self, action: Action) -> bool {
        if matches!(action, Action::Home(_) | Action::Open(_)) {
            self.view += 1;
            self.current.store(self.view, Ordering::Release);
        }
        self.commands.send((self.view, action)).is_ok()
    }
    pub fn next(&self) -> Option<Update> {
        while let Ok((view, reply)) = self.replies.try_recv() {
            if view == self.view || view == u64::MAX {
                return Some(reply);
            }
        }
        None
    }

    #[cfg(test)]
    pub fn fake() -> (Self, TestRequests, TestUpdates) {
        let (commands, requests) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        (
            Self {
                commands,
                replies,
                view: 0,
                current: Arc::new(AtomicU64::new(0)),
            },
            requests,
            tx,
        )
    }
}

#[cfg(test)]
pub type TestRequests = mpsc::Receiver<(u64, Action)>;

#[cfg(test)]
pub type TestUpdates = mpsc::Sender<(u64, Update)>;

struct Worker {
    api: Api,
    project: Option<String>,
    id: Option<String>,
    live: Option<WatchGuard>,
    sink: Sink,
    slow: mpsc::Sender<(Sink, Option<String>, SlowJob)>,
    background: mpsc::Sender<(Sink, Option<String>, BackgroundJob)>,
    search: mpsc::Sender<(Sink, u64, String)>,
}

fn should_skip_event(event: &Value, snapshot_seq: u64) -> bool {
    event["seq"].as_u64().is_some_and(|seq| seq <= snapshot_seq)
}

fn location(project: Option<&str>) -> (&'static str, &str) {
    project.map_or(("no_project", "1"), |path| ("cwd", path))
}

impl Worker {
    fn overview(&self) -> Reply {
        self.api.query(
            "state",
            &[location(self.project.as_deref()), ("connection_choices", "1")],
        )
    }

    fn watch(&mut self, id: String, initial: Option<NewSession>) -> Result<(), String> {
        self.live = None;
        let (events, abort) = self.api.events(&id)?;
        let mut snapshot = self.api.snapshot(&id)?;
        // Even when configuration fails, keep the new session open with the rejected draft.
        // A retry must not create another session or silently send with a different model.
        let configured = initial.map_or(Ok(()), |selection| {
            selection.apply(&mut snapshot["state"], |key, value| {
                self.api
                    .post(&format!("sessions/{id}/config"), &json!({"key":key,"value":value}))
            })
        });
        let snapshot_seq = snapshot["seq"].as_u64().unwrap_or(0);
        self.project = snapshot["state"]["project"].as_str().map(str::to_owned);
        self.id = Some(id.clone());
        self.sink.send(Update::Snapshot(snapshot));
        self.live = Some(WatchGuard::start(
            self.api.clone(),
            id,
            self.sink.clone(),
            snapshot_seq,
            events,
            abort,
        ));
        configured.map_err(|reason| format!("消息未发送，{reason}"))
    }

    fn handle(&mut self, action: Action) -> Result<(), String> {
        let session = self.id.as_ref().map(|id| format!("sessions/{id}"));
        match action {
            Action::Home(project) => {
                self.id = None;
                self.live = None;
                self.project = project;
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Open(id) => {
                self.id = None;
                self.project = None;
                self.watch(id, None)?;
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Export(target) => {
                // The save dialog already committed to this session. Let navigation proceed independently.
                let (api, id, sink) = (self.api.clone(), self.id.clone(), self.sink.clone());
                std::thread::spawn(move || {
                    sink.send_global(Update::Exported(target.save(&api, id.as_deref())));
                });
            }
            Action::Picture(name) => {
                let _ = self
                    .background
                    .send((self.sink.clone(), self.id.clone(), BackgroundJob::Picture(name)));
            }
            Action::Send(body, recipient) => {
                match recipient {
                    Recipient::Session(id) if self.id.as_deref() == Some(&id) => {}
                    Recipient::New(initial) if self.id.is_none() => {
                        let created = self.api.post(
                            "sessions",
                            &json!({
                                "cwd":self.project, "no_project":self.project.is_none(),
                                "expected_models_scope": initial.scope,
                            }),
                        );
                        let session = match created {
                            Ok(data) => data,
                            Err(reason) => {
                                if let Ok(data) = self.overview() {
                                    self.sink.send(Update::Overview(data));
                                }
                                return Err(reason);
                            }
                        };
                        self.watch(text(&session["id"]).into(), Some(initial))?;
                    }
                    _ => return Err("会话已更改，消息未发送".into()),
                }
                let id = self.id.as_ref().ok_or("未选择会话")?;
                self.api.post(&format!("sessions/{id}/message"), &body)?;
                self.sink.send(Update::Sent);
            }
            Action::Branch(n) => {
                let path = session.ok_or("未选择会话")?;
                let reply = self.api.post(&format!("{path}/branch"), &json!({"n":n}))?;
                let id = text(&reply["id"]);
                if id.is_empty() || self.id.as_deref() == Some(id) {
                    return Err("未收到新会话标识".into());
                }
                self.sink.send(Update::Branched(id.to_owned()));
            }
            Action::Unqueue(entry) => {
                let id = self.id.as_deref().ok_or("未选择会话")?;
                let queue_id = entry["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("缺少排队消息标识")?;
                // The server may discard queue images on delivery. Finish decoding before removing anything.
                let mut photos = Vec::new();
                for file in rows(&entry["images"]) {
                    let data = self.api.queued_picture(id, text(&file["picture"]))?;
                    let format = image::guess_format(&data).map_err(|_| "图片格式未知，已取消撤回")?;
                    let photo = attachments::picture(&self.sink.ctx, data, format, attachments::MAX_OUTPUT)?;
                    photos.push((text(&file["name"]).to_owned(), photo));
                }
                self.api
                    .post(&format!("sessions/{id}/unqueue"), &json!({"queue_id":queue_id}))?;
                self.sink.send(Update::Withdrawn(entry, photos));
            }
            Action::Global(endpoint, body) => {
                self.api.post(endpoint, &body)?;
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Flag(id, name, on) => {
                self.api
                    .post(&format!("sessions/{id}/flag"), &json!({"name": name, "on": on}))?;
                self.handle(Action::Tasks)?;
            }
            Action::Session(cmd, body) => {
                let path = session.ok_or("请先创建会话")?;
                let result = self.api.post(&format!("{path}/{cmd}"), &body)?;
                if result["state"].is_object() {
                    self.sink.send(Update::State(result["state"].clone()));
                }
                if matches!(cmd, "flag" | "title") {
                    self.sink.send(Update::Overview(self.overview()?));
                }
            }
            Action::Tasks => {
                let job = (self.sink.clone(), self.id.clone(), BackgroundJob::Tasks);
                if self.background.send(job).is_err() {
                    self.sink.send(Update::Tasks(Err("无法读取会话列表".into())));
                }
            }
            Action::Trash(op) => {
                let job = (self.sink.clone(), None, BackgroundJob::Trash(op.clone()));
                if self.background.send(job).is_err() {
                    self.sink
                        .send(Update::Trash(op, Err("无法访问废纸篓，请重新连接".into())));
                }
            }
            Action::Archived => {
                let job = (self.sink.clone(), self.id.clone(), BackgroundJob::Archived);
                if self.background.send(job).is_err() {
                    self.sink.send(Update::Archived(Err("无法读取归档列表".into())));
                }
            }
            Action::Search(generation, query) => {
                if self.search.send((self.sink.clone(), generation, query)).is_err() {
                    self.sink.send(Update::Search(generation, Err("搜索服务不可用".into())));
                }
            }
            #[cfg(feature = "window-test")]
            Action::Settings => self.sink.send(Update::Settings(self.api.get("settings?no_project=1")?)),
            Action::Inspect(generation, page) => {
                let job = SlowJob::Inspect(generation, page);
                if self.slow.send((self.sink.clone(), self.id.clone(), job)).is_err() {
                    self.sink.send(Update::Inspection(
                        generation,
                        Err("工作台服务不可用，请重新连接".into()),
                    ));
                }
            }
            Action::Write(ticket, op) => {
                if self
                    .slow
                    .send((self.sink.clone(), self.id.clone(), SlowJob::Write(ticket, op)))
                    .is_err()
                {
                    self.sink
                        .send(Update::Written(ticket, Err("操作未提交，请重新连接".into())));
                }
            }
            Action::Models => {
                if self
                    .slow
                    .send((
                        self.sink.clone(),
                        self.id.clone(),
                        SlowJob::Models(self.project.clone()),
                    ))
                    .is_err()
                {
                    self.sink.send(Update::Models(Err("模型列表服务不可用".into())));
                }
            }
            Action::SignIn(op) => {
                if self
                    .background
                    .send((self.sink.clone(), None, BackgroundJob::SignIn(op)))
                    .is_err()
                {
                    self.sink.send_global(Update::SignIn(op, Err("登录服务不可用".into())));
                }
            }
            Action::Storage(ticket) => {
                // A scan of a large workspace must not delay stop, navigation, picture loading or sign-in.
                let api = self.api.clone();
                let sink = self.sink.clone();
                if std::thread::Builder::new()
                    .name("storage-check".into())
                    .spawn(move || sink.send_global(Update::Storage(ticket, api.get("workbench/storage"))))
                    .is_err()
                {
                    self.sink
                        .send_global(Update::Storage(ticket, Err("暂时无法检查".into())));
                }
            }
            Action::VerifyChatGPT(offer) => {
                // A slow sign-in refresh must not queue up pictures, navigation or the stop button.
                let api = self.api.clone();
                let sink = self.sink.clone();
                let proposal = offer.clone();
                if std::thread::Builder::new()
                    .name("chatgpt-check".into())
                    .spawn(move || {
                        let result = api.post("login/check", &proposal);
                        sink.send_global(Update::ChatGPTCheck(proposal, result));
                    })
                    .is_err()
                {
                    self.sink
                        .send_global(Update::ChatGPTCheck(offer, Err("暂时无法验证".into())));
                }
            }
            Action::Activate(choice) => self.activate(choice),
            Action::RefreshDefaults => match self.overview() {
                Ok(data) => self.sink.send(Update::Overview(data)),
                Err(_) => self.sink.send(Update::DefaultsFailed),
            },
            Action::Refresh => {
                if let (Some(id), Some(live)) = (&self.id, &self.live) {
                    live.refresh(self.api.snapshot(id)?);
                }
                self.sink.send(Update::Overview(self.overview()?));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_foreground_operation_can_reject_a_pending_submission() {
        for action in [
            Action::Send(Value::Null, Recipient::Session("s1".into())),
            Action::Unqueue(Value::Null),
            Action::Branch(2),
        ] {
            assert!(matches!(action.failure()("failed".into()), Update::Rejected(_)));
        }
        for action in [
            Action::Models,
            Action::Archived,
            Action::Session("flag", Value::Null),
            Action::Refresh,
        ] {
            assert!(matches!(action.failure()("failed".into()), Update::Error(_)));
        }
        for action in [Action::Open("existing".into()), Action::Home(None)] {
            assert!(matches!(action.failure()("failed".into()), Update::LoadFailed(_)));
        }
    }

    pub(super) fn without_workers() -> (Worker, mpsc::Receiver<(u64, Update)>) {
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            api: Api::from_address("http://127.0.0.1:1/?token=offline").unwrap(),
            project: None,
            id: Some("s1".into()),
            live: None,
            sink: Sink {
                tx,
                ctx: egui::Context::default(),
                view: 1,
            },
            slow: mpsc::channel().0,
            background: mpsc::channel().0,
            search: mpsc::channel().0,
        };
        (worker, rx)
    }

    #[test]
    fn a_stale_send_neither_changes_sessions_nor_falls_back_to_creating_one() {
        let (mut worker, _rx) = without_workers();
        for id in [Some("new".to_owned()), None] {
            worker.id = id.clone();
            let action = Action::Send(json!({}), Recipient::Session("old".into()));
            assert_eq!(worker.handle(action).unwrap_err(), "会话已更改，消息未发送");
            assert_eq!(worker.id, id);
        }
    }

    #[test]
    fn export_rejection_follows_the_save_panel_across_views() {
        let (mut worker, rx) = without_workers();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("会话.md");
        let target = api::export::Export::new("original", file.clone(), api::export::Format::Markdown).unwrap();
        worker.id = Some("switched".into());
        worker.handle(Action::Export(target)).unwrap();
        let event = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(matches!(event, (u64::MAX, Update::Exported(Err(_)))));
        assert!(!file.exists());
    }

    #[test]
    fn closed_background_workers_do_not_leave_folders_or_models_loading_forever() {
        let (mut worker, rx) = without_workers();
        worker.handle(Action::Archived).unwrap();
        worker.handle(Action::Trash(Trash::List)).unwrap();
        worker.handle(Action::Tasks).unwrap();
        worker.handle(Action::Models).unwrap();
        assert!(matches!(rx.try_recv(), Ok((1, Update::Archived(Err(_))))));
        assert!(matches!(rx.try_recv(), Ok((1, Update::Trash(Trash::List, Err(_))))));
        assert!(matches!(rx.try_recv(), Ok((1, Update::Tasks(Err(_))))));
        assert!(matches!(rx.try_recv(), Ok((1, Update::Models(Err(_))))));
    }

    #[test]
    fn a_closed_inspection_worker_returns_a_scoped_failure() {
        let (mut worker, rx) = without_workers();
        worker.handle(Action::Inspect(12, Page::Changes)).unwrap();
        assert!(matches!(rx.try_recv(), Ok((1, Update::Inspection(12, Err(_))))));
    }

    #[test]
    fn previous_chat_cannot_write_into_current_chat() {
        let (commands, _) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let mut bridge = Bridge {
            commands,
            replies,
            view: 0,
            current: Arc::new(AtomicU64::new(0)),
        };
        bridge.go(Action::Home(None));
        tx.send((0, Update::Error("old".into()))).unwrap();
        tx.send((1, Update::Sent)).unwrap();
        assert!(matches!(bridge.next(), Some(Update::Sent)));
        assert!(bridge.next().is_none());
        let sink = Sink {
            tx,
            ctx: egui::Context::default(),
            view: 0,
        };
        // Fatal worker disconnects use send_global so concurrent session switches cannot drop them.
        sink.send_global(Update::Offline("未启动".into()));
        bridge.go(Action::Open("next".into()));
        assert!(matches!(bridge.next(), Some(Update::Offline(_))));
    }

    #[test]
    fn snapshot_seq_deduplicates_already_replayed_events() {
        assert!(should_skip_event(&json!({"type": "user", "seq": 4}), 5));
        assert!(should_skip_event(&json!({"type": "user", "seq": 5}), 5));
        assert!(!should_skip_event(&json!({"type": "text", "seq": 6}), 5));
        // Older backends without snapshot seq (0) still deliver seq >= 1 events.
        assert!(!should_skip_event(&json!({"type": "user", "seq": 1}), 0));
        assert!(!should_skip_event(&json!({"type": "title"}), 5));
    }

    #[test]
    fn slow_workbench_request_does_not_block_interactive_session_actions() {
        assert_interrupts_work(Action::Models);
    }

    #[test]
    fn chatgpt_check_does_not_block_interactive_session_actions() {
        assert_interrupts_work(Action::VerifyChatGPT(json!({"id":"offer"})));
    }

    #[test]
    fn a_storage_scan_does_not_block_interactive_session_actions() {
        assert_interrupts_work(Action::Storage(42));
    }

    fn assert_interrupts_work(action: Action) {
        let scan = matches!(action, Action::Storage(42));
        let check = matches!(action, Action::VerifyChatGPT(_));
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let release = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = release.clone();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let gate = gate.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 1024];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    if req.contains("/api/sessions/s1/models")
                        || req.contains("/api/login/check")
                        || req.starts_with("GET /api/workbench/storage")
                    {
                        while !gate.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 13\r\n\r\n{\"models\":[]}",
                        );
                    } else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}",
                        );
                    }
                });
            }
        });
        let api = Api::from_address(&format!("http://127.0.0.1:{port}/?token=tok")).unwrap();
        let (tx, rx) = mpsc::channel();
        let current = Arc::new(AtomicU64::new(1));
        let (slow_tx, slow_rx) = mpsc::channel();
        let (bg_tx, _bg_rx) = mpsc::channel();
        spawn_slow_worker(api.clone(), current, slow_rx);
        let mut worker = Worker {
            api,
            project: None,
            id: Some("s1".into()),
            live: None,
            sink: Sink {
                tx,
                ctx: egui::Context::default(),
                view: 1,
            },
            slow: slow_tx,
            background: bg_tx,
            search: mpsc::channel().0,
        };
        let started = std::time::Instant::now();
        worker.handle(action).unwrap();
        worker.handle(Action::Session("interrupt", json!({}))).unwrap();
        release.store(true, Ordering::Release);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "slow action blocked interrupt"
        );
        let result = rx.recv_timeout(Duration::from_secs(2));
        if scan {
            assert!(matches!(result, Ok((u64::MAX, Update::Storage(42, Ok(data)))) if data["models"].is_array()));
        } else if check {
            assert!(matches!(result, Ok((u64::MAX, Update::ChatGPTCheck(p, Ok(_)))) if p["id"] == "offer"));
        } else {
            assert!(matches!(result, Ok((1, Update::Models(_)))));
        }
        server.join().unwrap();
    }
}
