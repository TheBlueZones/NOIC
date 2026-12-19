//! One private text file per composer. A command, attachment or quote is never reconstructed or sent.
use super::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

const INTERVAL: Duration = Duration::from_millis(450);
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const UNAVAILABLE: &str = "本机草稿不可用，请在退出前复制正文";
const CONFLICT: &str = "其他窗口改过草稿，未覆盖。请先复制正文";

struct Binding {
    key: String,
    path: PathBuf,
    saved: String,
}

pub(super) struct Drafts {
    folder: PathBuf,
    current: Option<Binding>,
    pending: Option<Instant>,
    restored: bool,
    enabled: bool,
    warning: Option<&'static str>,
}

fn read(path: &Path) -> Result<String, &'static str> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() && m.len() <= MAX_BYTES => fs::read_to_string(path).map_err(|_| UNAVAILABLE),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        _ => Err(UNAVAILABLE),
    }
}

// Two app windows can be editing the same conversation. Lock only for the compare and replace.
fn lock(folder: &Path) -> Result<fs::File, &'static str> {
    let mut options = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    if let Err(e) = options.create(folder)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(UNAVAILABLE);
    }
    if !folder.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err(UNAVAILABLE);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(".lock"))
        .map_err(|_| UNAVAILABLE)?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor belongs to this live File. Closing it releases the advisory lock.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("草稿正在写入，请稍后再试");
        }
    }
    Ok(file)
}

impl Drafts {
    pub(super) fn new(home: &Path) -> Self {
        let folder = home.join("native-drafts");
        Self {
            enabled: home.is_absolute() && !folder.join("off").try_exists().unwrap_or(true),
            folder,
            current: None,
            pending: None,
            restored: false,
            warning: None,
        }
    }

    fn bind(&mut self, key: String, draft: &mut Draft) {
        self.pending = None;
        self.restored = false;
        self.current = None;
        self.warning = None;
        if !self.enabled || self.folder.join("off").try_exists().unwrap_or(true) {
            return;
        }
        let path = self.folder.join(format!("{:x}.txt", Sha256::digest(&key)));
        if self.folder.is_symlink() {
            self.warning = Some(UNAVAILABLE);
            return;
        }
        let saved = match read(&path) {
            Ok(body) => body,
            Err(e) => {
                self.warning = Some(e);
                return;
            }
        };
        if draft.is_empty() && !saved.is_empty() {
            draft.text.clone_from(&saved);
            self.restored = true;
        } else if !draft.is_empty() && draft.text != saved && !saved.is_empty() {
            self.warning = Some(CONFLICT);
            return;
        }
        self.current = Some(Binding { key, path, saved });
    }

    pub(super) fn edited(&mut self) {
        if self.current.is_some() {
            self.restored = false;
            self.pending.get_or_insert_with(Instant::now);
        }
    }

    pub(super) fn tick(&mut self, ctx: &Context, text: &str) {
        if let Some(start) = self.pending {
            let left = INTERVAL.saturating_sub(start.elapsed());
            if left.is_zero() || !ctx.input(|i| i.focused) {
                self.flush(text);
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    fn write(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(entry) = self.current.as_mut() else {
            return Ok(());
        };
        if entry.saved == text {
            return Ok(());
        }
        if text.len() as u64 > MAX_BYTES {
            return Err("正文超过 2 MB，未保存本机草稿");
        }
        let _guard = lock(&self.folder)?;
        if self.folder.join("off").try_exists().map_err(|_| UNAVAILABLE)? {
            return Err("本机草稿已在其他窗口关闭");
        }
        if read(&entry.path)? != entry.saved {
            return Err(CONFLICT);
        }
        if text.is_empty() {
            fs::remove_file(&entry.path).map_err(|_| UNAVAILABLE)?;
        } else {
            let mut tmp = tempfile::NamedTempFile::new_in(&self.folder).map_err(|_| UNAVAILABLE)?;
            tmp.write_all(text.as_bytes()).map_err(|_| UNAVAILABLE)?;
            tmp.persist(&entry.path).map_err(|_| UNAVAILABLE)?;
        }
        entry.saved = text.into();
        Ok(())
    }

    pub(super) fn flush(&mut self, text: &str) {
        self.pending = None;
        if self.current.is_some() {
            self.warning = self.write(text).err();
        }
    }

    pub(super) fn hint(&self, text: &str) -> Option<&'static str> {
        if let Some(warning) = self.warning {
            return Some(warning);
        }
        let entry = self.current.as_ref()?;
        if text.is_empty() || text != entry.saved {
            return None;
        }
        Some(if self.restored {
            "已恢复正文"
        } else {
            "正文已暂存"
        })
    }

    fn set_enabled(&mut self, on: bool) -> Result<(), &'static str> {
        let _guard = lock(&self.folder)?;
        let file = self.folder.join("off");
        if on {
            fs::remove_file(file).map_err(|_| UNAVAILABLE)?;
        } else {
            fs::File::create_new(file).map_err(|_| UNAVAILABLE)?;
        }
        self.enabled = on;
        Ok(())
    }
}

impl App {
    pub(super) fn restore_draft(&mut self) {
        let key = self.draft_key();
        if self.local.current.as_ref().is_some_and(|b| b.key == key) {
            return;
        }
        if self.draft.is_empty()
            && let Some(draft) = self.drafts.remove(&key)
        {
            self.draft = draft;
        }
        self.local.bind(key, &mut self.draft);
    }

    pub(super) fn leave_draft(&mut self) {
        let draft = std::mem::take(&mut self.draft);
        self.local.flush(&draft.text);
        if !draft.is_empty()
            && (self.local.warning.is_some()
                || self.local.current.is_none()
                || !draft.attachments.is_empty()
                || !draft.replies.is_empty())
        {
            self.drafts.insert(self.draft_key(), draft);
        }
        self.local.current = None;
    }

    // A first message can fail after the server has created its session. Keep the text at its new address.
    pub(super) fn move_draft(&mut self) {
        let key = self.draft_key();
        if !self.local.current.as_ref().is_some_and(|b| b.key != key) {
            return;
        }
        let previous = self.local.current.take();
        self.local.bind(key, &mut self.draft);
        self.local.flush(&self.draft.text);
        if self.local.current.is_some() && self.local.warning.is_none() {
            let active = std::mem::replace(&mut self.local.current, previous);
            self.local.flush("");
            self.local.current = active;
        }
    }

    pub(super) fn draft_settings(&mut self, ui: &mut Ui) {
        let mut enabled = self.local.enabled;
        if ui
            .checkbox(&mut enabled, "本机保存文字草稿")
            .on_hover_text("仅在本机保存未发送的输入正文，附件和引用不写入。关闭后停止读写，保留已存草稿。")
            .changed()
        {
            if let Err(error) = self.local.set_enabled(enabled) {
                self.error = error.into();
                return;
            }
            self.local.current = None;
            self.restore_draft();
            self.local.edited();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_draft_only_saves_after_an_edit_and_never_overwrites_a_newer_window() {
        let home = tempfile::tempdir().unwrap();
        let open = || {
            let mut disk = Drafts::new(home.path());
            let mut draft = Draft::default();
            disk.bind("../../other".into(), &mut draft);
            (disk, draft.text)
        };
        let (mut first, _) = open();
        first.tick(&Context::default(), "");
        assert!(!first.folder.exists());
        first.edited();
        first.pending = Some(Instant::now() - INTERVAL);
        first.tick(&Context::default(), "first");
        let path = &first.current.as_ref().unwrap().path;
        assert_eq!(path.parent().unwrap(), first.folder);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(first.folder.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        }
        let (mut second, body) = open();
        assert_eq!(body, "first");
        second.flush("second");
        first.flush("");
        assert_eq!(first.warning, Some(CONFLICT));
        first.flush("third");
        assert_eq!(open().1, "second");
        second.flush("");
        assert_eq!(open().1, "");
    }

    #[test]
    fn text_draft_invalid_file_and_opt_out_preserve_disk_and_in_memory_text() {
        let home = tempfile::tempdir().unwrap();
        let mut disk = Drafts::new(home.path());
        let mut draft = Draft::default();
        disk.bind("id".into(), &mut draft);
        disk.flush("local");
        let path = disk.current.as_ref().unwrap().path.clone();
        let mut other = Drafts::new(home.path());
        disk.set_enabled(false).unwrap();
        other.bind("id".into(), &mut draft);
        assert!(draft.is_empty());
        assert!(!Drafts::new(home.path()).enabled);
        disk.set_enabled(true).unwrap();
        fs::write(&path, [0xff]).unwrap();
        draft.text = "typed".into();
        disk.bind("id".into(), &mut draft);
        assert_eq!(disk.warning, Some(UNAVAILABLE));
        disk.flush("keep");
        assert_eq!(draft.text, "typed");
        assert_eq!(fs::read(&path).unwrap(), [0xff]);
    }
}
