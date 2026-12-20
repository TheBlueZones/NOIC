mod activity;
mod api;
mod app;
mod attachments;
mod bridge;
mod cards;
mod chat;
mod checks;
mod diagram;
mod dialog_access;
mod documents;
mod drawings;
mod flow;
mod highlight;
mod input;
mod kroki;
mod paste;
mod ripple;
mod snippet;
mod typography;
mod workbench;

fn resources() -> std::path::PathBuf {
    let exe = std::env::current_exe().expect("executable path");
    let base = exe.parent().unwrap();
    if base.ends_with("MacOS") {
        return base.parent().unwrap().join("Resources");
    }
    if cfg!(debug_assertions) && !base.join("Resources").is_dir() {
        return std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../build/native-resources");
    }
    base.join("Resources")
}

fn check_service() -> Result<(), String> {
    // --version does not import the session server, which can have additional runtime dependencies.
    let home = tempfile::tempdir().map_err(|_| "无法创建自检临时目录")?;
    let mut cli = api::core_command();
    cli.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .env("NOIC_HOME", home.path())
        .env("NOIC_WEB_IDLE_S", "10")
        .current_dir(home.path());
    let service = api::Api::start(cli)?;
    let state = service.get("state?no_project=1");
    let stopped = service.post("shutdown", &serde_json::json!({}));
    let state = state.map_err(|_| "随包服务无法读取空白配置")?;
    if state["version"] != env!("CARGO_PKG_VERSION") || !state["projects"].is_array() {
        return Err("随包服务版本或项目列表异常".into());
    }
    stopped.map_err(|_| "随包服务未能正常关闭")?;
    Ok(())
}

fn check_install() -> Result<(), String> {
    let core = api::core_command()
        .arg("--version")
        .output()
        .map_err(|_| "Python 核心不可用")?;
    let expected = concat!("NOIC ", env!("CARGO_PKG_VERSION"));
    if !core.status.success() || String::from_utf8_lossy(&core.stdout).trim() != expected {
        return Err("随包的 Python 核心未能启动或版本不一致".into());
    }
    check_service()?;
    let mut service = None;
    for &(label, engine, source) in drawings::SAMPLES {
        let image = kroki::render(
            &mut service,
            &diagram::Drawing {
                engine,
                source: source.into(),
            },
        )?;
        if !image.pixels.pixels.iter().any(|pixel| pixel.a() > 0 && pixel.r() < 180) {
            return Err(format!("{label} 输出为空"));
        }
    }
    println!(
        "{expected}: bundled core, local service and {} offline diagrams OK",
        drawings::SAMPLES.len()
    );
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "needs packaged core, uses an empty temporary home"]
fn bundled_service_roundtrip() {
    check_service().unwrap();
}

fn main() -> eframe::Result {
    if std::env::args_os().nth(1).is_some_and(|s| s == "--check-install") {
        if let Err(error) = check_install() {
            eprintln!("NOIC: {error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../desktop/build/icon.png")).expect("NOIC icon");
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("NOIC")
        .with_app_id("app.noic.native")
        .with_inner_size([1152., 776.])
        .with_min_inner_size([800., 530.])
        .with_icon(icon);
    #[cfg(feature = "window-test")]
    let viewport = if std::env::var_os("NOIC_CARD_TEST").is_some() {
        viewport.with_inner_size([1440., 940.])
    } else if std::env::var_os("NOIC_WINDOW_COMPACT").is_some() {
        viewport.with_inner_size([800., 530.])
    } else {
        viewport
    };
    #[cfg(feature = "window-test")]
    let viewport = if let Ok(slot) = std::env::var("NOIC_WRITER_SLOT") {
        // Keep a strip of every test window visible. AppKit can throttle redraws for fully occluded windows.
        let n = f32::from(slot.parse::<u8>().unwrap().clamp(1, 6));
        viewport.with_position([22. * n, 48. + 22. * n])
    } else {
        viewport
    };
    eframe::run_native(
        "NOIC",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))),
    )
}
