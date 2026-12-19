//! A failed session switch is never a blank, sendable conversation in the previous directory.
use super::*;

#[derive(Clone)]
pub(super) struct Location {
    session: Option<String>,
    cwd: Option<String>,
    group: String,
    linked: Option<String>,
}

pub(super) struct Opening {
    pub copy: Option<folders::DraftCopy>,
    session: Option<String>,
    from: Option<Location>,
    problem: Option<String>,
}

impl App {
    pub(super) fn begin_opening(&mut self, action: &Action) {
        let from = if let Some(previous) = self.opening.take() {
            previous.from
        } else if self.loading {
            None
        } else {
            Some(self.location())
        };
        let session = match action {
            Action::Home(folder) => {
                self.cwd = folder.clone();
                None
            }
            Action::Open(id) => {
                self.cwd = None;
                self.group = self.projects.group(id).to_owned();
                self.linked = None;
                Some(id.clone())
            }
            _ => unreachable!("Only locations can be opened"),
        };
        self.opening = Some(Opening {
            copy: None,
            session,
            from,
            problem: None,
        });
    }

    pub(super) fn location(&self) -> Location {
        Location {
            session: self.chat.state["id"].as_str().map(str::to_owned),
            cwd: self.cwd.clone(),
            group: self.group.clone(),
            linked: self.linked.clone(),
        }
    }

    pub(super) fn go_back(&mut self, location: Location) {
        let target = location.session.map(Action::Open).unwrap_or(Action::Home(location.cwd));
        if self.navigate(target) {
            self.group = location.group;
            self.linked = location.linked;
        }
    }

    pub(super) fn resume_destination(&mut self) -> Action {
        if let Some(target) = self.opening.as_mut() {
            target.problem = None;
            if let Some(id) = &target.session {
                return Action::Open(id.clone());
            }
        }
        let location = self.location();
        location.session.map(Action::Open).unwrap_or(Action::Home(location.cwd))
    }

    pub(super) fn fail_opening(&mut self, error: &str) -> bool {
        let Some(target) = self.opening.as_mut() else {
            return false;
        };
        self.loading = false;
        if target.session.is_some() && self.chat.state["id"].as_str() == target.session.as_deref() {
            // The stream and session snapshot succeeded. Only the subsequent defaults lookup failed.
            self.opening = None;
            self.restore_draft();
            self.error = format!("会话已打开，连接设置刷新失败。{error}");
        } else {
            target.problem = Some(error.to_owned());
        }
        true
    }

    pub(super) fn opening_title(&self) -> Option<&str> {
        let target = self.opening.as_ref()?;
        let id = target.session.as_ref()?;
        Some(
            rows(&self.tasks["items"])
                .iter()
                .find(|row| row["id"] == *id)
                .and_then(|row| row["title"].as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("会话"),
        )
    }

    pub(super) fn opening_view(&mut self, ui: &mut Ui) {
        let Some(target) = self.opening.as_ref() else { return };
        let mut retry = false;
        let mut back = false;
        let mut new_chat = false;
        let height = ui.available_height();
        ScrollArea::vertical().id_salt("opening").show(ui, |ui| {
            ui.add_space(((height - 162.) * 0.42).max(8.));
            centered(ui, 480., |ui| {
                let Some(error) = &target.problem else {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(if target.session.is_some() {
                            "正在打开会话…"
                        } else {
                            "正在准备工作目录…"
                        });
                    });
                    return;
                };
                let heading = if target.session.is_some() {
                    "无法打开会话"
                } else {
                    "无法打开工作目录"
                };
                ui.heading(heading);
                ui.add_space(8.);
                show_error(ui, error);
                ui.add_space(14.);
                ui.horizontal_wrapped(|ui| {
                    let label = if self.disconnected {
                        "重新连接"
                    } else {
                        "重试打开"
                    };
                    retry = ripple::primary(ui, label, true);
                    if !self.disconnected {
                        if target.from.is_some() {
                            back = ui.button("返回上一页").clicked();
                        }
                        new_chat = ui.button("新建空白对话").clicked();
                    }
                });
            });
        });
        if retry {
            if self.disconnected {
                self.reconnect(ui.ctx());
            } else {
                self.loading = true;
                self.error.clear();
                let action = self.resume_destination();
                self.dispatch(action);
            }
        } else if back {
            if let Some(origin) = self.opening.as_mut().and_then(|v| v.from.take()) {
                self.go_back(origin);
            }
        } else if new_chat {
            self.new_chat(String::new());
        }
    }
}
