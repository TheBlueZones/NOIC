//! The server branches by top-level question number, irrespective of intermediate replies and steering.
use super::*;

pub(super) fn last_answer(chat: &Conversation, index: usize) -> Option<usize> {
    let turn = chat.turns.get(index)?;
    turn.number?;
    (turn.start..chat.end(index))
        .rev()
        .find(|&i| matches!(chat.messages[i], Message::Assistant(..)))
}

pub(super) fn button(ui: &mut Ui, chat: &Conversation, sending: bool) -> bool {
    let ready = !chat.busy() && !sending;
    let hint = if ready {
        "从此轮新建会话分支"
    } else {
        "任务结束后可新建会话分支"
    };
    ui.add_enabled_ui(ready, |ui| tool(ui, "git", hint)).inner
}

impl App {
    pub(super) fn branch_dialog(&mut self, ctx: &Context) {
        let Some(index) = self.branch else {
            return;
        };
        let Some((n, question)) = self.chat.turns.get(index).and_then(|turn| {
            let Message::User(user) = self.chat.messages.get(turn.start)? else {
                return None;
            };
            Some((turn.number?, navigation::question(user)))
        }) else {
            self.branch = None;
            return;
        };
        let mut create = false;
        let mut cancel = false;
        let ready = !self.chat.busy() && self.pending.is_none() && !self.disconnected;
        let close = ripple::dialog(ctx, "git", "新建会话分支", 430., |ui| {
            ui.add(egui::Label::new(format!("第 {} 轮　{}", index + 1, question)).truncate());
            ui.add_space(6.);
            ui.label("新会话会保留到这一轮为止的问答。原会话和草稿都会保留。");
            ui.weak("两个会话共用当前工作目录，创建分支不会回滚文件。");
            (create, cancel) = ripple::confirm_row(ui, "创建分支", ready);
        });
        if close || cancel || create {
            self.branch = None;
        }
        if create && !close && !self.workbench.prevent_leave() && self.cards.close() {
            self.error.clear();
            self.pending = self.dispatch(Action::Branch(n)).then_some(Pending::Branch);
        }
    }

    pub(super) fn open_branch(&mut self, id: String) {
        self.pending = None;
        self.next_poll = Instant::now();
        let assigned = if self.group.is_empty() {
            Ok(())
        } else {
            self.projects.assign(&id, &self.group)
        };
        if self.navigate(Action::Open(id)) {
            self.linked = None;
            if let Err(error) = assigned {
                self.error = format!("分支已创建，无法加入原项目。{error}");
            }
        }
    }
}
