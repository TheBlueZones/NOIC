//! Exercise the marked-text client of this test window without changing the system input source.
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSApplication, NSView};
use objc2_foundation::{NSRange, NSString};

#[derive(Default)]
pub(super) enum Stage {
    #[default]
    Start,
    Marked,
    Replaced,
    Committing,
    Confirming,
    Done,
}

// AppKit counts UTF-16 code units. NSNotFound asks it to replace just the marked range.
const CURRENT: NSRange = NSRange::new(isize::MAX as usize, 0);

fn mark(view: &NSView, value: &str) {
    assert!(view.respondsToSelector(sel!(setMarkedText:selectedRange:replacementRange:)));
    assert!(view.respondsToSelector(sel!(hasMarkedText)));
    let selection = NSRange::new(value.encode_utf16().count(), 0);
    let string = NSString::from_str(value);
    // SAFETY: NSTextInputClient accepts an NSString and two NSRanges on the main thread.
    unsafe {
        let _: () = msg_send![view, setMarkedText: &*string, selectedRange: selection, replacementRange: CURRENT];
        let has_text: bool = msg_send![view, hasMarkedText];
        assert_eq!(has_text, !value.is_empty());
    }
}

impl Stage {
    pub(super) fn confirm(&mut self) -> bool {
        if !matches!(self, Self::Committing) {
            return false;
        }
        *self = Self::Confirming;
        true
    }

    pub(super) fn done(&self) -> bool {
        matches!(self, Self::Done)
    }

    pub(super) fn advance(&mut self, draft: &str) -> bool {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        let Some(window) = app.windows().iter().find(|w| crate::paste::probe::target(w)) else {
            return false;
        };
        let view = window.contentView().expect("missing NOIC content view");
        match self {
            Self::Start => {
                assert!(draft.is_empty());
                eprintln!("NOIC text input started");
                mark(&view, "ni");
                *self = Self::Marked;
            }
            Self::Marked if draft == "ni" => {
                eprintln!("NOIC text input marked");
                mark(&view, "nihao");
                *self = Self::Replaced;
            }
            Self::Replaced if draft == "nihao" => {
                eprintln!("NOIC text input replaced");
                assert!(view.respondsToSelector(sel!(insertText:replacementRange:)));
                let text = NSString::from_str("你好，世界");
                *self = Self::Committing;
                // SAFETY: This is the marked string's own NSTextInputClient on the main thread.
                unsafe {
                    let _: () = msg_send![&*view, insertText: &*text, replacementRange: CURRENT];
                }
                // A normal keyDown clears the marked range after interpretKeyEvents returns.
                mark(&view, "");
            }
            Self::Confirming if draft == "你好，世界" => {
                eprintln!("NOIC text input committed");
                *self = Self::Done;
                return true;
            }
            _ => {}
        }
        false
    }
}
