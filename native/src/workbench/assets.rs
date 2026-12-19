//! Only the local service resolves project paths. The native client receives bounded bytes
//! for an explicit preview and never interprets markup as a program.
use super::{ActionUi, Api, Page, Reply, Write, ripple};
use crate::{attachments, documents};
use eframe::egui::{self, ColorImage, Context, ScrollArea, TextureHandle, Ui};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

pub type LoadedImage = Result<Picture, String>;

pub struct Picture {
    pixels: Arc<ColorImage>,
    texture: TextureHandle,
    dimensions: [u32; 2],
    gif: bool,
    zoom: Option<f32>,
}

impl Picture {
    pub fn load(ctx: &Context, api: &Api, id: &str, path: &str) -> LoadedImage {
        let bytes = api.project_asset(id, path, attachments::MAX_INPUT)?;
        Self::decode(ctx, &bytes)
    }

    fn decode(ctx: &Context, bytes: &[u8]) -> LoadedImage {
        let format = image::guess_format(bytes).map_err(|_| "文件不是可识别的图片")?;
        let picture = attachments::decode(bytes, format)?;
        let dimensions = [picture.width(), picture.height()];
        let side = ctx.input(|i| i.max_texture_side.min(4096)) as u32;
        let rgba = if picture.width() > side || picture.height() > side {
            picture.thumbnail(side, side).into_rgba8()
        } else {
            picture.into_rgba8()
        };
        let size = [rgba.width() as usize, rgba.height() as usize];
        let pixels = Arc::new(ColorImage::from_rgba_unmultiplied(size, &rgba));
        let texture = ctx.load_texture(
            "project-image",
            egui::ImageData::Color(Arc::clone(&pixels)),
            egui::TextureOptions::LINEAR,
        );
        Ok(Self {
            pixels,
            texture,
            dimensions,
            gif: format == image::ImageFormat::Gif,
            zoom: None,
        })
    }

    fn show(&mut self, ui: &mut Ui) {
        let [w, h] = self.dimensions;
        let original = egui::vec2(w as f32, h as f32) / ui.ctx().pixels_per_point();
        let ratio = (ui.available_size() - egui::vec2(22., 55.)) / original;
        let fit = ratio.x.min(ratio.y).clamp(0.00001, 1.);
        let zoom = self.zoom.unwrap_or(fit);
        ui.horizontal_wrapped(|ui| {
            if ui.button("适应窗口").clicked() {
                self.zoom = None;
            }
            if ui.button("原始大小").clicked() {
                self.zoom = Some(1.);
            }
            let control = |ui: &mut Ui, symbol: &str, name: &str| {
                let response = ui.button(symbol);
                ripple::name_control(&response, name);
                response.on_hover_text(name).clicked()
            };
            if control(ui, "−", "缩小") {
                self.zoom = Some((zoom / 1.25).max(fit.min(0.1)));
            }
            ui.monospace(format!("{:.0}%", zoom * 100.));
            if control(ui, "＋", "放大") {
                self.zoom = Some((zoom * 1.25).min(16.));
            }
            if ripple::tool(ui, "copy", "复制预览图") {
                ui.ctx().copy_image((*self.pixels).clone());
            }
            let kind = if self.gif { " · GIF 首帧" } else { "" };
            ui.weak(format!("{w} × {h}{kind}"));
        });
        let size = original * self.zoom.unwrap_or(fit);
        let available = ui.available_size();
        egui::Frame::new()
            .fill(ripple::palette(ui).code)
            .corner_radius(9)
            .show(ui, |ui| {
                ScrollArea::both()
                    .id_salt(("image", self.texture.id()))
                    .auto_shrink([false, false])
                    .min_scrolled_height(34.)
                    .show(ui, |ui| {
                        let bounds = ui.allocate_space(size.max(available - egui::vec2(10., 10.))).1;
                        let rect = egui::Rect::from_center_size(bounds.center(), size);
                        egui::Image::from_texture((self.texture.id(), size)).paint_at(ui, rect);
                    });
            });
    }
}

fn office_text(path: &str) -> Option<String> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    let supported = matches!(ext.as_str(), "docx" | "xlsx" | "pptx") || (cfg!(target_os = "macos") && ext == "pdf");
    supported.then_some(ext)
}

pub(super) fn extract(api: &Api, id: &str, path: &str) -> Reply {
    let ext = office_text(path).ok_or("此文件不支持文字预览")?;
    let bytes = api.project_asset(id, path, attachments::MAX_INPUT)?;
    let text = documents::extract(&ext, &bytes)?;
    Ok(json!({"kind":"extracted","path":path,"text":text}))
}

pub(super) fn lookup(api: &Api, id: &str, path: &str) -> Reply {
    let query = [("path", path)];
    api.query(&format!("sessions/{id}/file-preview"), &query)
        .or_else(|message| {
            // A document may still have a system viewer or local text extractor. File-info applies
            // the same session boundaries, including after a symlink or permission change.
            let mut data = api
                .query(&format!("sessions/{id}/file-info"), &query)
                .map_err(|_| message.clone())?;
            data["unavailable"] = json!(message);
            Ok(data)
        })
}

fn operation(path: &str, action: &str, label: &'static str) -> ActionUi {
    ActionUi::Write(Write {
        route: "file-action",
        label,
        body: json!({"action": action, "path":path.replace('%', "%25")}),
        detail: String::new(),
    })
}

pub(super) fn tools(ui: &mut Ui, path: &str, data: &Value) -> Option<ActionUi> {
    let mut next = None;
    let reveal = if cfg!(target_os = "macos") {
        "在访达中显示"
    } else {
        "打开所在目录"
    };
    ui.menu_button("文件操作", |ui| {
        if ui.button("复制路径").clicked() {
            ui.ctx().copy_text(data["path"].as_str().unwrap_or(path).into());
            ui.close();
        }
        for (visible, label, action) in [
            (true, reveal, "reveal"),
            (data["can_preview"] == true, "使用「预览」打开", "preview"),
            (
                data["can_open"] == true && data["can_preview"] != true,
                "用系统应用打开",
                "open",
            ),
            (data["can_browse"] == true, "在浏览器预览", "browser"),
        ] {
            if visible && ui.button(label).clicked() {
                next = Some(operation(path, action, label));
                ui.close();
            }
        }
    });
    next
}

pub(super) fn show(ui: &mut Ui, path: &str, data: &Value, picture: Option<&mut LoadedImage>) -> Option<ActionUi> {
    if data["kind"] == "image" {
        match picture {
            Some(Ok(img)) => img.show(ui),
            Some(Err(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message.as_str());
            }
            None => {
                ui.spinner();
            }
        }
        return None;
    }
    let mut next = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.23).min(90.));
        let ext = Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or("");
        ui.heading(ext.to_uppercase());
        let extract = office_text(path).is_some();
        let system = data["can_open"] == true;
        let hint = if extract {
            "只在本机提取文字。查看文档排版请使用系统应用。"
        } else if system {
            "可用系统应用查看原文件。"
        } else {
            "无法直接预览，仍可从「文件操作」定位原文件。"
        };
        ui.weak(hint);
        if extract && ui.button("预览文字").clicked() {
            next = Some(ActionUi::Visit(Page::Extracted(path.into())));
        }
        if data["can_preview"] == true {
            if ui.button("使用「预览」打开").clicked() {
                next = Some(operation(path, "preview", "使用预览打开"));
            }
        } else if system && ui.button("用系统应用打开").clicked() {
            next = Some(operation(path, "open", "打开原文件"));
        }
        if let Some(reason) = data["unavailable"].as_str() {
            ui.small("预览受限").on_hover_text(reason);
        }
    });
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::Bridge;
    use crate::workbench::Workbench;

    #[test]
    fn file_actions_keep_literal_percent_sequences_and_do_not_use_a_generic_open_request() {
        let ActionUi::Write(action) = operation("a%20b.pdf", "preview", "预览") else {
            panic!()
        };
        assert_eq!(action.route, "file-action");
        assert_eq!(action.body, json!({"path":"a%2520b.pdf","action":"preview"}));
        assert!(office_text("A.DOCX").is_some());
        assert!(office_text("A.pdf").is_some() == cfg!(target_os = "macos"));
        assert!(office_text("app.html").is_none());
        assert!(office_text("data.zip").is_none());
    }

    #[test]
    fn stale_pictures_cannot_replace_the_selected_file_and_file_actions_do_not_cancel_decoding() {
        let mut panel = Workbench::default();
        let (mut bridge, _rx, _) = Bridge::fake();
        panel.open = true;
        panel.visit(Page::Preview("a.png".into()), &mut bridge);
        let old = panel.generation;
        panel.visit(Page::Preview("b.png".into()), &mut bridge);
        let current = panel.generation;
        panel.receive(current, Ok(json!({"kind":"image"})));
        panel.picture(old, Err("wrong image".into()));
        assert!(panel.picture.is_none());
        panel.act(operation("b.png", "reveal", "定位"), &mut bridge, false);
        panel.picture(current, Err("current".into()));
        assert!(matches!(&panel.picture, Some(Err(msg)) if msg == "current"));
        panel.abort_requests("offline");
        panel.visit(Page::Document("a.txt".into()), &mut bridge);
        panel.picture(current, Err("late".into()));
        assert!(panel.picture.is_none());
    }

    #[test]
    fn preview_checks_content_and_fits_texture_limits_before_uploading() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        assert!(Picture::decode(&ctx, b"<html>").is_err());
        assert!(Picture::decode(&ctx, b"\x89PNG\r\n\x1a\n").is_err());
        let img = image::RgbaImage::from_pixel(5000, 28, image::Rgba([245, 72, 0, 192]));
        let mut file = std::io::Cursor::new(Vec::new());
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let mut picture = Picture::decode(&ctx, &file.into_inner()).unwrap();
        assert_eq!(picture.dimensions, [5000, 28]);
        assert!(picture.pixels.size[0] <= 4096);
        for zoom in [None, Some(1.), Some(8.)] {
            picture.zoom = zoom;
            let frame = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| picture.show(ui));
            });
            let tree = frame.platform_output.accesskit_update.unwrap();
            for name in ["缩小", "放大", "复制预览图"] {
                assert!(
                    tree.nodes
                        .iter()
                        .any(|(_, n)| n.label() == Some(name) && n.supports_action(egui::accesskit::Action::Click)),
                    "missing {name}"
                );
            }
            assert!(
                frame
                    .shapes
                    .iter()
                    .any(|s| s.shape.texture_id() == picture.texture.id())
            );
        }
    }
}
