use crate::diagram::{Drawing, Engine};
use crate::kroki::Image;
use eframe::egui::{self, ColorImage, TextureHandle};
use std::collections::HashMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

type Job = (u64, Drawing);
type Reply = (Job, Result<Image, String>);

const MAX_CACHED: usize = 12;
// The texture also lives in the GPU. Keep the visible diagrams even if together they exceed the warm cache.
const CACHE_BYTES: usize = 64 * 1024 * 1024;

enum Frame {
    Pending,
    Failed(String),
    Ready { image: Image, texture: TextureHandle },
}

struct Entry {
    frame: Frame,
    last_used: u64,
}

impl Entry {
    fn bytes(&self) -> usize {
        match &self.frame {
            Frame::Ready { image, .. } => {
                image.pixels.pixels.len() * 4 + image.vector.as_ref().map_or(0, String::len)
            }
            _ => 0,
        }
    }
}

pub struct Drawings {
    requests: Option<mpsc::SyncSender<Job>>,
    results: Option<mpsc::Receiver<Reply>>,
    generation: Arc<AtomicU64>,
    tick: u64,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
    cache: HashMap<Drawing, Entry>,
    pub note: String,
}

impl Drawings {
    pub fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(8);
        let (send, results) = mpsc::sync_channel(2);
        let generation = Arc::new(AtomicU64::new(0));
        let active = generation.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let ctx = ctx.clone();
        let worker = std::thread::spawn(move || {
            let mut server = None;
            loop {
                let (epoch, drawing) = match rx.recv_timeout(Duration::from_secs(120)) {
                    Ok(d) if !cancel.load(Ordering::Acquire) => d,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        server = None;
                        continue;
                    }
                    _ => break,
                };
                if epoch != active.load(Ordering::Acquire) {
                    ctx.request_repaint();
                    continue;
                }
                let result = crate::kroki::render(&mut server, &drawing);
                if epoch == active.load(Ordering::Acquire) && send.send(((epoch, drawing), result)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            requests: Some(tx),
            results: Some(results),
            generation,
            tick: 0,
            stop,
            worker: Some(worker),
            cache: HashMap::new(),
            note: String::new(),
        }
    }

    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cache.clear();
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(((epoch, drawing), pixels)) = self.results.as_ref().unwrap().try_recv() {
            if epoch == self.generation.load(Ordering::Acquire)
                && let Some(entry) = self.cache.get_mut(&drawing)
            {
                entry.frame = match pixels {
                    Ok(image) => Frame::Ready {
                        texture: ctx.load_texture("kroki", image.pixels.clone(), Default::default()),
                        image,
                    },
                    Err(message) => Frame::Failed(message),
                };
            }
        }
        self.trim(CACHE_BYTES);
        self.tick = self.tick.saturating_add(1);
    }

    fn trim(&mut self, budget: usize) {
        while self.cache.values().map(Entry::bytes).sum::<usize>() > budget && self.evict() {}
    }

    fn evict(&mut self) -> bool {
        let Some(key) = self
            .cache
            .iter()
            .filter(|(_, entry)| entry.last_used < self.tick && !matches!(entry.frame, Frame::Pending))
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())
        else {
            return false;
        };
        self.cache.remove(&key);
        true
    }

    pub fn ready(&self, d: &Drawing) -> bool {
        self.image(d).is_some()
    }

    pub fn request(&mut self, d: &Drawing) {
        if self.cache.len() >= MAX_CACHED && !self.cache.contains_key(d) && !self.evict() {
            return;
        }
        let job = (self.generation.load(Ordering::Acquire), d.clone());
        let frame = match self.requests.as_ref().unwrap().try_send(job) {
            Ok(()) => Frame::Pending,
            // Every dequeue leads to a repaint. Only a diagram still on screen should retry.
            Err(mpsc::TrySendError::Full(_)) => {
                self.cache.remove(d);
                return;
            }
            Err(mpsc::TrySendError::Disconnected(_)) => Frame::Failed("绘图服务已退出，请重启 NOIC".into()),
        };
        self.cache.insert(
            d.clone(),
            Entry {
                frame,
                last_used: self.tick,
            },
        );
    }

    pub fn image(&self, d: &Drawing) -> Option<&Image> {
        match &self.cache.get(d)?.frame {
            Frame::Ready { image, .. } => Some(image),
            _ => None,
        }
    }

    pub fn texture(&mut self, d: &Drawing) -> Result<Option<&TextureHandle>, String> {
        if !self.cache.contains_key(d) {
            self.request(d);
        }
        let Some(entry) = self.cache.get_mut(d) else {
            return Ok(None);
        };
        entry.last_used = self.tick;
        match &entry.frame {
            Frame::Ready { texture, .. } => Ok(Some(texture)),
            Frame::Failed(message) => Err(message.clone()),
            Frame::Pending => Ok(None),
        }
    }
}

impl Drop for Drawings {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.requests.take();
        self.results.take();
        if let Some(worker) = self.worker.take() {
            // Give an idle renderer time to clean up. An in-flight conversion can take 25 s, and its
            // supervisor also stops the runtime on pipe EOF if the process exits while finishing it.
            let deadline = Instant::now() + Duration::from_millis(500);
            while !worker.is_finished() {
                if Instant::now() >= deadline {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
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
    fn diagram(i: usize) -> Drawing {
        Drawing {
            engine: crate::diagram::Engine::Mermaid,
            source: format!("flowchart LR\nA --> B{i}"),
        }
    }

    #[test]
    fn a_full_queue_retries_a_visible_diagram_without_a_manual_click() {
        let mut drawings = Drawings::new(&egui::Context::default());
        let (tx, rx) = mpsc::sync_channel(1);
        drawings.requests = Some(tx);
        assert!(matches!(drawings.texture(&diagram(1)), Ok(None)));
        assert!(matches!(drawings.texture(&diagram(2)), Ok(None)));
        rx.try_recv().unwrap();
        assert!(matches!(drawings.texture(&diagram(2)), Ok(None)));
        rx.try_recv().expect("the next frame should queue the second drawing");
        assert!(matches!(drawings.texture(&diagram(2)), Ok(None)));
        assert!(rx.try_recv().is_err(), "already pending");
    }

    fn image() -> Image {
        Image {
            pixels: ColorImage::filled([16, 16], egui::Color32::WHITE),
            vector: None,
        }
    }

    #[test]
    fn a_late_frame_for_the_same_diagram_cannot_complete_a_new_session_request() {
        let ctx = egui::Context::default();
        let mut drawings = Drawings::new(&ctx);
        let (tx, rx) = mpsc::sync_channel(2);
        let (send, results) = mpsc::sync_channel(2);
        drawings.requests = Some(tx);
        drawings.results = Some(results);
        let d = diagram(1);
        drawings.request(&d);
        drawings.clear();
        drawings.request(&d);
        send.send((rx.try_recv().unwrap(), Err("previous session".into())))
            .unwrap();
        drawings.poll(&ctx);
        assert!(matches!(drawings.texture(&d), Ok(None)));
        send.send((rx.try_recv().unwrap(), Ok(image()))).unwrap();
        drawings.poll(&ctx);
        assert!(drawings.ready(&d));
    }

    #[test]
    fn evict_the_least_recently_displayed_pixels_and_never_drop_visible_or_pending_work() {
        let ctx = egui::Context::default();
        let mut drawings = Drawings::new(&ctx);
        let (tx, rx) = mpsc::sync_channel(4);
        let (send, results) = mpsc::sync_channel(4);
        drawings.requests = Some(tx);
        drawings.results = Some(results);
        for i in 1..=3 {
            drawings.request(&diagram(i));
            send.send((rx.try_recv().unwrap(), Ok(image()))).unwrap();
            drawings.poll(&ctx);
        }
        drawings.request(&diagram(4));
        drawings.poll(&ctx);
        drawings.texture(&diagram(1)).unwrap();
        drawings.trim(2048);
        assert!(!drawings.ready(&diagram(2)));
        assert!(drawings.ready(&diagram(3)));
        drawings.trim(0);
        assert!(drawings.ready(&diagram(1)));
        assert!(!drawings.ready(&diagram(3)));
        assert!(drawings.cache.contains_key(&diagram(4)));
        assert_eq!(drawings.cache.len(), 2);
    }

    #[test]
    fn a_stalled_renderer_does_not_hold_the_window_open_until_its_network_timeout() {
        let mut drawings = Drawings::new(&egui::Context::default());
        drawings.requests.take();
        drawings.worker.take().unwrap().join().unwrap();
        let (finish, work) = mpsc::channel::<()>();
        let (completed, ready) = mpsc::channel();
        drawings.worker = Some(std::thread::spawn(move || {
            if work.recv_timeout(Duration::from_secs(3)).is_ok() {
                let _ = completed.send(());
            }
        }));
        drop(drawings);
        finish
            .send(())
            .expect("closing the window waited for the stalled renderer");
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
    }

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
