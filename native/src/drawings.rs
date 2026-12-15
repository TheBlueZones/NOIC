use crate::diagram::{Drawing, Engine};
use crate::kroki::Image;
use eframe::egui::{self, ColorImage, TextureHandle};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

type Rendered = Result<Image, String>;

enum Frame {
    Pending,
    Failed(String),
    Ready { image: Image, texture: TextureHandle },
}

pub struct Drawings {
    requests: Option<mpsc::SyncSender<Drawing>>,
    results: mpsc::Receiver<(Drawing, Rendered)>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    cache: HashMap<Drawing, Frame>,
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
                let result = crate::kroki::render(&mut server, &drawing);
                if result.is_err() && drawing.engine.kroki_path().is_some() {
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
            note: String::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((drawing, pixels)) = self.results.try_recv() {
            if let Some(entry) = self.cache.get_mut(&drawing) {
                *entry = match pixels {
                    Ok(image) => Frame::Ready {
                        texture: ctx.load_texture("kroki", image.pixels.clone(), Default::default()),
                        image,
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
        if self.cache.len() >= 12 && !self.cache.contains_key(d) {
            if let Some(key) = self
                .cache
                .iter()
                .find(|(_, v)| !matches!(v, Frame::Pending))
                .map(|(k, _)| k.clone())
            {
                self.cache.remove(&key);
            } else {
                return;
            }
        }
        let state = match self.requests.as_ref().unwrap().try_send(d.clone()) {
            Ok(()) => Frame::Pending,
            Err(_) => Frame::Failed("渲染队列已满，请稍后重试".into()),
        };
        self.cache.insert(d.clone(), state);
    }

    pub fn image(&self, d: &Drawing) -> Option<&Image> {
        match self.cache.get(d) {
            Some(Frame::Ready { image, .. }) => Some(image),
            _ => None,
        }
    }

    pub fn texture(&mut self, d: &Drawing) -> Result<Option<&TextureHandle>, String> {
        if !self.cache.contains_key(d) {
            self.request(d);
        }
        match self.cache.get(d) {
            Some(Frame::Ready { texture, .. }) => Ok(Some(texture)),
            Some(Frame::Failed(message)) => Err(message.clone()),
            _ => Ok(None),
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
        "退款流程",
        Engine::Mermaid,
        concat!(
            "flowchart LR\n  A[申请退款] --> B{审核通过?}\n  B -->|是| C[原路退款]\n",
            "  C --> D[退款完成]\n  B -->|否| E[记录原因]\n  E --> F[通知用户]\n",
        ),
    ),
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
    (
        "系统上下文",
        Engine::Kroki("c4plantuml"),
        concat!(
            "@startuml\n!include <C4/C4_Context>\nPerson(user, \"用户\")\n",
            "System(app, \"NOIC\")\nRel(user, app, \"绘图\")\n@enduml",
        ),
    ),
    (
        "架构视图",
        Engine::Kroki("structurizr"),
        concat!(
            "workspace {\n model {\n user = person \"用户\"\n app = softwareSystem \"NOIC\"\n",
            " user -> app \"绘图\"\n }\n views {\n systemContext app {\n include *\n autoLayout\n }\n }\n}",
        ),
    ),
    (
        "文本框图",
        Engine::Kroki("ditaa"),
        "+------+      +------+\n| NOIC |----->| PNG  |\n+------+      +------+",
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
