//! Each worker is a separate desktop process on the same temporary profile.
use super::*;
use std::fs;

#[derive(Clone, Copy)]
pub(super) enum Check {
    Ready,
    Written,
    Compare,
    Disk,
    Attach,
    Preview,
    Name,
    Save,
    Finish,
    Reopen,
    Recovered,
}

use Check::*;

pub(super) const WRITER: &[Step] = &[
    Click("描述一个任务，或直接粘贴代码…"),
    Race(Ready),
    Race(Written),
    Race(Compare),
    Click("查看两个版本"),
    See("草稿冲突"),
    Click("本机已存"),
    Race(Disk),
    Press(Key::Escape),
    Race(Attach),
    AttachmentCount(1),
    WindowClose,
    See("关闭前检查"),
    Click("保存副本…"),
    See("保存到本机？"),
    Click("核对内容"),
    See("随附笔记.txt"),
    Race(Preview),
    Click("返回保存确认"),
    Click("新对话"),
    Race(Name),
    Race(Save),
    Click("确认保存"),
    See("副本已保存。原稿和文件保持不变。"),
    Press(Key::Escape),
    Race(Finish),
    WindowClose,
    Click("仍然关闭"),
];

pub(super) const READER: &[Step] = &[
    Race(Reopen),
    Shortcut(Key::Comma),
    Click("草稿"),
    Click("完整副本"),
    Click("对话 · 本机已存的草稿"),
    Shot("copy", "随附笔记.txt"),
    Click("填入输入框"),
    AttachmentCount(1),
    Race(Recovered),
    Shortcut(Key::Comma),
    Click("存储"),
    Click("检查本机存储"),
    Shot("storage", "1 份文字草稿 · 6 份完整副本"),
    Press(Key::Escape),
    WindowClose,
    Click("仍然关闭"),
];

fn barrier(ctx: &Context, dir: &Path, stage: &str) -> bool {
    let signal = dir.join(stage);
    if !signal.exists() {
        fs::write(signal, "ready").unwrap();
    }
    // Background windows may be occluded. No global clipboard, OS focus permission or time-based winner.
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    dir.join(format!("go-{stage}")).exists()
}

impl Check {
    pub(super) fn run(
        self,
        ctx: &Context,
        dir: &Path,
        tour: &mut Tour,
        draft: &Draft,
        local: &drafts::Drafts,
    ) -> bool {
        let expected = || fs::read_to_string(dir.join("input.txt")).unwrap();
        let saved = || fs::read_to_string(dir.join("saved.txt")).unwrap();
        match self {
            Ready => {
                assert!(draft.is_empty());
                if !barrier(ctx, dir, "ready") {
                    return false;
                }
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("input-message")));
                tour.events.push(Event::Text(expected()));
            }
            Written => {
                assert_eq!(draft.text, expected(), "the focused editor must accept its own input");
                let Some(hint) = local.hint(&draft.text) else {
                    return false;
                };
                assert!(matches!(hint, "正文已暂存" | "草稿有冲突"), "unresolved draft: {hint}");
                if !barrier(ctx, dir, "written") {
                    return false;
                }
            }
            Compare => {
                let winner = draft.text == saved();
                let status = if winner { "正文已暂存" } else { "草稿有冲突" };
                assert_eq!(local.hint(&draft.text), Some(status));
                if winner {
                    let last = WRITER.iter().position(|s| matches!(s, Race(Attach))).unwrap() - 1;
                    tour.skipped += last - tour.next;
                    tour.next = last;
                }
            }
            Disk => {
                assert!(visible(ctx, false).iter().any(|(label, _)| label == &saved()));
                assert_eq!(draft.text, expected());
            }
            Attach => {
                assert_eq!(draft.text, expected());
                tour.drops.push(egui::DroppedFile {
                    path: Some(dir.join("随附笔记.txt")),
                    ..Default::default()
                });
            }
            Preview => {
                let note = fs::read_to_string(dir.join("随附笔记.txt")).unwrap();
                let labels = visible(ctx, false);
                for text in [expected(), note] {
                    assert!(labels.iter().any(|(shown, _)| *shown == text));
                }
                assert!(!labels.iter().any(|(shown, _)| shown == "确认保存"));
            }
            Name => {
                let label = if draft.text == saved() {
                    "本机已存的草稿"
                } else {
                    draft.text.lines().next().unwrap()
                };
                tour.events.push(Event::Text(label.to_owned()));
            }
            Save => return barrier(ctx, dir, "review"),
            Finish => {
                assert_eq!(draft.text, expected());
                assert_eq!(draft.attachments.len(), 1);
                return barrier(ctx, dir, "copied");
            }
            Reopen => {
                assert_eq!(draft.text, saved());
                assert_eq!(local.hint(&draft.text), Some("已恢复正文"));
                assert!(draft.attachments.is_empty());
            }
            Recovered => {
                let note = fs::read_to_string(dir.join("note.txt")).unwrap();
                assert_eq!(draft.text, saved());
                let file = &draft.attachments[0];
                assert_eq!(file.name, "随附笔记.txt");
                assert!(matches!(&file.result, Some(Ok(Content::Text(data))) if **data == note));
            }
        }
        true
    }
}
