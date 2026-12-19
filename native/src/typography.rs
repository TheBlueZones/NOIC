//! Select real faces instead of assuming index zero in a system font collection is Simplified Chinese.
use eframe::egui::{self, FontData, FontDefinitions, FontFamily, RichText, Ui};
use resvg::usvg::fontdb::{Database, FaceInfo, Source, Stretch, Style};
use std::sync::{Arc, LazyLock};

struct Collection {
    bytes: Arc<Vec<u8>>,
    regular: u32,
    emphasis: Option<u32>,
}

fn simplified(face: &FaceInfo) -> bool {
    face.families
        .iter()
        .any(|(name, _)| name.ends_with(" SC") || name.ends_with("简体中文"))
        || ["PingFangSC", "STHeitiSC", "NotoSansCJKsc"]
            .iter()
            .any(|prefix| face.post_script_name.trim_start_matches('.').starts_with(prefix))
}

fn collection(paths: &[&str]) -> Option<Collection> {
    paths.iter().find_map(|path| {
        let bytes = Arc::new(std::fs::read(path).ok()?);
        let mut db = Database::new();
        db.load_font_source(Source::Binary(bytes.clone()));
        let faces = || db.faces().filter(|face| face.style == Style::Normal);
        let regular = faces().min_by_key(|face| {
            (
                !simplified(face),
                face.stretch != Stretch::Normal,
                face.weight.0.abs_diff(400),
                face.index,
            )
        })?;
        let emphasis = faces()
            .filter(|face| face.weight.0 >= 500 && simplified(face) == simplified(regular))
            .min_by_key(|face| (face.stretch != Stretch::Normal, face.weight.0.abs_diff(600), face.index));
        Some(Collection {
            bytes,
            regular: regular.index,
            emphasis: emphasis.map(|f| f.index),
        })
    })
}

impl Collection {
    fn face(&'static self, index: u32) -> Arc<FontData> {
        let mut data = FontData::from_static(self.bytes.as_slice());
        data.index = index;
        Arc::new(data)
    }
}

// egui would copy owned collection bytes for each face, and again when zooming. Both faces borrow the
// same read-only bytes for the application's lifetime. No system font files are redistributed.
static CHINESE: LazyLock<Option<Collection>> = LazyLock::new(|| {
    collection(&[
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Supplemental/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ])
});

static CHINESE_BOLD: LazyLock<Option<Collection>> = LazyLock::new(|| {
    collection(&[
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Bold.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
    ])
});

static LATIN: LazyLock<Option<Collection>> =
    LazyLock::new(|| collection(&["/System/Library/Fonts/HelveticaNeue.ttc"]));
static MONO: LazyLock<Option<Collection>> = LazyLock::new(|| collection(&["/System/Library/Fonts/Menlo.ttc"]));

fn emphasis() -> FontFamily {
    static FAMILY: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name("NOIC Semibold".into()));
    FAMILY.clone()
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut bold = Vec::new();
    if let Some(font) = LATIN.as_ref() {
        fonts.font_data.insert("Helvetica Neue".into(), font.face(font.regular));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "Helvetica Neue".into());
        if let Some(index) = font.emphasis {
            fonts.font_data.insert("Helvetica Neue Medium".into(), font.face(index));
            bold.push("Helvetica Neue Medium".into());
        }
    }
    if let Some(font) = CHINESE.as_ref() {
        fonts.font_data.insert("CJK".into(), font.face(font.regular));
        for fallback in fonts.families.values_mut() {
            fallback.push("CJK".into());
        }
        let weight = font.emphasis.map(|index| font.face(index)).or_else(|| {
            CHINESE_BOLD
                .as_ref()
                .map(|bold| bold.face(bold.emphasis.unwrap_or(bold.regular)))
        });
        if let Some(data) = weight {
            fonts.font_data.insert("CJK Semibold".into(), data);
            bold.push("CJK Semibold".into());
        }
    }
    if let Some(font) = MONO.as_ref() {
        fonts.font_data.insert("Menlo".into(), font.face(font.regular));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "Menlo".into());
    }
    bold.extend(fonts.families[&FontFamily::Proportional].iter().cloned());
    fonts.families.insert(emphasis(), bold);
    ctx.set_fonts(fonts);
}

pub fn strong(ui: &Ui, text: RichText) -> RichText {
    let family = emphasis();
    if ui.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        text.family(family)
    } else {
        text.strong()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_choose_simplified_chinese_and_share_the_underlying_font_bytes() {
        let Some(font) = CHINESE.as_ref() else { return };
        let mut db = Database::new();
        db.load_font_source(Source::Binary(font.bytes.clone()));
        let regular = db.faces().find(|face| face.index == font.regular).unwrap();
        if db.faces().any(|face| face.style == Style::Normal && simplified(face)) {
            assert!(simplified(regular), "{}", regular.post_script_name);
        }
        if let Some(index) = font.emphasis {
            let bold = db.faces().find(|face| face.index == index).unwrap();
            assert_eq!(simplified(regular), simplified(bold));
            assert!(bold.weight.0 >= 500);
        }
        let a = font.face(font.regular);
        let b = font.face(font.emphasis.unwrap_or(font.regular));
        assert_eq!(a.font.as_ptr(), b.font.as_ptr());
    }

    #[test]
    fn malformed_font_data_is_skipped() {
        let path = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(path.path(), b"not a font").unwrap();
        assert!(collection(&[path.path().to_str().unwrap()]).is_none());
    }
}
