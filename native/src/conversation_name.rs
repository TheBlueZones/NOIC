//! The visible conversation name and an unfinished rename have separate lifetimes.
use super::*;

pub(super) struct Rename {
    original: String,
    draft: String,
}

pub(super) fn display_name(row: &Value) -> &str {
    if row["image_title"] == true {
        "图片消息"
    } else {
        text(&row["title"])
    }
}

fn first_line(message: &UserMessage) -> String {
    let (prompt, files) = attachments::split_text(clean_prompt(&message.text));
    let first = prompt.trim().lines().next().unwrap_or_else(|| {
        files
            .first()
            .map_or(if message.image_count > 0 { "图片消息" } else { "" }, |(name, _)| name)
    });
    // Match session.clip_title while the first turn is still being written to the transcript.
    if first.chars().nth(80).is_none() {
        return first.into();
    }
    let mut short: String = first.chars().take(79).collect();
    if let Some(at) = short.rfind(' ')
        && short[..at].chars().count() > 40
    {
        short.truncate(at);
    }
    format!("{}…", short.trim_end_matches([' ', ',', ';', ':', '-']))
}

impl App {
    pub(super) fn sync_title(&mut self) {
        let name = display_name(&self.chat.state);
        self.title = if name.trim().is_empty() {
            self.chat
                .messages
                .iter()
                .find_map(|m| match m {
                    Message::User(question) => Some(first_line(question)),
                    _ => None,
                })
                .unwrap_or_default()
        } else {
            name.to_owned()
        };
    }

    pub(super) fn rename_field(&mut self, ui: &mut Ui) {
        ui.label("会话名称");
        let id = egui::Id::new(("conversation-name", text(&self.chat.state["id"])));
        let enter = crate::input::enter_in_menu(ui.ctx(), id);
        let mut edit = self.rename.take().unwrap_or_else(|| Rename {
            original: self.title.clone(),
            draft: self.title.clone(),
        });
        ui.add(
            TextEdit::singleline(&mut edit.draft)
                .id(id)
                .char_limit(200)
                .hint_text("留空使用首条消息"),
        );
        if edit.original != self.title {
            ui.weak("会话名称已更新，保存后将改用上面的名称。");
        }
        if ui.button("保存名称").clicked() || enter {
            self.dispatch(Action::Session("title", json!({"title":edit.draft})));
            ui.close();
        } else if edit.draft != edit.original {
            self.rename = Some(edit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_generated_image_title_is_localized_across_renames() {
        let ctx = Context::default();
        let (mut app, _rx, _tx, _dir) = super::super::tests::test_app(&ctx);
        app.chat.state = json!({"title":"Image message", "image_title":true});
        app.chat
            .apply(&json!({"type":"user","images":1,"text":"(see the image)"}));
        app.sync_title();
        assert_eq!(app.title, "图片消息");
        assert_eq!(session_title(&app.chat.state), "图片消息");
        app.chat.apply(&json!({"type":"title","title":"Image message"}));
        app.sync_title();
        assert_eq!(app.title, "Image message");
        assert_eq!(session_title(&app.chat.state), "Image message");
    }

    #[test]
    fn file_only_and_picture_only_prompts_do_not_expose_the_contents_or_hidden_suffixes() {
        let mut prompt = String::new();
        attachments::append_text(&mut prompt, "校对.md", "不得进入会话名称");
        prompt.push_str("\n\n");
        prompt.push_str(RESTATE);
        assert_eq!(first_line(&UserMessage::from(prompt.as_str())), "校对.md");
        let photo = UserMessage {
            image_count: 1,
            ..UserMessage::default()
        };
        assert_eq!(first_line(&photo), "图片消息");
        let sentence = format!("{} {}", "中".repeat(53), "文".repeat(56));
        assert_eq!(
            first_line(&UserMessage::from(sentence.as_str())),
            format!("{}…", "中".repeat(53))
        );
    }
}
