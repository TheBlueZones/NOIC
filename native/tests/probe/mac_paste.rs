//! Window probes post to the test application only. Never touch the general pasteboard.
use objc2::{ClassType, MainThreadMarker, msg_send, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSGraphicsContext, NSPasteboard, NSWindow,
};
use objc2_foundation::{NSData, NSPoint, NSString};
use std::path::Path;

thread_local! {
    static BOARD: Retained<NSPasteboard> = NSPasteboard::pasteboardWithUniqueName();
}

pub fn board() -> Retained<NSPasteboard> {
    BOARD.with(Clone::clone)
}

// AppKit clears isMainWindow when the user switches apps. Synthetic keys only target this process's NOIC window.
pub fn target(w: &NSWindow) -> bool {
    w.canBecomeMainWindow() && w.isVisible() && w.title().to_string() == "NOIC"
}

pub fn post(dir: &Path, kind: &str) -> bool {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let Some(window) = app.windows().iter().find(|w| target(w)) else {
        return false;
    };
    let board = board();
    board.clearContents();
    let put = |ty: &str, value: &str| {
        assert!(board.setString_forType(&NSString::from_str(value), &NSString::from_str(ty)));
    };
    match kind {
        "png" => {
            let bytes = std::fs::read(dir.join("screenshot.png")).unwrap();
            assert!(board.setData_forType(Some(&NSData::with_bytes(&bytes)), &NSString::from_str("public.png")));
        }
        "file" => {
            let path = reqwest::Url::from_file_path(dir.join("项目 说明.txt")).unwrap();
            put("public.file-url", path.as_str());
            put("public.utf8-plain-text", "Finder fallback");
        }
        "table" => put("public.utf8-tab-separated-values-text", "名称\t数量\r\n纸张\t2"),
        _ => unreachable!(),
    }
    let v = NSString::from_str("v");
    // The AppKit key factory requires a nil graphics context and a valid window number in this process.
    let key: Option<Retained<NSEvent>> = unsafe {
        msg_send![NSEvent::class(),
            keyEventWithType: NSEventType::KeyDown,
            location: NSPoint::new(0., 0.),
            modifierFlags: NSEventModifierFlags::Command,
            timestamp: 0.0_f64,
            windowNumber: window.windowNumber(),
            context: None::<&NSGraphicsContext>,
            characters: &*v,
            charactersIgnoringModifiers: &*v,
            isARepeat: false,
            keyCode: 9_u16,
        ]
    };
    app.postEvent_atStart(&key.expect("synthetic Cmd+V"), false);
    true
}
