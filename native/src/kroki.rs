use crate::diagram::{Drawing, Engine};
use eframe::egui::ColorImage;
use reqwest::blocking::Client;
use resvg::{tiny_skia, usvg};
use std::io::Read;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

const MAX_PIXELS: u64 = 8_000_000;
const MAX_RESPONSE: u64 = 12 * 1024 * 1024;

pub fn validate(drawing: &Drawing) -> Result<(), String> {
    if drawing.source.trim().is_empty() || drawing.source.len() > 65536 {
        return Err("图表源码须为 1 至 65,536 字节".into());
    }
    for line in drawing.source.lines() {
        // These are exact names of built-in PlantUML standard-library entries, not file paths.
        if drawing.engine == Engine::Kroki("c4plantuml")
            && matches!(
                line.trim(),
                "!include <C4/C4_Context>"
                    | "!include <C4/C4_Container>"
                    | "!include <C4/C4_Component>"
                    | "!include <C4/C4_Deployment>"
                    | "!include <C4/C4_Dynamic>"
            )
        {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("!include")
            || lower.contains("!import")
            || lower.contains("://")
            || lower.contains("%load_")
            || (drawing.engine == Engine::Kroki("structurizr")
                && (lower.contains('!') || lower.split_whitespace().any(|x| x == "extends")))
            || (drawing.engine == Engine::Kroki("ditaa") && (lower.contains("@start") || lower.contains("@end")))
        {
            return Err("离线绘图不支持文件引用、网络地址或外部导入".into());
        }
    }
    Ok(())
}

pub fn decode_png(bytes: &[u8]) -> Result<ColorImage, String> {
    let header = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let (w, h) = header.into_dimensions().map_err(|_| "无效的 PNG 图像")?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w > 8192 || h > 8192 {
        return Err("图表尺寸过大，请拆分图表".into());
    }
    let raw = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|_| "PNG 读取失败")?
        .into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &raw))
}

pub fn svg(bytes: &[u8], scale: f32, fonts: Option<Arc<usvg::fontdb::Database>>) -> Result<ColorImage, String> {
    let mut options = usvg::Options::default();
    // No URLs, file references, scripts, nested SVGs or other embedded assets from model output.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    if let Some(db) = fonts {
        options.fontdb = db;
        options.font_family = "Arial".into();
    }
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|_| "矢量图解析失败")?;
    let size = tree.size();
    let w = (size.width() * scale).ceil() as u32;
    let h = (size.height() * scale).ceil() as u32;
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w > 8192 || h > 8192 {
        return Err("图表尺寸过大，请拆分图表".into());
    }
    let mut pixels = tiny_skia::Pixmap::new(w, h).ok_or("无效的矢量图尺寸")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    Ok(
        ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixels.data())
            .with_source_size(eframe::egui::vec2(size.width(), size.height())),
    )
}

pub struct Image {
    pub pixels: ColorImage,
    pub vector: Option<String>,
}

fn vector_image(xml: String) -> Result<Image, String> {
    if xml.len() > MAX_RESPONSE as usize {
        return Err("矢量图过大".into());
    }
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        db.set_sans_serif_family(if cfg!(target_os = "macos") {
            "Arial"
        } else {
            "DejaVu Sans"
        });
        Arc::new(db)
    });
    let pixels = svg(xml.as_bytes(), 1.5, Some(Arc::clone(&FONTS)))?;
    Ok(Image {
        pixels,
        vector: Some(xml),
    })
}

pub fn render(server: &mut Option<Service>, drawing: &Drawing) -> Result<Image, String> {
    if drawing.engine == Engine::Canvas {
        return vector_image(drawing.source.clone());
    }
    validate(drawing)?;
    match drawing.engine {
        Engine::Mermaid => {
            // Restrict layout work, not just the final bitmap, for model-produced graphs.
            let src = &drawing.source;
            if src.lines().count() > 512 || src.matches("--").count() > 512 {
                return Err("图表过大，请拆分后预览".into());
            }
            let xml = std::panic::catch_unwind(|| mermaid_rs_renderer::render(src))
                .ok()
                .and_then(Result::ok)
                .ok_or("无法解析 Mermaid，请检查语法或切换源码")?;
            // Never export external links from renderer-generated markup as active content.
            let mut image = vector_image(xml)?;
            image.vector = None;
            Ok(image)
        }
        engine if engine.kroki_path().is_some() => {
            if server.as_mut().is_some_and(|s| !matches!(s.child.try_wait(), Ok(None))) {
                *server = None;
            }
            if server.is_none() {
                *server = Some(Service::launch(&crate::resources().join("kroki"))?);
            }
            let renderer = server.as_mut().unwrap();
            let result = renderer.render(drawing);
            // Keep a healthy renderer warm through partial or invalid source edits.
            if result.is_err() && !renderer.healthy() {
                *server = None;
            }
            result
        }
        _ => Err(format!("尚未内置 {} 引擎，可编辑或复制源码。", drawing.engine.label())),
    }
}

fn render_error(engine: Engine, status: reqwest::StatusCode) -> String {
    let detail = match status.as_u16() {
        408 | 504 => "绘制超时，请稍后重试",
        413 => "图表过大，请拆分后预览",
        400 | 422 => "无法绘制，请检查源码和语法",
        _ => "本机绘图服务异常，请稍后重试",
    };
    format!("{} {detail} ({})", engine.label(), status.as_u16())
}

pub struct Service {
    child: Child,
    http: Client,
    _dir: tempfile::TempDir,
}

// Watch the parent pipe on fd 3 (POSIX background jobs redirect fd 0 to /dev/null) so a crash or SIGKILL
// terminates the JVM, stops any engine subprocesses in its process group, and removes the socket directory.
const SUPERVISOR: &str = concat!(
    "exec 3<&0\n",
    "\"$1\" -Xmx256m -Djava.awt.headless=true -jar \"$2\" </dev/null 3<&- &\n",
    "pid=$!\n",
    "(while IFS= read -r _ <&3; do :; done; trap 'exit 0' TERM; ",
    "kill -TERM \"$pid\" 2>/dev/null || true; ",
    "if kill -0 \"$pid\" 2>/dev/null; then sleep 0.2; kill -KILL \"$pid\" 2>/dev/null || true; fi) &\n",
    "watcher=$!\n",
    "exec 3<&-\n",
    "wait \"$pid\"\n",
    "status=$?\n",
    "kill \"$watcher\" 2>/dev/null || true\n",
    "wait \"$watcher\" 2>/dev/null || true\n",
    "rm -rf \"$3\" 2>/dev/null || true\n",
    "trap '' TERM\n",
    "kill -TERM 0 2>/dev/null || true\n",
    "exit \"$status\"\n",
);

impl Service {
    pub fn launch(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|_| "未找到随应用安装的 Kroki 组件")?;
        let java = root.join("jre/bin/java");
        if !java.is_file() {
            return Err("无法启动内置 Java，检查应用包是否完整".into());
        }
        // macOS limits Unix socket paths to 104 bytes, and the default temporary path can be longer.
        let dir = tempfile::Builder::new()
            .prefix("noic-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(|_| "无法创建渲染目录")?;
        let socket = dir.path().join("kroki.sock");
        let http = Client::builder()
            .unix_socket(socket.clone())
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|_| "无法创建本机连接")?;
        let child = Command::new("/bin/sh")
            .process_group(0)
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("TMPDIR", dir.path())
            .env("PATH", "/usr/bin:/bin")
            // Java uses the native locale for executable and jar paths even when file.encoding is UTF-8.
            .env(
                "LANG",
                if cfg!(target_os = "macos") {
                    "en_US.UTF-8"
                } else {
                    "C.UTF-8"
                },
            )
            .env("NOIC_KROKI", &root)
            .env("KROKI_LISTEN", format!("unix://{}", socket.display()))
            .env("KROKI_SAFE_MODE", "secure")
            // Kroki's separate 5s subprocess default can kill a cold JVM well before the conversion limit.
            .env("KROKI_COMMAND_TIMEOUT", "20s")
            .env("KROKI_CONVERT_TIMEOUT", "20s")
            .env("KROKI_PLANTUML_SECURITY_PROFILE", "SANDBOX")
            .env("KROKI_PLANTUML_ALLOW_INCLUDE", "false")
            .env("KROKI_BODY_LIMIT", "65536")
            .env("KROKI_PLANTUML_BIN_PATH", root.join("plantuml"))
            .env("KROKI_D2_BIN_PATH", root.join("d2/bin/d2"))
            .env("KROKI_DITAA_BIN_PATH", root.join("ditaa"))
            .args(["-c", SUPERVISOR, "noic-kroki"])
            .arg(&java)
            .arg(root.join("kroki.jar"))
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "无法启动内置 Java，检查应用包是否完整")?;
        let mut service = Self { child, http, _dir: dir };
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if service.child.try_wait().ok().flatten().is_some() {
                return Err("Kroki 启动时退出".into());
            }
            if socket.exists() && service.healthy() {
                return Ok(service);
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        Err("Kroki 启动超时，请重试".into())
    }

    fn healthy(&self) -> bool {
        self.http
            .get("http://localhost/health")
            .timeout(Duration::from_secs(1))
            .send()
            .is_ok_and(|r| r.status().is_success())
    }

    fn render(&mut self, drawing: &Drawing) -> Result<Image, String> {
        validate(drawing)?;
        let path = drawing.engine.kroki_path().ok_or("此引擎未安装")?;
        let response = self
            .http
            .post(format!("http://localhost/{path}"))
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(drawing.source.clone())
            .send()
            .map_err(|_| "本地渲染超时或中断，请重试")?;
        if !response.status().is_success() {
            return Err(render_error(drawing.engine, response.status()));
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "图表读取失败")?;
        if bytes.len() as u64 > MAX_RESPONSE {
            return Err("本地图表超过 12 MiB".into());
        }
        if path.ends_with("/png") {
            Ok(Image {
                pixels: decode_png(&bytes)?,
                vector: None,
            })
        } else {
            let mut image = vector_image(String::from_utf8(bytes).map_err(|_| "无效的 SVG 文本")?)?;
            image.vector = None;
            Ok(image)
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // Closing the pipe lets the supervisor stop and reap Java before exiting, also in containers without init.
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_millis(700);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            // SAFETY: the unreaped child leads a process group created only for this renderer and its engines.
            unsafe {
                libc::killpg(self.child.id() as i32, libc::SIGKILL);
            }
            let _ = self.child.wait();
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::Engine::*;
    #[test]
    fn renderer_timeouts_and_service_errors_do_not_blame_the_diagram() {
        use reqwest::StatusCode;
        for status in [StatusCode::GATEWAY_TIMEOUT, StatusCode::REQUEST_TIMEOUT] {
            let error = render_error(PlantUml, status);
            assert!(error.contains("PlantUML") && error.contains("超时") && error.contains("重试"));
            assert!(!error.contains("语法"));
        }
        let failed = render_error(D2, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(failed.contains("500") && !failed.contains("语法"));
        assert!(render_error(PlantUml, StatusCode::PAYLOAD_TOO_LARGE).contains("拆分"));
        assert!(render_error(D2, StatusCode::BAD_REQUEST).contains("语法"));
    }

    #[test]
    fn fail_closed_on_invalid_input_or_unbundled_runtime() {
        assert!(Service::launch(std::path::Path::new("missing-kroki-resources")).is_err());
        for source in [
            "",
            "   ",
            "@startuml\n!include /tmp/file\n@enduml",
            "!INCLUDEURL https://example.invalid",
        ] {
            assert!(
                validate(&Drawing {
                    engine: PlantUml,
                    source: source.into()
                })
                .is_err()
            );
        }
        assert!(
            validate(&Drawing {
                engine: D2,
                source: "x".repeat(100_000)
            })
            .is_err()
        );
        assert!(decode_png(b"not a png").is_err());
    }
    #[test]
    fn raster_density_does_not_change_a_vectors_layout_size() {
        let xml = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 220 315"/>"#;
        let small = svg(xml, 1.0, None).unwrap();
        let large = svg(xml, 1.5, None).unwrap();
        assert_eq!(small.size, [220, 315]);
        assert_eq!(large.size, [330, 473]);
        assert_eq!(large.source_size, small.source_size);
    }

    #[test]
    fn only_explicit_bundled_routes_run_offline() {
        assert_eq!(Kroki("ditaa").kroki_path(), Some("ditaa/png"));
        assert_eq!(Kroki("structurizr").kroki_path(), Some("structurizr/png"));
        assert_eq!(Kroki("c4plantuml").kroki_path(), Some("c4plantuml/png"));
        for name in ["vega", "bpmn", "../external"] {
            let mut server = None;
            let drawing = Drawing {
                engine: Kroki(name),
                source: "sample".into(),
            };
            assert!(render(&mut server, &drawing).is_err());
            assert!(server.is_none());
        }
        for (engine, source) in [
            (Kroki("c4plantuml"), "!include <C4/C4_Context>\n!include /tmp/file"),
            (Kroki("c4plantuml"), "!include <C4/Other>"),
            (Kroki("structurizr"), "workspace extends local.dsl { }"),
            (Kroki("structurizr"), "!script groovy { }"),
            (Kroki("ditaa"), "@endditaa\n@startuml"),
        ] {
            assert!(
                validate(&Drawing {
                    engine,
                    source: source.into()
                })
                .is_err()
            );
        }
    }

    #[test]
    #[ignore = "requires the bundled JRE, Kroki, PlantUML and D2"]
    fn real_offline_gallery_and_cleanup() {
        // Exercise every executable and jar through a path like an unpacked app on a Chinese desktop.
        let install = tempfile::tempdir().unwrap();
        let root = install.path().join("应用 程序");
        std::fs::create_dir(&root).unwrap();
        for file in std::fs::read_dir(crate::resources().join("kroki")).unwrap() {
            let file = file.unwrap();
            std::os::unix::fs::symlink(file.path().canonicalize().unwrap(), root.join(file.file_name())).unwrap();
        }
        let mut service = Some(Service::launch(&root).unwrap());
        let dir = service.as_ref().unwrap()._dir.path().to_owned();
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        for &(_, engine, source) in crate::drawings::SAMPLES {
            let image = render(
                &mut service,
                &Drawing {
                    engine,
                    source: source.into(),
                },
            )
            .unwrap_or_else(|e| panic!("{engine:?}: {source}: {e}"))
            .pixels;
            assert!(image.size[0] > 32 && image.size[1] > 32);
            assert!(image.pixels.iter().any(|p| p.a() > 0 && p.r() < 180));
        }
        assert!(
            render(
                &mut service,
                &Drawing {
                    engine: D2,
                    source: "a: {".into()
                }
            )
            .is_err()
        );
        assert_eq!(
            service.as_ref().unwrap()._dir.path(),
            dir,
            "a syntax error must not restart the runtime"
        );
        let broken = service.as_mut().unwrap();
        drop(broken.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(3);
        while broken.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the test renderer did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        render(
            &mut service,
            &Drawing {
                engine: D2,
                source: "a -> b".into(),
            },
        )
        .expect("the next diagram should start a replacement renderer");
        let next = service.as_ref().unwrap()._dir.path().to_owned();
        assert_ne!(next, dir);
        drop(service);
        assert!(!dir.exists() && !next.exists());
    }

    #[test]
    fn cold_commands_get_the_conversion_budget_without_relaxing_the_sandbox() {
        let root = tempfile::tempdir().unwrap();
        let java = root.path().join("jre/bin/java");
        std::fs::create_dir_all(java.parent().unwrap()).unwrap();
        std::fs::write(
            &java,
            r#"#!/bin/sh
printf '%s\n' "$KROKI_COMMAND_TIMEOUT" "$KROKI_CONVERT_TIMEOUT" "$KROKI_SAFE_MODE" \
  "$KROKI_PLANTUML_SECURITY_PROFILE" "$KROKI_PLANTUML_ALLOW_INCLUDE" "$KROKI_BODY_LIMIT" > "$NOIC_KROKI/limits"
exit 1
"#,
        )
        .unwrap();
        std::fs::set_permissions(java, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(Service::launch(root.path()).is_err());
        assert_eq!(
            std::fs::read_to_string(root.path().join("limits")).unwrap(),
            "20s\n20s\nsecure\nSANDBOX\nfalse\n65536\n"
        );
    }

    #[test]
    fn normal_shutdown_gives_the_supervisor_time_to_reap_its_renderer() {
        let stub = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let fake = stub.path().join("fake-java");
        std::fs::write(
            &fake,
            "#!/bin/sh\ntrap 'echo stopped > result; exit 0' TERM\necho $$ > ready\nwhile :; do sleep 0.02; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
        let child = Command::new("/bin/sh")
            .process_group(0)
            .current_dir(stub.path())
            .args(["-c", SUPERVISOR, "noic-kroki"])
            .arg(fake)
            .arg("ignored.jar")
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let service = Service {
            child,
            http: Client::new(),
            _dir: dir,
        };
        let ready = stub.path().join("ready");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !ready.exists() {
            assert!(Instant::now() < deadline, "fake-java never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(service);
        assert!(stub.path().join("result").is_file(), "renderer never received TERM");
        let pid: i32 = std::fs::read_to_string(ready).unwrap().trim().parse().unwrap();
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "renderer is still present");
    }

    #[test]
    fn supervisor_cleans_up_child_and_temp_dir_when_parent_pipe_closes() {
        let dir = tempfile::Builder::new()
            .prefix("noic-sup-")
            .tempdir_in("/tmp")
            .unwrap()
            .keep();
        let pid_file = dir.join("child.pid");
        let fake = dir.join("fake-java");
        std::fs::write(
            &fake,
            format!("#!/bin/sh\necho $$ > {}\nexec sleep 30\n", pid_file.display()),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut child = Command::new("/bin/sh")
            .process_group(0)
            .args(["-c", SUPERVISOR, "noic-kroki"])
            .arg(&fake)
            .arg("ignored.jar")
            .arg(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let ready = Instant::now() + Duration::from_secs(3);
        let fake_pid = loop {
            if let Ok(raw) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = raw.trim().parse::<i32>()
            {
                break pid;
            }
            assert!(Instant::now() < ready, "fake-java never started");
            std::thread::sleep(Duration::from_millis(20));
        };
        // Simulate abrupt parent termination with no Rust-side cleanup.
        drop(stdin);
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "supervisor did not exit after pipe EOF");
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(
            !dir.exists(),
            "supervisor should remove its temp directory on parent exit"
        );
        assert_ne!(unsafe { libc::kill(fake_pid, 0) }, 0, "fake-java should be terminated");
    }
}
