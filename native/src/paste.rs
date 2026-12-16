//! Only an explicit paste into the message editor can access the system pasteboard.
use crate::attachments::Input;
use eframe::egui::{Context, Event, RawInput};

#[cfg(all(feature = "window-test", target_os = "macos"))]
#[path = "../tests/probe/mac_paste.rs"]
pub mod probe;

pub fn fold(text: &str) -> bool {
    text.chars().take(2001).count() > 2000 || text.lines().take(31).count() > 30
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::attachments::{MAX_INPUT, MAX_ITEMS};
    use block2::RcBlock;
    use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags as Flags, NSPasteboard, NSPasteboardItem};
    use objc2_foundation::NSString;
    use std::cell::{Cell, RefCell};
    use std::ptr::{NonNull, null_mut};
    use std::rc::Rc;

    fn read_item(item: &NSPasteboardItem) -> Input {
        // Finder publishes a name, a preview and a URL for the same file. Never parse paths out of plain text.
        if let Some(url) = item.stringForType(&NSString::from_str("public.file-url")) {
            return reqwest::Url::parse(&url.to_string())
                .ok()
                .filter(|url| url.scheme() == "file" && url.host().is_none())
                .and_then(|url| url.to_file_path().ok())
                .map(Input::File)
                .unwrap_or(Input::Error("只支持本机文件"));
        }
        let string = |kind| item.stringForType(&NSString::from_str(kind)).map(|s| s.to_string());
        let text = string("public.utf8-tab-separated-values-text").or_else(|| string("public.utf8-plain-text"));
        let types = item.types();
        if let Some(t) = &text
            && !t.is_empty()
            && (t.contains('\t') || types.iter().any(|ty| ty.to_string() == "public.html"))
        {
            return Input::Text(t.clone());
        }
        for (kind, name) in [
            ("public.png", "粘贴图片.png"),
            ("public.jpeg", "粘贴图片.jpg"),
            ("org.webmproject.webp", "粘贴图片.webp"),
            ("com.compuserve.gif", "粘贴图片.gif"),
            ("com.adobe.pdf", "粘贴文档.pdf"),
            ("public.tiff", "粘贴图片.tiff"),
            ("public.rtf", "粘贴文本.rtf"),
            ("public.html", "粘贴网页.html"),
        ] {
            if matches!(kind, "public.rtf" | "public.html") && text.as_ref().is_some_and(|t| !t.is_empty()) {
                break;
            }
            if let Some(data) = item.dataForType(&NSString::from_str(kind)) {
                if data.len() > MAX_INPUT {
                    return Input::Error("剪贴板文件超过 20 MB");
                }
                return Input::Bytes(name.into(), data.to_vec());
            }
        }
        text.or_else(|| string("public.url"))
            .map(Input::Text)
            .unwrap_or(Input::Error("不支持此剪贴板格式"))
    }

    pub(super) fn read(board: &NSPasteboard) -> Vec<Input> {
        if let Some(items) = board.pasteboardItems()
            && !items.is_empty()
        {
            if items.len() > MAX_ITEMS {
                return vec![Input::Error("一次最多粘贴 16 个附件")];
            }
            return items.iter().map(|item| read_item(&item)).collect();
        }
        vec![Input::Error("剪贴板没有可粘贴的内容")]
    }

    pub struct Paste {
        active: Rc<Cell<bool>>,
        pending: Rc<RefCell<Vec<Input>>>,
        monitor: Option<Retained<AnyObject>>,
    }

    impl Paste {
        pub fn new(ctx: &Context) -> Self {
            let active = Rc::new(Cell::new(false));
            let pending = Rc::new(RefCell::new(Vec::new()));
            let (enabled, inbox, ctx) = (active.clone(), pending.clone(), ctx.clone());
            // egui-winit consumes Cmd+V before emitting a key-down, even when the pasteboard has no text.
            let block = RcBlock::new(move |ptr: NonNull<NSEvent>| {
                // AppKit passes a valid key event for the duration of this local, main-thread callback.
                let event = unsafe { ptr.as_ref() };
                if !enabled.get()
                    || event.modifierFlags() & (Flags::Command | Flags::Control | Flags::Option | Flags::Shift)
                        != Flags::Command
                    || !event
                        .charactersIgnoringModifiers()
                        .is_some_and(|s| s.to_string().eq_ignore_ascii_case("v"))
                    || !MainThreadMarker::new()
                        .and_then(|mtm| event.window(mtm))
                        .is_some_and(|w| {
                            #[cfg(feature = "window-test")]
                            if std::env::var_os("NOIC_WINDOW_TEST").is_some() {
                                return super::probe::target(&w);
                            }
                            w.isMainWindow()
                        })
                {
                    return ptr.as_ptr();
                }
                if !event.isARepeat() {
                    #[cfg(feature = "window-test")]
                    let board = if std::env::var_os("NOIC_WINDOW_TEST").is_some() {
                        super::probe::board()
                    } else {
                        NSPasteboard::generalPasteboard()
                    };
                    #[cfg(not(feature = "window-test"))]
                    let board = NSPasteboard::generalPasteboard();
                    let inputs = read(&board);
                    inbox.borrow_mut().extend(inputs);
                    ctx.request_repaint();
                }
                null_mut()
            });
            // We return the original event or nil. The retained monitor is removed when the app closes.
            let monitor =
                unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) };
            Self {
                active,
                pending,
                monitor,
            }
        }

        pub fn enable(&mut self, active: bool) {
            self.active.set(active);
        }

        pub fn drain(&mut self, raw: &mut RawInput) -> Vec<Input> {
            let mut inputs = std::mem::take(&mut *self.pending.borrow_mut());
            if inputs.len() == 1
                && matches!(inputs.first(), Some(Input::Text(_)))
                && let Some(Input::Text(s)) = inputs.pop()
            {
                raw.events.insert(0, Event::Paste(s.replace("\r\n", "\n")));
            }
            inputs
        }
    }

    impl Drop for Paste {
        fn drop(&mut self) {
            if let Some(monitor) = self.monitor.take() {
                // This is the token returned by addLocalMonitorForEventsMatchingMask_handler above.
                unsafe { NSEvent::removeMonitor(&monitor) };
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::Paste;

#[cfg(any(not(target_os = "macos"), test))]
fn wants_clipboard_fallback(active: bool, events: &[Event]) -> bool {
    use eframe::egui::{Key, Modifiers};
    if !active || events.iter().any(|e| matches!(e, Event::Paste(_))) {
        return false;
    }
    events.iter().any(|e| {
        matches!(
            e,
            Event::Key {
                key: Key::V,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if modifiers.matches_exact(Modifiers::COMMAND)
        )
    })
}

#[cfg(not(target_os = "macos"))]
#[derive(Default)]
pub struct Paste {
    active: bool,
}

#[cfg(not(target_os = "macos"))]
impl Paste {
    pub fn new(_: &Context) -> Self {
        Self::default()
    }
    pub fn enable(&mut self, active: bool) {
        self.active = active;
    }
    pub fn drain(&mut self, raw: &mut RawInput) -> Vec<Input> {
        use image::{ImageFormat, RgbaImage};
        if !wants_clipboard_fallback(self.active, &raw.events) {
            return vec![];
        }
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            if let Ok(paths) = clipboard.get().file_list()
                && !paths.is_empty()
            {
                return paths.into_iter().map(Input::File).collect();
            }
            if let Ok(im) = clipboard.get_image()
                && let Some(rgba) = RgbaImage::from_raw(im.width as u32, im.height as u32, im.bytes.into_owned())
            {
                let mut png = Vec::new();
                if rgba
                    .write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)
                    .is_ok()
                {
                    return vec![Input::Bytes("粘贴图片.png".into(), png)];
                }
            }
        }
        vec![Input::Error("不支持此剪贴板格式")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Key, Modifiers};

    #[test]
    fn non_macos_paste_triggers_on_keydown_without_sticky_state() {
        let press = |modifiers, repeat| Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let release = |modifiers| Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        };
        assert!(!wants_clipboard_fallback(false, &[press(Modifiers::COMMAND, false)]));
        // Same-frame text paste suppresses fallback; a subsequent Ctrl+V frame is unaffected.
        assert!(!wants_clipboard_fallback(
            true,
            &[Event::Paste("hello".into()), press(Modifiers::COMMAND, false)]
        ));
        assert!(wants_clipboard_fallback(true, &[press(Modifiers::COMMAND, false)]));
        // Releasing Ctrl before V no longer affects detection because fallback triggers on press.
        assert!(!wants_clipboard_fallback(true, &[release(Modifiers::NONE)]));
        assert!(!wants_clipboard_fallback(true, &[press(Modifiers::COMMAND, true)]));
    }
}
