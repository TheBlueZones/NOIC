//! Read only this test process's own AppKit elements. No AX trust, global input or VoiceOver settings are involved.
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, Message, msg_send, rc::Retained, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSString};

#[derive(Default)]
pub(super) enum Stage {
    #[default]
    Composer,
    Search,
    Return,
    Watching,
    Answered,
    Quoted,
    Removing,
    Done,
}

#[derive(Default)]
struct Controls {
    composer: bool,
    reply_status: bool,
    quote: Option<Retained<NSObject>>,
    remove: Option<Retained<NSObject>>,
    reply_focus: Option<bool>,
    query: bool,
    open: Option<Retained<NSObject>>,
    close: Option<Retained<NSObject>>,
}

impl Controls {
    fn collect(&mut self, node: &NSObject, depth: usize) {
        assert!(depth < 64, "unbounded accessibility hierarchy");
        if node.respondsToSelector(sel!(accessibilityTitle)) && node.respondsToSelector(sel!(accessibilityRole)) {
            // Both selectors are AppKit string getters. Never read input values or other windows.
            let role: Option<Retained<NSString>> = unsafe { msg_send![node, accessibilityRole] };
            let name: Option<Retained<NSString>> = unsafe { msg_send![node, accessibilityTitle] };
            if let (Some(role), Some(name)) = (role, name) {
                match (role.to_string().as_str(), name.to_string().as_str()) {
                    ("AXTextArea" | "AXTextField", "输入消息") => self.composer = true,
                    ("AXTextField", "搜索标题、项目或对话内容") => self.query = true,
                    ("AXButton", "搜索对话") => self.open = actionable(node),
                    ("AXButton", "引用全文") => self.quote = actionable(node),
                    ("AXButton", "移除引用 1") => self.remove = actionable(node),
                    ("AXTextArea" | "AXTextField", "回复引用 1") => {
                        assert!(node.respondsToSelector(sel!(isAccessibilityFocused)));
                        // Query the focus flag of our own field, never its contents.
                        self.reply_focus = Some(unsafe { msg_send![node, isAccessibilityFocused] });
                    }
                    ("AXGroup", "回复已完成") => {
                        assert!(node.respondsToSelector(sel!(accessibilityValue)));
                        // Only the generated status can use this role and label in our scripted conversation.
                        let value: Option<Retained<NSObject>> = unsafe { msg_send![node, accessibilityValue] };
                        self.reply_status = value
                            .and_then(|v| v.downcast::<NSString>().ok())
                            .is_some_and(|v| v.to_string() == "回复已完成");
                    }
                    ("AXButton", "关闭搜索") => self.close = actionable(node),
                    _ => {}
                }
            }
        }
        if node.respondsToSelector(sel!(accessibilityChildren)) {
            // The accesskit_macos view adapter activates when AppKit asks for its children.
            let children: Option<Retained<NSArray<NSObject>>> = unsafe { msg_send![node, accessibilityChildren] };
            if let Some(children) = children {
                for child in children.iter() {
                    self.collect(&child, depth + 1);
                }
            }
        }
    }
}

fn actionable(node: &NSObject) -> Option<Retained<NSObject>> {
    // AppKit can expose a modal's labels during layout before the controls accept actions.
    // Wait for the action on a fresh tree, without retaining a disabled element across frames.
    assert!(node.respondsToSelector(sel!(isAccessibilityEnabled)));
    assert!(node.respondsToSelector(sel!(isAccessibilitySelectorAllowed:)));
    // Both NSAccessibility getters return BOOL. Ask about the exact selector used by press().
    let enabled: bool = unsafe { msg_send![node, isAccessibilityEnabled] };
    let press = sel!(accessibilityPerformPress);
    let allowed: bool = unsafe { msg_send![node, isAccessibilitySelectorAllowed: press] };
    (enabled && allowed).then(|| node.retain())
}

fn press(node: &NSObject) {
    assert!(node.respondsToSelector(sel!(accessibilityPerformPress)));
    // Standard NSAccessibility action, BOOL return type. It delivers the event on a subsequent frame.
    let pressed: bool = unsafe { msg_send![node, accessibilityPerformPress] };
    assert!(pressed, "AppKit declined accessibility action");
}

fn inspect() -> Option<Controls> {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    let window = app.windows().iter().find(|w| crate::paste::probe::target(w))?;
    let mut controls = Controls::default();
    let view = window.contentView()?;
    controls.collect(&view, 0);
    Some(controls)
}

impl Stage {
    pub(super) fn check_status(&mut self, dir: &str) {
        // The live region is present in the platform tree for one frame, even during a pending send.
        if matches!(self, Self::Watching) && inspect().is_some_and(|controls| controls.reply_status) {
            std::fs::write(std::path::Path::new(dir).join("appkit-status"), b"ok").unwrap();
            *self = Self::Answered;
        }
    }

    pub(super) fn check_quote(&mut self, dir: &str) -> bool {
        if matches!(self, Self::Done) {
            return true;
        }
        let Some(controls) = inspect() else { return false };
        match self {
            Self::Answered if controls.quote.is_some() => {
                press(controls.quote.as_deref().unwrap());
                eprintln!("NOIC accessibility step 3");
                *self = Self::Quoted;
            }
            Self::Quoted if controls.reply_focus == Some(true) && controls.remove.is_some() => {
                press(controls.remove.as_deref().unwrap());
                eprintln!("NOIC accessibility step 4");
                *self = Self::Removing;
            }
            Self::Removing if controls.composer && controls.reply_focus.is_none() && controls.remove.is_none() => {
                std::fs::write(std::path::Path::new(dir).join("appkit-quote"), b"ok").unwrap();
                *self = Self::Done;
                return true;
            }
            _ => {}
        }
        false
    }

    pub(super) fn complete(&mut self, dir: &str) -> bool {
        if matches!(self, Self::Watching | Self::Done) {
            return true;
        }
        let Some(controls) = inspect() else { return false };
        match self {
            Self::Composer if controls.composer && controls.open.is_some() => {
                press(controls.open.as_deref().unwrap());
                eprintln!("NOIC accessibility step 1");
                *self = Self::Search;
            }
            Self::Search if controls.query && controls.close.is_some() && !controls.composer => {
                press(controls.close.as_deref().unwrap());
                eprintln!("NOIC accessibility step 2");
                *self = Self::Return;
            }
            Self::Return if controls.composer && !controls.query && controls.close.is_none() => {
                std::fs::write(std::path::Path::new(dir).join("appkit-controls"), b"ok").unwrap();
                *self = Self::Watching;
                return true;
            }
            _ => {}
        }
        false
    }
}
