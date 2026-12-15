use crate::api::{self, Api, Reply};
use crate::chat::text;
use crate::workbench::{Page, Write};
use eframe::egui;
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub enum Action {
    Home(Option<String>),
    Open(String),
    Send(Value),
    Session(&'static str, Value),
    Global(&'static str, Value),
    Search(String),
    Archived(Option<String>),
    More(Option<String>),
    Settings,
    Models,
    Inspect(Page),
    Write(Write),
    Refresh,
}

pub enum Update {
    Overview(Value),
    Snapshot(Value),
    Event(Value),
    State(Value),
    Settings(Value),
    Models(Value),
    Inspection(Page, Reply),
    Written(Reply),
    Search(String, Value),
    Archived(Value),
    Sent,
    Offline(String),
    Error(String),
}

// Tag both replies and event streams so switching sessions cannot append late output to another chat.
pub struct Bridge {
    commands: mpsc::Sender<(u64, Action)>,
    replies: mpsc::Receiver<(u64, Update)>,
    view: u64,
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
}

impl Bridge {
    pub fn connect(ctx: &egui::Context) -> Self {
        let (commands, requests) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let mut sink = Sink {
            tx,
            ctx: ctx.clone(),
            view: u64::MAX,
        };
        std::thread::spawn(move || {
            let api = match Api::start(api::core_command()) {
                Ok(api) => api,
                Err(e) => {
                    sink.send(Update::Offline(e));
                    return;
                }
            };
            let mut worker = Worker {
                api,
                project: None,
                expanded: Vec::new(),
                id: None,
                live: Arc::new(()),
                sink: sink.clone(),
            };
            loop {
                match requests.recv_timeout(Duration::from_secs(45)) {
                    Ok((view, action)) => {
                        sink.view = view;
                        worker.sink.view = view;
                        if let Err(e) = worker.handle(action) {
                            sink.send(Update::Error(e));
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if worker.api.get("ping").is_err() {
                            sink.send(Update::Offline("本地服务已关闭".into()));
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
        }
    }
    pub fn go(&mut self, action: Action) -> bool {
        if matches!(action, Action::Home(_) | Action::Open(_)) {
            self.view += 1;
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
}

struct Worker {
    api: Api,
    project: Option<String>,
    expanded: Vec<Option<String>>,
    id: Option<String>,
    live: Arc<()>,
    sink: Sink,
}

impl Worker {
    fn overview(&self) -> Reply {
        let location = match self.project.as_deref() {
            Some(path) => ("cwd", path),
            None => ("no_project", "1"),
        };
        let all = self
            .expanded
            .iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        let loose = if self.expanded.contains(&None) { "1" } else { "0" };
        self.api.query(
            "state",
            &[location, ("projects", "200"), ("all", &all), ("all_no_project", loose)],
        )
    }

    fn watch(&mut self, id: String) -> Result<(), String> {
        self.live = Arc::new(());
        let mut events = self.api.events(&id)?;
        let snapshot = self.api.get(&format!("sessions/{id}"))?;
        self.project = snapshot["state"]["project"].as_str().map(str::to_owned);
        self.id = Some(id);
        self.sink.send(Update::Snapshot(snapshot));
        let active = Arc::downgrade(&self.live);
        let sink = self.sink.clone();
        std::thread::spawn(move || {
            loop {
                let result = events.next();
                if active.upgrade().is_none() {
                    break;
                }
                match result {
                    Ok(event) if !event.is_null() => sink.send(Update::Event(event)),
                    Ok(_) => (),
                    Err(e) => {
                        sink.send(Update::Offline(e));
                        break;
                    }
                }
            }
        });
        Ok(())
    }

    fn handle(&mut self, action: Action) -> Result<(), String> {
        let session = self.id.as_ref().map(|id| format!("sessions/{id}"));
        match action {
            Action::Home(project) => {
                self.id = None;
                self.live = Arc::new(());
                self.project = project;
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Open(id) => {
                self.id = None;
                self.watch(id)?;
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Send(body) => {
                if self.id.is_none() {
                    let session = self.api.post(
                        "sessions",
                        &json!({"cwd":self.project,"no_project":self.project.is_none()}),
                    )?;
                    self.watch(text(&session["id"]).into())?;
                }
                let id = self.id.as_ref().ok_or("未选择会话")?;
                self.api.post(&format!("sessions/{id}/message"), &body)?;
                self.sink.send(Update::Sent);
            }
            Action::Global(endpoint, body) => {
                let data = self.api.post(endpoint, &body)?;
                if endpoint == "login" {
                    self.sink.send(Update::Settings(self.api.get("settings?no_project=1")?));
                } else if endpoint == "settings" || endpoint == "provider" {
                    self.sink.send(Update::Settings(data));
                }
                self.sink.send(Update::Overview(self.overview()?));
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
            Action::More(project) => {
                if !self.expanded.contains(&project) {
                    self.expanded.push(project);
                }
                self.sink.send(Update::Overview(self.overview()?));
            }
            Action::Archived(project) => {
                self.sink.send(Update::Archived(self.api.archived(project.as_deref())?));
            }
            Action::Search(q) => {
                let results = self.api.query("search", &[("q", &q)])?;
                self.sink.send(Update::Search(q, results));
            }
            Action::Settings => self.sink.send(Update::Settings(self.api.get("settings?no_project=1")?)),
            Action::Inspect(page) => {
                let reply = self
                    .id
                    .as_deref()
                    .ok_or_else(|| "未打开会话".into())
                    .and_then(|id| page.load(&self.api, id));
                self.sink.send(Update::Inspection(page, reply));
            }
            Action::Write(op) => {
                let reply = self
                    .id
                    .as_deref()
                    .ok_or_else(|| "未打开会话".into())
                    .and_then(|id| op.apply(&self.api, id));
                self.sink.send(Update::Written(reply));
            }
            Action::Models => {
                let path = session.ok_or("未打开会话")?;
                self.sink.send(Update::Models(self.api.get(&format!("{path}/models"))?));
            }
            Action::Refresh => {
                if let Some(path) = session {
                    self.sink.send(Update::Snapshot(self.api.get(&path)?));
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
    fn previous_chat_cannot_write_into_current_chat() {
        let (commands, _) = mpsc::channel();
        let (tx, replies) = mpsc::channel();
        let mut bridge = Bridge {
            commands,
            replies,
            view: 0,
        };
        bridge.go(Action::Home(None));
        tx.send((0, Update::Error("old".into()))).unwrap();
        tx.send((1, Update::Sent)).unwrap();
        assert!(matches!(bridge.next(), Some(Update::Sent)));
        assert!(bridge.next().is_none());
        tx.send((u64::MAX, Update::Offline("未启动".into()))).unwrap();
        assert!(matches!(bridge.next(), Some(Update::Offline(_))));
    }
}
