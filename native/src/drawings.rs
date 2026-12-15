use crate::diagram::{Drawing, Engine};
use crate::kroki::Service;
use eframe::egui::{self, ColorImage, TextureHandle, Ui};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

type Rendered = Result<ColorImage, String>;

enum Frame {
    Pending,
    Failed(String),
    Ready { pixels: ColorImage, texture: TextureHandle },
}

pub struct Drawings {
    requests: Option<mpsc::SyncSender<Drawing>>,
    results: mpsc::Receiver<(Drawing, Rendered)>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    cache: HashMap<Drawing, Frame>,
    expanded: Option<Drawing>,
    zoom: f32,
    pub note: String,
}

impl Drawings {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Drawing>(8);
        let (send, results) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let ctx = ctx.clone();
        let worker = std::thread::spawn(move || {
            let mut server = None;
            loop {
                let drawing = match rx.recv_timeout(Duration::from_secs(120)) {
                    Ok(d) if !cancel.load(Ordering::Acquire) => d,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        server = None;
                        continue;
                    }
                    _ => break,
                };
                let result = (|| {
                    crate::kroki::validate(&drawing)?;
                    if server.is_none() {
                        server = Some(Service::launch(&crate::resources().join("kroki"))?);
                    }
                    server.as_mut().unwrap().render(&drawing)
                })();
                if result.is_err() {
                    server = None;
                }
                if send.send((drawing, result)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            requests: Some(tx),
            results,
            stop,
            worker: Some(worker),
            cache: HashMap::new(),
            expanded: None,
            zoom: 1.,
            note: String::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.expanded = None;
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((drawing, pixels)) = self.results.try_recv() {
            if let Some(entry) = self.cache.get_mut(&drawing) {
                *entry = match pixels {
                    Ok(pixels) => Frame::Ready {
                        texture: ctx.load_texture("kroki", pixels.clone(), Default::default()),
                        pixels,
                    },
                    Err(message) => Frame::Failed(message),
                };
            }
        }
    }

    pub fn ready(&self, d: &Drawing) -> bool {
        matches!(self.cache.get(d), Some(Frame::Ready { .. }))
    }

    pub fn request(&mut self, d: &Drawing) {
        // Avoid loading an entire long conversation worth of images into GPU memory.
        if self.cache.len() >= 8 {
            self.cache.clear();
        }
        let state = match self.requests.as_ref().unwrap().try_send(d.clone()) {
            Ok(()) => Frame::Pending,
            Err(_) => Frame::Failed("渲染队列已满，请稍后重试".into()),
        };
        self.cache.insert(d.clone(), state);
    }

    pub fn inline(&mut self, ui: &mut Ui, d: &Drawing, max_height: f32) {
        egui::Frame::new()
            .inner_margin(12)
            .corner_radius(10)
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.strong(d.engine.label());
                    ui.weak("· 本地渲染");
                    if ui.small_button("复制源码").clicked() {
                        ui.ctx().copy_text(d.source.clone());
                        self.note = "已复制源码".into();
                    }
                    if self.ready(d) && ui.small_button("放大查看").clicked() {
                        self.expand(d);
                    }
                    self.actions(ui, d);
                });
                if !self.cache.contains_key(d) && self.cache.len() < 8 {
                    self.request(d);
                }
                match self.cache.get(d) {
                    Some(Frame::Pending) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("正在绘制…");
                        });
                    }
                    Some(Frame::Ready { texture, .. }) => {
                        let size = texture.size_vec2();
                        let scale = (ui.available_width() / size.x).min(max_height / size.y).min(1.0);
                        let image = egui::Image::new((texture.id(), size * scale)).sense(egui::Sense::click());
                        if ui
                            .vertical_centered(|ui| ui.add(image).on_hover_text("缩放和导出"))
                            .inner
                            .clicked()
                        {
                            self.expand(d);
                        }
                    }
                    other => {
                        if let Some(Frame::Failed(reason)) = other {
                            ui.colored_label(ui.visuals().warn_fg_color, reason);
                        }
                        if ui.button("重新绘制").clicked() {
                            self.request(d);
                        }
                    }
                }
                ui.collapsing("图表源码", |ui| {
                    ui.monospace(&d.source);
                });
            });
    }

    fn actions(&mut self, ui: &mut Ui, d: &Drawing) {
        if let Some(Frame::Ready { pixels, .. }) = self.cache.get(d) {
            if ui.small_button("复制图片").clicked() {
                ui.ctx().copy_image(pixels.clone());
                self.note = "已复制图片".into();
            }
            if ui.small_button("导出 PNG").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .set_file_name("NOIC.png")
                    .save_file()
            {
                self.note = match save_png(pixels, &path) {
                    Ok(()) => "已保存图片".into(),
                    Err(e) => e.to_string(),
                };
            }
        }
    }

    fn expand(&mut self, d: &Drawing) {
        self.expanded = Some(d.clone());
        self.zoom = 1.;
    }

    pub fn zoom_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.expanded.clone() else { return };
        let mut open = true;
        egui::Window::new("查看图表")
            .open(&mut open)
            .default_size(ctx.content_rect().size() * 0.78)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("缩小").clicked() {
                        self.zoom = (self.zoom / 1.25).max(0.1);
                    }
                    ui.label(format!("{:.0}%", self.zoom * 100.));
                    if ui.button("放大").clicked() {
                        self.zoom = (self.zoom * 1.25).min(6.);
                    }
                    if ui.button("原始大小").clicked() {
                        self.zoom = 1.;
                    }
                    self.actions(ui, &d);
                });
                if let Some(Frame::Ready { texture, .. }) = self.cache.get(&d) {
                    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                        ui.image((texture.id(), texture.size_vec2() * self.zoom));
                    });
                }
            });
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.expanded = None;
        }
    }
}

impl Drop for Drawings {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn save_png(pixels: &ColorImage, path: &std::path::Path) -> image::ImageResult<()> {
    let rgba: Vec<u8> = pixels.pixels.iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    image::save_buffer_with_format(
        path,
        &rgba,
        pixels.size[0] as u32,
        pixels.size[1] as u32,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
}

pub const SAMPLES: &[(&str, Engine, &str)] = &[
    (
        "调用时序",
        Engine::PlantUml,
        concat!(
            "@startuml\nhide footbox\n用户 -> NOIC : 提出绘图需求\nNOIC -> Kroki : 图表源码\n",
            "Kroki --> NOIC : 渲染结果\nNOIC --> 用户 : 展示图表\n@enduml"
        ),
    ),
    (
        "系统架构",
        Engine::D2,
        "direction: right\n客户端 -> 会话服务\n客户端 -> Kroki: 本地绘图\nKroki -> PlantUML\nKroki -> D2",
    ),
    (
        "业务流程",
        Engine::PlantUml,
        "@startuml\n|发起人|\nstart\n:提交;\n|审核人|\n:审核;\nstop\n@enduml",
    ),
    (
        "状态流转",
        Engine::PlantUml,
        "@startuml\n[*] --> 就绪\n就绪 --> 渲染中\n渲染中 --> 完成\n渲染中 --> 失败\n@enduml",
    ),
    (
        "数据关系",
        Engine::PlantUml,
        "@startuml\nentity Project {\n * id : int\n}\nProject ||--o{ Session\n@enduml",
    ),
    ("依赖关系", Engine::D2, "UI -> API\nUI -> Storage\nAPI -> Storage"),
    (
        "思维导图",
        Engine::PlantUml,
        "@startmindmap\n* NOIC\n** 原生桌面\n** 终端\n** 网页\n@endmindmap",
    ),
    (
        "项目计划",
        Engine::PlantUml,
        "@startgantt\n[开发] lasts 4 days\nthen [验收] lasts 2 days\n@endgantt",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_is_a_real_png() {
        let image = ColorImage::filled([8, 4], egui::Color32::from_rgb(0, 143, 140));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("图.png");
        save_png(&image, &file).unwrap();
        assert_eq!(
            crate::kroki::decode_png(&std::fs::read(file).unwrap()).unwrap().pixels,
            image.pixels
        );
    }
}
