//! Keep a single editable document and a single undo stack. Cache runs of whole lines in the
//! font system instead of rebuilding a separate mesh for each line on every keystroke.
use super::{LayoutJob, Ui, egui};
use std::sync::Arc;

const LINES: usize = 96;

#[derive(Default)]
pub(super) struct Blocks {
    // Byte offsets immediately after a newline. Neither end of the document needs a marker.
    starts: Vec<usize>,
    previous: Option<Arc<LayoutJob>>,
}

impl Blocks {
    fn update(&mut self, text: &str) {
        let old = self.previous.as_ref().map_or("", |p| p.text.as_str());
        if old == text {
            return;
        }
        // Preserve the boundaries in an unchanged suffix even when a newline was inserted near the top.
        // Coarse prefix and suffix lengths only need to be conservative, so compare whole KiB at once.
        let left = old
            .as_bytes()
            .chunks(1024)
            .zip(text.as_bytes().chunks(1024))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum::<usize>();
        let right = old.as_bytes()[left..]
            .rchunks(1024)
            .zip(text.as_bytes()[left..].rchunks(1024))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum::<usize>();
        let keep = self.starts.partition_point(|&n| n <= left && n < text.len());
        let before = if keep == 0 { 0 } else { self.starts[keep - 1] };
        let suffix = self.starts.partition_point(|&n| n <= old.len() - right);
        let tail = self.starts[suffix..]
            .iter()
            .map(|&b| text.len() - (old.len() - b))
            .collect::<Vec<_>>();
        let after = tail.first().copied().unwrap_or(text.len());
        self.starts.truncate(keep);
        let mut rows = 0;
        let mut middle = 0;
        for (offset, _) in text[before..after].match_indices('\n') {
            rows += 1;
            if rows == LINES * 2 {
                self.starts.push(middle);
                rows = LINES;
            }
            if rows == LINES {
                middle = before + offset + 1;
            }
        }
        self.starts.extend(tail);
    }

    pub(super) fn layout(&mut self, ui: &Ui, job: LayoutJob) -> Arc<egui::Galley> {
        if job.text.len() <= 128 * 1024 || job.sections.len() != 1 {
            self.previous = None;
            self.starts.clear();
            return ui.fonts_mut(|fonts| fonts.layout_job(job));
        }
        self.update(&job.text);
        let job = Arc::new(job);
        let scale = ui.ctx().pixels_per_point();
        let mut parts = Vec::with_capacity(self.starts.len() + 1);
        ui.fonts_mut(|fonts| {
            let mut start = 0;
            // concat restores the one newline between consecutive parts. A finite row limit
            // also lets egui's font cache treat each block as a unit instead of splitting it again.
            for end in self.starts.iter().map(|next| next - 1).chain([job.text.len()]) {
                let mut part = LayoutJob::default();
                part.append(&job.text[start..end], 0., job.sections[0].format.clone());
                part.wrap.max_rows = 2 * LINES + 1;
                parts.push(fonts.layout_job(part));
                start = end + 1;
            }
        });
        if parts.iter().any(|part| part.elided) {
            *self = Self::default();
            return ui.fonts_mut(|fonts| fonts.layout_job((*job).clone()));
        }
        self.previous = Some(Arc::clone(&job));
        Arc::new(egui::Galley::concat(job, &parts, scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_documents_keep_cursors_and_all_characters_across_cached_boundaries() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.5);
        let mut blocks = Blocks::default();
        let mut text = "潮位\tx_y 🏁\n\n".repeat(9000);
        for edit in 0..6 {
            match edit {
                1 => text.insert_str(0, "insert\n"),
                2 => text.insert_str(blocks.starts[17], "替换🙂\n"),
                3 => text.replace_range(blocks.starts[1] - 1..blocks.starts[21], "joined "),
                4 => {
                    text.pop();
                    text.pop();
                }
                5 => text.push('\n'),
                _ => {}
            }
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut job = LayoutJob::default();
                    super::super::append(&mut job, &text, egui::Color32::BLACK, egui::Color32::TRANSPARENT);
                    let galley = blocks.layout(ui, job);
                    assert!(!galley.elided && blocks.starts.len() > 10);
                    assert_eq!(galley.text(), text);
                    let mut offset = 0;
                    let mut rebuilt = String::new();
                    for (index, row) in galley.rows.iter().enumerate() {
                        if index % 127 == 0 {
                            let loc = galley.pos_from_cursor(egui::text::CCursor::new(offset));
                            assert_eq!(galley.cursor_from_pos(loc.center().to_vec2()).index, offset);
                        }
                        rebuilt.extend(row.glyphs.iter().map(|g| g.chr));
                        if row.ends_with_newline {
                            rebuilt.push('\n');
                        }
                        offset += row.char_count_including_newline();
                    }
                    assert_eq!(rebuilt, text);
                    assert_eq!(offset, text.chars().count());
                });
            });
        }
    }
}
