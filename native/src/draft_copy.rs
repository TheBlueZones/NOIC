//! A manual local copy is distinct from the plain text autosave. Nothing here queues a message or writes a project.
use super::*;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

#[path = "draft_copy_ui.rs"]
mod ui;
pub(super) use ui::Panel;

const LIMIT: u64 = 64 * 1024 * 1024;
const DAMAGED: &str = "副本不完整或格式不支持，原内容未改变。";
const OVERSIZE: &str = "副本太大，请分开保存。";
const MODIFIED: &str = "副本已移除或变化，请刷新列表。";

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u8,
    title: String,
    target: String,
    // A file edit may only be reapplied to the same original version in an open editor.
    base: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    text: String,
    replies: Vec<(String, String)>,
    attachments: Vec<(String, Part)>,
}

#[derive(Serialize, Deserialize)]
enum Part {
    Text(String),
    Picture(String),
}

pub(super) struct Capture {
    header: Header,
    name: String,
    characters: usize,
    text: String,
    replies: Vec<(String, String)>,
    files: Vec<(String, Content)>,
}

pub(super) struct Item {
    pub(super) path: PathBuf,
    pub(super) title: String,
    pub(super) document: bool,
    pub(super) modified: SystemTime,
    ordinal: Option<usize>,
}

pub(super) struct Saved {
    pub(super) path: PathBuf,
    header: Header,
    pub(super) draft: Draft,
}

fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn valid_path(folder: &Path, path: &Path) -> bool {
    path.parent() == Some(folder)
        && path.extension().is_some_and(|ext| ext == "copy")
        && path.file_stem().and_then(|name| name.to_str()).is_some_and(hex)
}

fn title(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(100).collect()
}

fn check_size(text: &str, replies: &[(String, String)]) -> Result<()> {
    let n = replies.iter().map(|(q, a)| q.len() + a.len()).sum::<usize>();
    if text.len() as u64 > MAX_BYTES || replies.len() > 1024 || n > MAX_BYTES as usize {
        return Err(OVERSIZE);
    }
    Ok(())
}

fn valid_name(name: &str) -> bool {
    name.len() <= 1024 && !name.contains(['/', '\\']) && !name.contains(char::is_control)
}

// Only the copy worker may wait on other windows. The UI uses non-blocking draft locks.
fn worker_lock(folder: &Path) -> Result<fs::File> {
    for delay in RETRY_MS {
        match lock(folder) {
            Err(BUSY) => {
                std::thread::sleep(Duration::from_millis(delay));
                enabled(folder)?;
            }
            result => return result,
        }
    }
    lock(folder)
}

impl Capture {
    pub(super) fn message(key: &str, name: &str, draft: &Draft) -> Result<Self> {
        if draft.is_empty() {
            return Err("没有可保存的草稿。");
        }
        draft.check()?;
        check_size(&draft.text, &draft.replies)?;
        let mut files = Vec::new();
        for file in &draft.attachments {
            let Some(Ok(content)) = &file.result else {
                return Err(DAMAGED);
            };
            if !valid_name(&file.name) {
                return Err("附件名称不支持，请先重命名。");
            }
            files.push((file.name.clone(), content.clone()));
        }
        Ok(Self {
            name: String::new(),
            header: Header {
                version: 1,
                title: title(name),
                target: digest(key),
                base: None,
            },
            characters: draft.text.chars().count(),
            text: draft.text.clone(),
            replies: draft.replies.clone(),
            files,
        })
    }

    pub(super) fn document(path: &str, body: &str, base: &str) -> Result<Self> {
        check_size(body, &[])?;
        let name = Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or("文件");
        Ok(Self {
            name: String::new(),
            header: Header {
                version: 1,
                title: title(name),
                target: digest(path),
                base: Some(digest(base)),
            },
            characters: body.chars().count(),
            text: body.to_owned(),
            replies: vec![],
            files: vec![],
        })
    }

    pub(super) fn save(mut self, folder: &Path) -> Result<PathBuf> {
        enabled(folder)?;
        let name = title(self.name.trim());
        if !name.trim().is_empty() {
            self.header.title = name;
        }
        let mut bytes = serde_json::to_vec(&self.header).map_err(|_| UNAVAILABLE)?;
        bytes.push(b'\n');
        let attachments = self
            .files
            .into_iter()
            .map(|(name, data)| {
                let part = match data {
                    Content::Image(photo) => Part::Picture(STANDARD.encode(&photo.bytes)),
                    Content::Text(text) => Part::Text(text.to_string()),
                };
                (name, part)
            })
            .collect();
        let body = Body {
            text: self.text,
            replies: self.replies,
            attachments,
        };
        serde_json::to_writer(&mut bytes, &body).map_err(|_| UNAVAILABLE)?;
        if bytes.len() as u64 > LIMIT {
            return Err(OVERSIZE);
        }
        let path = folder.join(format!("{}.copy", digest(&bytes)));
        let _guard = worker_lock(folder)?;
        enabled(folder)?;
        if path.symlink_metadata().is_ok() {
            // Saving twice can reuse a byte-identical copy. Never replace an unexpected entry.
            verified(folder, &path)?;
        } else {
            let mut temp = tempfile::NamedTempFile::new_in(folder).map_err(|_| UNAVAILABLE)?;
            temp.write_all(&bytes).map_err(|_| UNAVAILABLE)?;
            temp.as_file().sync_all().map_err(|_| UNAVAILABLE)?;
            temp.persist_noclobber(&path).map_err(|_| UNAVAILABLE)?;
        }
        Ok(path)
    }
}

fn header(bytes: &[u8]) -> Result<(Header, usize)> {
    let stop = bytes.iter().take(2048).position(|b| *b == b'\n').ok_or(DAMAGED)?;
    let info: Header = serde_json::from_slice(&bytes[..stop]).map_err(|_| DAMAGED)?;
    if info.version != 1
        || title(&info.title) != info.title
        || !hex(&info.target)
        || info.base.as_deref().is_some_and(|s| !hex(s))
    {
        return Err(DAMAGED);
    }
    Ok((info, stop + 1))
}

pub(super) fn list(folder: &Path) -> Result<Vec<Item>> {
    enabled(folder)?;
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(UNAVAILABLE),
    };
    let mut items = Vec::new();
    for entry in files {
        let path = entry.map_err(|_| UNAVAILABLE)?.path();
        if !valid_path(folder, &path) {
            continue;
        }
        // Listing reads only a short title. Photos and the message remain on disk until an explicit selection.
        let Ok(file) = open_private(&path, LIMIT) else { continue };
        let modified = file
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let mut bytes = Vec::new();
        file.take(2048).read_to_end(&mut bytes).map_err(|_| UNAVAILABLE)?;
        let Ok((info, _)) = header(&bytes) else { continue };
        items.push(Item {
            path,
            title: info.title,
            modified,
            document: info.base.is_some(),
            ordinal: None,
        });
    }
    enabled(folder)?;
    items.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    // Several windows can save under the same name in the same minute. Number those rows in creation order.
    let mut groups = std::collections::HashMap::new();
    for (i, item) in items.iter().enumerate() {
        groups
            .entry((item.document, item.title.as_str()))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let duplicates: Vec<_> = groups.into_values().filter(|group| group.len() > 1).collect();
    for group in duplicates {
        for (n, index) in group.into_iter().rev().enumerate() {
            items[index].ordinal = Some(n + 1);
        }
    }
    Ok(items)
}

fn verified(folder: &Path, path: &Path) -> Result<Vec<u8>> {
    enabled(folder)?;
    if !valid_path(folder, path) {
        return Err(MODIFIED);
    }
    let file = open_private(path, LIMIT).map_err(|_| MODIFIED)?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 > LIMIT || path.file_stem().and_then(|n| n.to_str()) != Some(&digest(&bytes)) {
        return Err(MODIFIED);
    }
    Ok(bytes)
}

pub(super) fn load(folder: &Path, path: &Path, ctx: &Context) -> Result<Saved> {
    let bytes = verified(folder, path)?;
    let (header, start) = header(&bytes)?;
    let body: Body = serde_json::from_slice(&bytes[start..]).map_err(|_| DAMAGED)?;
    drop(bytes);
    check_size(&body.text, &body.replies)?;
    if body.attachments.len() > attachments::MAX_ITEMS
        || (header.base.is_some() && (!body.attachments.is_empty() || !body.replies.is_empty()))
    {
        return Err(DAMAGED);
    }
    let mut files = Vec::new();
    let mut pictures = 0;
    for (name, part) in body.attachments {
        if !valid_name(&name) {
            return Err(DAMAGED);
        }
        let content = match part {
            Part::Text(text) => Content::Text(text.into()),
            Part::Picture(encoded) => {
                pictures += 1;
                let data = STANDARD.decode(encoded).map_err(|_| DAMAGED)?;
                if pictures > attachments::MAX_IMAGES || data.len() > attachments::MAX_OUTPUT {
                    return Err(OVERSIZE);
                }
                let fmt = image::guess_format(&data).map_err(|_| DAMAGED)?;
                Content::Image(attachments::picture(ctx, data, fmt, attachments::MAX_OUTPUT)?)
            }
        };
        files.push(Attachment::prepared(name, content));
    }
    let draft = Draft {
        text: body.text,
        attachments: files,
        replies: body.replies,
    };
    draft.check()?;
    if draft.is_empty() && header.base.is_none() {
        return Err(DAMAGED);
    }
    enabled(folder)?;
    Ok(Saved {
        path: path.to_owned(),
        header,
        draft,
    })
}

pub(super) fn remove(folder: &Path, path: &Path) -> Result<()> {
    let _guard = worker_lock(folder)?;
    let bytes = verified(folder, path)?;
    header(&bytes)?;
    fs::remove_file(path).map_err(|_| UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(ctx: &Context) -> Draft {
        let loader = Loader::new(ctx);
        let mut file = loader.submit(Input::Text("一段没有公开的内容".into()), 100);
        file.name = "项目说明.md".into();
        let mut data = io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(13, 11)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        let picture = attachments::picture(ctx, data.into_inner(), image::ImageFormat::Png, 10000).unwrap();
        Draft {
            text: "明天继续".into(),
            attachments: vec![file, Attachment::from_photo(picture)],
            replies: vec![
                ("原先的结论".into(), "请核对".into()),
                ("尚未回答".into(), String::new()),
            ],
        }
    }

    #[test]
    fn copy_preserves_ready_data_and_quotes_without_polluting_the_autosave_or_reopening_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("native-drafts");
        let ctx = Context::default();
        let original = draft(&ctx);
        let capture = Capture::message("session", "测试会话", &original).unwrap();
        let path = capture.save(&folder).unwrap();
        let listing = list(&folder).unwrap();
        assert_eq!(listing.len(), 1);
        assert_eq!(listing[0].title, "测试会话");
        assert_eq!(path, listing[0].path);
        assert_eq!(
            Capture::message("session", "测试会话", &original)
                .unwrap()
                .save(&folder)
                .unwrap(),
            path
        );
        assert!(!draft_path(&folder, "session").exists());
        let saved = load(&folder, &path, &ctx).unwrap();
        assert_eq!(saved.draft.text, original.text);
        assert_eq!(saved.draft.replies, original.replies);
        assert_eq!(saved.draft.attachments[0].name, "项目说明.md");
        assert!(matches!(saved.draft.attachments[0].result.as_ref().unwrap(),
            Ok(Content::Text(t)) if t.as_ref() == "一段没有公开的内容"));
        assert_eq!(
            saved.draft.images().next().unwrap().bytes,
            original.images().next().unwrap().bytes
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
            assert_eq!(folder.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        remove(&folder, &path).unwrap();
        assert!(!path.exists() && list(&folder).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_confirmed_copy_can_outlast_a_brief_lock_but_yields_to_an_opt_out() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("native-drafts");
        let capture = || Capture::document("note.txt", "private draft", "initial").unwrap();
        for disabled in [false, true] {
            let held = lock(&folder).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let destination = folder.clone();
            let worker = std::thread::spawn(move || tx.send(capture().save(&destination)).unwrap());
            assert!(matches!(
                rx.recv_timeout(Duration::from_millis(45)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ));
            if disabled {
                fs::write(folder.join("off"), "").unwrap();
            }
            drop(held);
            let saved = rx.recv_timeout(Duration::from_secs(3)).unwrap();
            worker.join().unwrap();
            if disabled {
                assert_eq!(saved, Err(DISABLED));
                assert!(
                    !fs::read_dir(&folder)
                        .unwrap()
                        .flatten()
                        .any(|item| valid_path(&folder, &item.path()))
                );
            } else {
                let path = saved.unwrap();
                assert!(path.exists());
                remove(&folder, &path).unwrap();
            }
        }
    }

    #[test]
    fn copy_rechecks_permission_and_file_identity_for_every_read_write_and_removal() {
        let root = tempfile::tempdir().unwrap();
        let mut local = Drafts::new(root.path());
        let ctx = Context::default();
        let make = || Capture::message("chat", "Title", &draft(&ctx)).unwrap();
        let path = make().save(&local.folder).unwrap();
        local.set_enabled(false).unwrap();
        assert!(list(&local.folder).is_err());
        assert!(make().save(&local.folder).is_err());
        assert!(load(&local.folder, &path, &ctx).is_err());
        assert!(remove(&local.folder, &path).is_err());
        local.set_enabled(true).unwrap();
        let mut changed = fs::read(&path).unwrap();
        changed.push(b' ');
        fs::write(&path, &changed).unwrap();
        assert!(make().save(&local.folder).is_err());
        assert!(load(&local.folder, &path, &ctx).is_err() && remove(&local.folder, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), changed);
        assert!(remove(&local.folder, &local.folder.join(".lock")).is_err());
        fs::remove_file(&path).unwrap();
        let other = root.path().join("unrelated");
        fs::write(&other, &changed).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, &path).unwrap();
            assert!(load(&local.folder, &path, &ctx).is_err());
            assert!(remove(&local.folder, &path).is_err() && make().save(&local.folder).is_err());
            fs::remove_file(&path).unwrap();
            fs::hard_link(&other, &path).unwrap();
            assert!(load(&local.folder, &path, &ctx).is_err() && remove(&local.folder, &path).is_err());
        }
        assert_eq!(fs::read(&other).unwrap(), changed);
    }

    #[test]
    fn copy_fails_closed_on_unready_attachments_oversize_or_untrusted_inputs() {
        let ctx = Context::default();
        let mut item = draft(&ctx);
        item.attachments[0].result = None;
        assert!(Capture::message("chat", "测试", &item).is_err());
        item.attachments[0].result = Some(Err("无法读取"));
        assert!(Capture::message("chat", "测试", &item).is_err());
        item.attachments.clear();
        item.text = "x".repeat(MAX_BYTES as usize + 1);
        assert!(Capture::message("chat", "测试", &item).is_err());
        item.text.clear();
        assert!(Capture::message("chat", "测试", &item).is_ok());
        item.replies.clear();
        assert!(Capture::message("chat", "测试", &item).is_err());
    }
}
