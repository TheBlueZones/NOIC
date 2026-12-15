mod api;
mod app;
mod bridge;
mod chat;
mod diagram;
mod drawings;
mod kroki;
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

fn check_install() -> Result<(), String> {
    let core = api::core_command()
        .arg("--version")
        .output()
        .map_err(|_| "Python 核心不可用")?;
    let expected = concat!("NOIC ", env!("CARGO_PKG_VERSION"));
    if !core.status.success() || String::from_utf8_lossy(&core.stdout).trim() != expected {
        return Err("随包的 Python 核心未能启动或版本不一致".into());
    }
    let mut service = kroki::Service::launch(&resources().join("kroki"))?;
    for &(label, engine, source) in drawings::SAMPLES {
        let image = service.render(&diagram::Drawing {
            engine,
            source: source.into(),
        })?;
        if !image.pixels.iter().any(|pixel| pixel.a() > 0 && pixel.r() < 180) {
            return Err(format!("{label} 输出为空"));
        }
    }
    println!(
        "{expected}: bundled core and {} offline diagrams OK",
        drawings::SAMPLES.len()
    );
    Ok(())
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
    eframe::run_native(
        "NOIC",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))),
    )
}
