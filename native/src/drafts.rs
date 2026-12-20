//! One private text file per composer. A command, attachment or quote is never reconstructed or sent.
use super::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

const INTERVAL: Duration = Duration::from_millis(450);
const RETRY_MS: [u64; 5] = [40, 80, 160, 320, 640];
const BUSY: &str = "草稿正在写入，请稍后再试";
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const UNAVAILABLE: &str = "本机草稿不可用，请在退出前复制正文";
const CONFLICT: &str = "草稿有冲突";
const DISABLED: &str = "本机草稿已在其他窗口关闭";
const TOO_LARGE: &str = "正文超过 2 MB，未保存本机草稿";

#[path = "draft_copy.rs"]
mod copy;
#[path = "draft_review.rs"]
mod review;
#[path = "draft_shelf.rs"]
mod shelf;

fn draft_path(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{:x}.txt", Sha256::digest(key)))
}

pub(super) struct Held {
    pub draft: Draft,
    pub location: opening::Location,
    pub title: String,
    pub unsaved: bool,
}

struct Binding {
    key: String,
    path: PathBuf,
    // None blocks all implicit writes until the two versions have been compared.
    saved: Option<String>,
}

pub(super) struct Drafts {
    folder: PathBuf,
    current: Option<Binding>,
    // Choices stay in this window. A different draft restored from disk never inherits them.
    choices: std::collections::HashMap<String, ([u8; 32], models::Parked)>,
    pending: Option<Instant>,
    retries: usize,
    restored: bool,
    enabled: bool,
    warning: Option<&'static str>,
    review: Option<review::Review>,
    shelf: Option<shelf::Shelf>,
    copies: copy::Panel,
}

fn read(path: &Path) -> Result<String, &'static str> {
    match path.symlink_metadata() {
        Ok(m) if m.is_file() && m.len() <= MAX_BYTES => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        _ => return Err(UNAVAILABLE),
    }
    let file = open_private(path, MAX_BYTES)?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| UNAVAILABLE)?;
    (text.len() as u64 <= MAX_BYTES).then_some(text).ok_or(UNAVAILABLE)
}

// Recheck the open file too. A different window or sync client can replace it between stat and open.
fn open_private(path: &Path, limit: u64) -> Result<fs::File, &'static str> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|_| UNAVAILABLE)?;
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(UNAVAILABLE);
    }
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        return Err(UNAVAILABLE);
    }
    Ok(file)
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
    local_state::try_lock(&folder.join(".lock")).map_err(|error| match error.kind() {
        io::ErrorKind::WouldBlock => BUSY,
        _ => UNAVAILABLE,
    })
}

fn enabled(folder: &Path) -> Result<(), &'static str> {
    if folder.is_symlink() {
        return Err(UNAVAILABLE);
    }
    match folder.join("off").symlink_metadata() {
        Ok(_) => Err(DISABLED),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(UNAVAILABLE),
    }
}

// Recheck both the privacy preference and the exact version the user saw under the same lock as the write.
fn replace(folder: &Path, path: &Path, previous: &str, text: &str) -> Result<(), &'static str> {
    if text.len() as u64 > MAX_BYTES {
        return Err(TOO_LARGE);
    }
    let _guard = lock(folder)?;
    enabled(folder)?;
    if read(path)? != previous {
        return Err(CONFLICT);
    }
    if previous == text {
        return Ok(());
    }
    if text.is_empty() {
        fs::remove_file(path).map_err(|_| UNAVAILABLE)?;
    } else {
        let mut tmp = tempfile::NamedTempFile::new_in(folder).map_err(|_| UNAVAILABLE)?;
        tmp.write_all(text.as_bytes()).map_err(|_| UNAVAILABLE)?;
        tmp.persist(path).map_err(|_| UNAVAILABLE)?;
    }
    Ok(())
}

impl Drafts {
    pub(super) fn new(home: &Path) -> Self {
        let folder = home.join("native-drafts");
        Self {
            enabled: home.is_absolute() && enabled(&folder) != Err(DISABLED),
            folder,
            current: None,
            choices: Default::default(),
            pending: None,
            retries: 0,
            restored: false,
            warning: None,
            review: None,
            shelf: None,
            copies: Default::default(),
        }
    }

    fn bind(&mut self, key: String, draft: &mut Draft) {
        self.pending = None;
        self.restored = false;
        self.current = None;
        self.review = None;
        self.warning = None;
        if !self.enabled {
            return;
        }
        if let Err(reason) = enabled(&self.folder) {
            self.warning = Some(reason);
            return;
        }
        let path = draft_path(&self.folder, &key);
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
        }
        let conflict = draft.text != saved && !saved.is_empty();
        if conflict {
            self.warning = Some(CONFLICT);
        }
        self.current = Some(Binding {
            key,
            path,
            saved: (!conflict).then_some(saved),
        });
    }

    fn refresh(&mut self, text: &str) {
        if !self.enabled {
            return;
        }
        match enabled(&self.folder) {
            Err(DISABLED) => {
                self.enabled = false;
                self.shelf = None;
                self.current = None;
                self.review = None;
                self.warning = None;
                self.pending = None;
                return;
            }
            Err(reason) => {
                self.warning = Some(reason);
                return;
            }
            Ok(()) => {}
        }
        let Some(entry) = self.current.as_mut() else { return };
        if self.review.is_some() {
            return;
        }
        match read(&entry.path) {
            Ok(disk) if disk == text => {
                entry.saved = Some(disk);
                self.warning = None;
            }
            Ok(disk) if entry.saved.as_ref() != Some(&disk) => {
                entry.saved = None;
                self.warning = Some(CONFLICT);
            }
            Ok(_) => {}
            Err(reason) => self.warning = Some(reason),
        }
    }

    pub(super) fn edited(&mut self) {
        if self.current.is_some() {
            self.restored = false;
            if self.pending.is_none() {
                self.pending = Some(Instant::now() + INTERVAL);
                self.retries = 0;
            }
        }
    }

    pub(super) fn tick(&mut self, ctx: &Context, text: &str) {
        let Some(deadline) = self.pending else { return };
        let left = deadline.saturating_duration_since(Instant::now());
        if !left.is_zero() && (self.retries > 0 || ctx.input(|i| i.focused)) {
            ctx.request_repaint_after(left);
            return;
        }
        // Never block the UI on a different window. Re-enter the same compare-and-replace with the
        // current text after a short delay, even if the window no longer has keyboard focus.
        self.flush(text);
        if self.warning == Some(BUSY)
            && let Some(&ms) = RETRY_MS.get(self.retries)
        {
            let delay = Duration::from_millis(ms);
            self.pending = Some(Instant::now() + delay);
            self.retries += 1;
            self.warning = None;
            ctx.request_repaint_after(delay);
        }
    }

    fn write(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(entry) = self.current.as_mut() else {
            return Ok(());
        };
        let saved = entry.saved.as_deref().ok_or(CONFLICT)?;
        if saved == text {
            return Ok(());
        }
        match replace(&self.folder, &entry.path, saved, text) {
            Ok(()) => entry.saved = Some(text.into()),
            Err(error) => {
                if error == CONFLICT {
                    entry.saved = None;
                }
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn flush(&mut self, text: &str) {
        self.pending = None;
        if self.current.is_some() {
            self.warning = self.write(text).err();
        }
    }

    pub(super) fn unsaved(&self, text: &str) -> bool {
        !text.is_empty()
            && (self.warning.is_some()
                || !self
                    .current
                    .as_ref()
                    .is_some_and(|entry| entry.saved.as_deref() == Some(text)))
    }

    pub(super) fn flush_on_close(&mut self, text: &str) {
        self.flush(text);
        self.refresh(text);
    }

    pub(super) fn hint(&self, text: &str) -> Option<&'static str> {
        if let Some(warning) = self.warning {
            return Some(warning);
        }
        let entry = self.current.as_ref()?;
        if text.is_empty() || Some(text) != entry.saved.as_deref() {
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
            if let Err(e) = fs::remove_file(file)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(UNAVAILABLE);
            }
        } else if let Err(e) = fs::File::create_new(&file)
            && (e.kind() != io::ErrorKind::AlreadyExists || !file.is_file())
        {
            return Err(UNAVAILABLE);
        }
        self.enabled = on;
        Ok(())
    }
}

impl App {
    pub(super) fn refresh_draft(&mut self) {
        if self.pending.is_some() || self.loading || self.opening.is_some() {
            return;
        }
        if !self.local.enabled && self.local.folder.is_absolute() && enabled(&self.local.folder).is_ok() {
            self.local.enabled = true;
            self.restore_draft();
            self.local.edited();
        }
        self.local.refresh(&self.draft.text);
    }

    pub(super) fn restore_draft(&mut self) {
        let key = self.draft_key();
        if self.local.current.as_ref().is_some_and(|b| b.key == key) {
            return;
        }
        if self.draft.is_empty()
            && let Some(draft) = self.drafts.remove(&key)
        {
            self.draft = draft.draft;
        }
        let saved = self.local.choices.remove(&key);
        self.local.bind(key, &mut self.draft);
        if let Some((hash, parked)) = saved
            && !self.draft.is_empty()
            && hash == <[u8; 32]>::from(Sha256::digest(&self.draft.text))
        {
            self.models.restore(parked);
        }
    }

    pub(super) fn leave_draft(&mut self) {
        self.reset_draft_history();
        let draft = std::mem::take(&mut self.draft);
        self.local.flush(&draft.text);
        if !draft.is_empty()
            && let Some(parked) = self.models.selected()
        {
            let hash = Sha256::digest(&draft.text).into();
            self.local.choices.insert(self.draft_key(), (hash, parked));
        }
        if !draft.is_empty()
            && (self.local.warning.is_some()
                || self.local.current.is_none()
                || !draft.attachments.is_empty()
                || !draft.replies.is_empty())
        {
            let held = Held {
                location: self.location(),
                title: self.draft_title(),
                unsaved: self.local.unsaved(&draft.text),
                draft,
            };
            self.drafts.insert(self.draft_key(), held);
        }
        self.local.current = None;
        self.local.review = None;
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
            .on_hover_text("自动暂存只含正文。附件和引用需手动保存完整副本。关闭后停止读写，保留已存草稿和副本。")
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

    #[cfg(unix)]
    #[test]
    fn a_busy_autosave_retries_the_latest_text_and_rechecks_the_disk_and_opt_out() {
        let ctx = Context::default();
        for change in ["same", "other window", "disabled", "switch"] {
            let home = tempfile::tempdir().unwrap();
            let mut local = Drafts::new(home.path());
            local.bind("one".into(), &mut Draft::default());
            let path = draft_path(&local.folder, "one");
            let held = lock(&local.folder).unwrap();
            local.edited();
            local.pending = Some(Instant::now() - INTERVAL);
            local.tick(&ctx, "first");
            assert!(local.pending.is_some() && local.unsaved("first"));
            assert!(!path.exists());
            if change == "other window" {
                fs::write(&path, "theirs").unwrap();
            } else if change == "disabled" {
                fs::write(local.folder.join("off"), "").unwrap();
            } else if change == "switch" {
                local.bind("two".into(), &mut Draft::default());
            }
            drop(held);
            if let Some(start) = local.pending.as_mut() {
                *start -= Duration::from_secs(5);
            }
            local.tick(&ctx, "latest");
            assert!(local.pending.is_none());
            match change {
                "same" => assert_eq!(read(&path).unwrap(), "latest"),
                "other window" => {
                    assert_eq!(read(&path).unwrap(), "theirs");
                    assert_eq!(local.hint("latest"), Some(CONFLICT));
                }
                "disabled" => {
                    assert!(!path.exists());
                    assert_eq!(local.hint("latest"), Some(DISABLED));
                }
                _ => assert!(!path.exists() && !draft_path(&local.folder, "two").exists()),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_long_held_lock_does_not_keep_the_app_repainting_forever() {
        let ctx = Context::default();
        let home = tempfile::tempdir().unwrap();
        let mut local = Drafts::new(home.path());
        local.bind("one".into(), &mut Draft::default());
        let held = lock(&local.folder).unwrap();
        local.edited();
        let mut attempts = 0;
        while let Some(start) = local.pending.as_mut() {
            *start -= Duration::from_secs(5);
            local.tick(&ctx, "first");
            attempts += 1;
            assert!(attempts <= 8);
        }
        assert!(attempts > 1);
        assert!(local.unsaved("first"));
        assert!(local.hint("first").unwrap().contains("稍后再试"));
        drop(held);
        local.edited();
        local.pending = Some(Instant::now() - INTERVAL);
        local.tick(&ctx, "new");
        assert!(!local.unsaved("new"));
    }

    #[cfg(unix)]
    #[test]
    fn unsafe_draft_entries_block_reads_and_writes_even_during_a_conflict() {
        let home = tempfile::tempdir().unwrap();
        let mut local = Drafts::new(home.path());
        local.bind("project".into(), &mut Draft::default());
        local.flush("mine");
        let path = local.current.as_ref().unwrap().path.clone();
        let outside = home.path().join("unrelated.txt");
        fs::write(&outside, "unchanged").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        local.refresh("mine");
        assert_eq!(local.warning, Some(UNAVAILABLE));
        local.flush("new");
        assert_eq!(fs::read_to_string(&outside).unwrap(), "unchanged");
        fs::remove_file(&path).unwrap();
        fs::hard_link(&outside, &path).unwrap();
        assert_eq!(read(&path), Err(UNAVAILABLE));
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(home.path().join("missing"), local.folder.join("off")).unwrap();
        assert!(!Drafts::new(home.path()).enabled);
        local.flush("cannot store");
        assert!(!path.exists());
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
