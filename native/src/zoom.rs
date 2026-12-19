//! Window scale belongs to the native client and should work even with the local service offline.
use super::*;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

const MIN: i32 = 80;
const MAX: i32 = 150;

pub(super) struct Zoom {
    path: PathBuf,
    percent: i32,
    failed: bool,
}

fn read(path: &Path) -> Option<i32> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 8 {
        return None;
    }
    let n = fs::read_to_string(path).ok()?.trim().parse().ok()?;
    ((MIN..=MAX).contains(&n) && n % 10 == 0).then_some(n)
}

impl Zoom {
    pub(super) fn load(ctx: &Context, home: &Path) -> Self {
        let path = home.join("native-zoom");
        let percent = if home.is_absolute() { read(&path) } else { None }.unwrap_or(100);
        // Bound the standard egui shortcuts as well as the buttons so reset stays within reach.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        ctx.set_zoom_factor(percent as f32 / 100.);
        Self {
            path,
            percent,
            failed: false,
        }
    }

    fn save(&self) -> io::Result<()> {
        let folder = self
            .path
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or(io::ErrorKind::InvalidInput)?;
        if self.path.symlink_metadata().is_ok_and(|meta| !meta.is_file()) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        writeln!(file, "{}", self.percent)?;
        file.persist(&self.path)?;
        Ok(())
    }

    fn change(&mut self, ctx: &Context, next: i32) {
        let next = next.clamp(MIN, MAX);
        if next != self.percent || self.failed {
            self.percent = next;
            ctx.set_zoom_factor(next as f32 / 100.);
            self.failed = self.save().is_err();
        }
    }

    pub(super) fn keys(&mut self, ctx: &Context) {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key));
        if pressed(Key::Num0) {
            self.change(ctx, 100);
        } else if pressed(Key::Plus) || pressed(Key::Equals) {
            self.change(ctx, self.percent + 10);
        } else if pressed(Key::Minus) {
            self.change(ctx, self.percent - 10);
        }
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        let tint = ripple::palette(ui).soft;
        ui.horizontal(|ui| {
            ui.label("界面缩放");
            ui.add_space(8.);
            let button = |ui: &mut Ui, icon, name, on| {
                let image = ripple::icon(ui, icon, tint, 14.);
                ui.add_enabled(on, Button::image(image.alt_text(name)))
                    .on_hover_text(name)
                    .clicked()
            };
            if button(ui, "minus", "缩小", self.percent > MIN) {
                self.change(ui.ctx(), self.percent - 10);
            }
            if ui
                .add_sized([66., 28.], Button::new(format!("{}%", self.percent)))
                .on_hover_text("还原至 100%")
                .clicked()
            {
                self.change(ui.ctx(), 100);
            }
            if button(ui, "plus", "放大", self.percent < MAX) {
                self.change(ui.ctx(), self.percent + 10);
            }
        });
        if self.failed {
            ui.colored_label(ui.visuals().warn_fg_color, "未能保存缩放偏好，仅在此窗口生效。");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_survives_relaunch_is_bounded_and_recovers_from_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let load = || Zoom::load(&ctx, dir.path());
        let mut zoom = load();
        assert_eq!(zoom.percent, 100);
        zoom.change(&ctx, 1000);
        assert_eq!(load().percent, MAX);
        zoom.change(&ctx, -30);
        assert_eq!(load().percent, MIN);
        for bad in ["0", "NaN", "999", "128", "90.0", "10000000000"] {
            fs::write(&zoom.path, bad).unwrap();
            assert_eq!(load().percent, 100);
        }
        zoom.change(&ctx, 110);
        assert_eq!(load().percent, 110);
    }

    #[cfg(unix)]
    #[test]
    fn zoom_does_not_follow_or_replace_a_redirected_preference() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let target = dir.path().join("other");
        fs::write(&target, "90").unwrap();
        let link = dir.path().join("native-zoom");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let mut zoom = Zoom::load(&ctx, dir.path());
        assert_eq!(zoom.percent, 100);
        zoom.change(&ctx, 120);
        assert!(zoom.failed && link.is_symlink());
        assert_eq!(fs::read_to_string(&target).unwrap(), "90");
    }
}
