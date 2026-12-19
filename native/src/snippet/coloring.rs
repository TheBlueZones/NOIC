//! Keep typing independent of the syntax parser. Only immutable formatting ever comes back.
use super::{Color32, LayoutJob, Palette, Ui, append, egui, highlight};
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::Duration;

struct Paint {
    language: String,
    dark: bool,
    preview: LayoutJob,
    colored: OnceLock<LayoutJob>,
}

impl Paint {
    fn visible(&self) -> &LayoutJob {
        self.colored.get().unwrap_or(&self.preview)
    }
}

// Reuse colors only on identical whole lines. The changed lines use the normal foreground until
// the lexer has caught up, including cases where a new comment changes later lines.
fn preview(previous: Option<&LayoutJob>, text: &str, ink: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let Some(old) = previous.filter(|old| old.sections.len() > 1) else {
        append(&mut job, text, ink, Color32::TRANSPARENT);
        return job;
    };
    let mut left = 0;
    for (a, b) in text.split_inclusive('\n').zip(old.text.split_inclusive('\n')) {
        if a != b {
            break;
        }
        left += a.len();
    }
    let mut right = 0;
    for (a, b) in text[left..]
        .split_inclusive('\n')
        .rev()
        .zip(old.text[left..].split_inclusive('\n').rev())
    {
        if a != b {
            break;
        }
        right += a.len();
    }
    let copy = |job: &mut LayoutJob, from: usize, to: usize| {
        for part in &old.sections {
            let lo = part.byte_range.start.max(from);
            let hi = part.byte_range.end.min(to);
            if lo < hi {
                job.append(&old.text[lo..hi], 0., part.format.clone());
            }
        }
    };
    copy(&mut job, 0, left);
    append(&mut job, &text[left..text.len() - right], ink, Color32::TRANSPARENT);
    copy(&mut job, old.text.len() - right, old.text.len());
    debug_assert_eq!(job.text, text);
    job
}

fn worker(ctx: egui::Context) -> Option<mpsc::Sender<Weak<Paint>>> {
    let (tx, rx) = mpsc::channel::<Weak<Paint>>();
    std::thread::Builder::new()
        .name("noic-colors".into())
        .spawn(move || {
            while let Ok(mut request) = rx.recv() {
                // A key repeat can outrun a large parse. Queued requests do not keep old buffers alive.
                while let Ok(newer) = rx.recv_timeout(Duration::from_millis(70)) {
                    request = newer;
                }
                if let Some(work) = request.upgrade() {
                    let job = highlight(&work.preview.text, &work.language, work.dark);
                    if job.text == work.preview.text && Arc::strong_count(&work) > 1 {
                        let _ = work.colored.set(job);
                        ctx.request_repaint();
                    }
                }
            }
        })
        .ok()?;
    Some(tx)
}

#[derive(Default)]
pub struct Coloring {
    pub(super) blocks: super::blocks::Blocks,
    pub(super) reveal: Option<usize>,
    channel: Option<mpsc::Sender<Weak<Paint>>>,
    current: Option<Arc<Paint>>,
}

impl Coloring {
    pub(crate) fn layout(&mut self, ui: &Ui, text: &str, language: &str) -> LayoutJob {
        if text.len() <= 512 || text.len() > 128 * 1024 || matches!(language, "diff" | "patch" | "mermaid" | "mmd")
        {
            self.current = None;
            return super::job(ui, text, language);
        }
        let dark = ui.visuals().dark_mode;
        let previous = self
            .current
            .as_ref()
            .filter(|p| p.language == language && p.dark == dark);
        if let Some(p) = previous
            && p.preview.text == text
        {
            return p.visible().clone();
        }
        let current = Arc::new(Paint {
            language: language.into(),
            dark,
            preview: preview(previous.map(|p| p.visible()), text, Palette::new(dark).ink),
            colored: OnceLock::new(),
        });
        if self.channel.is_none() {
            self.channel = worker(ui.ctx().clone());
        }
        if let Some(channel) = &self.channel
            && channel.send(Arc::downgrade(&current)).is_err()
        {
            self.channel = None;
        }
        let result = current.visible().clone();
        self.current = Some(current);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provisional_colors_never_change_bytes_or_move_character_boundaries() {
        let old = highlight("let n = 1;\n// 关闭 🌕\nlet s = 3;\n", "rs", true);
        let ink = Palette::new(true).ink;
        for src in [
            "",
            "\n",
            "let n = 1;",
            "let n = 1;\n// 关联 🌑\nlet s = 3;\n",
            "let n = 1;\nlet s = 3;\n",
            "🌕\nlet s = 3;\n",
            "// 关闭 🌕\nlet s = 3;\n",
            "let n = 1;\n// 关闭 🌕\nlet s = 3;\n\n",
            "let n = 1;\n// 关闭 🌕\nlet s = 3;",
        ] {
            let job = preview(Some(&old), src, ink);
            assert_eq!(job.text, src);
            let joined = job
                .sections
                .iter()
                .map(|s| &job.text[s.byte_range.clone()])
                .collect::<String>();
            assert_eq!(joined, src);
            if src.starts_with("let n = 1;\n") {
                assert_eq!(job.sections[0].format, old.sections[0].format);
            }
        }
    }

    #[test]
    fn a_burst_keeps_only_the_latest_source_and_uses_its_own_theme() {
        let ctx = egui::Context::default();
        let mut colors = Coloring::default();
        let mut last = Weak::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let old = "x = 1 # 甲\n".repeat(90);
                let new = "y = 2 # 乙\n".repeat(90);
                assert_eq!(colors.layout(ui, &old, "py").text, old);
                last = Arc::downgrade(colors.current.as_ref().unwrap());
                assert_eq!(colors.layout(ui, &new, "py").text, new);
                let current = colors.current.as_ref().unwrap();
                assert_eq!(current.preview.text, new);
                assert_eq!(current.dark, ui.visuals().dark_mode);
            });
        });
        let current = colors.current.as_ref().unwrap();
        let start = std::time::Instant::now();
        while current.colored.get().is_none() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(last.upgrade().is_none());
        assert_eq!(current.colored.get().unwrap().text, current.preview.text);
        assert!(current.visible().sections.len() > 1);
    }
}
