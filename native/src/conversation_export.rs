//! Save only the conversation selected when the native save panel was opened.
use super::Api;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub enum Format {
    Html,
    Markdown,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Markdown => "md",
        }
    }

    pub fn name(self, title: &str) -> String {
        let mut stem = String::new();
        for ch in title.chars() {
            if ch.is_control()
                || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' |
                    '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                continue;
            }
            if ch.is_whitespace() || ch == '.' {
                if !stem.ends_with('-') {
                    stem.push('-');
                }
            } else {
                stem.push(ch);
            }
            if stem.len() >= 196 || stem.chars().count() >= 80 {
                break;
            }
        }
        let stem = stem.trim_matches(['-', '_']);
        let name = if stem.is_empty() { "会话" } else { stem };
        format!("noic-{name}.{}", self.extension())
    }
}

#[derive(PartialEq, Eq)]
struct Revision {
    bytes: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn revision(path: &Path) -> Result<Option<Revision>, String> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let data = match path.symlink_metadata() {
        Ok(data) if data.is_file() => data,
        Ok(_) => return Err("请选择普通文件，不能替换链接或目录。".into()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法读取目标文件信息，请选择其他位置。".into()),
    };
    Ok(Some(Revision {
        bytes: data.len(),
        modified: data.modified().map_err(|_| "无法核对目标文件的修改时间。")?,
        #[cfg(unix)]
        identity: (data.dev(), data.ino(), data.ctime(), data.ctime_nsec()),
    }))
}

pub struct Export {
    session: String,
    path: PathBuf,
    format: Format,
    original: Option<Revision>,
}

impl Export {
    pub fn new(session: &str, mut path: PathBuf, format: Format) -> Result<Self, String> {
        if !path.is_absolute() || path.file_name().is_none() || path.is_dir() {
            return Err("请选择文件名和保存位置。".into());
        }
        let append_extension = path.extension().is_none();
        if append_extension {
            path.set_extension(format.extension());
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
        {
            return Err(format!("请使用 .{} 扩展名。", format.extension()));
        }
        let original = revision(&path)?;
        if append_extension && original.is_some() {
            return Err("补全扩展名后文件已存在，请核对完整文件名后再保存。".into());
        }
        Ok(Self {
            session: session.to_owned(),
            path,
            format,
            original,
        })
    }

    pub fn save(&self, api: &Api, session: Option<&str>) -> Result<PathBuf, String> {
        if session != Some(self.session.as_str()) {
            return Err("当前会话已变化，请重新选择要导出的会话。".into());
        }
        let response = api
            .client
            .get(format!("{}/api/sessions/{}/export", api.origin, self.session))
            .query(&[("format", self.format.extension()), ("lang", "zh")])
            .bearer_auth(&api.bearer)
            .timeout(Duration::from_secs(120))
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|_| "无法导出该会话，请检查本机服务后重试。")?;
        let expected = match self.format {
            Format::Html => "text/html",
            Format::Markdown => "text/markdown",
        };
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if mime != Some(expected) {
            return Err("本地服务未返回所选格式，文件未写入。".into());
        }
        let length = response.content_length();
        self.write(response, length)
    }

    fn write(&self, mut data: impl Read, expected: Option<u64>) -> Result<PathBuf, String> {
        let failed = "会话未能完整保存，请检查目录权限和磁盘空间。";
        let changed = "目标文件在导出时发生变化，未覆盖。请另存为新文件。";
        let mut file = tempfile::NamedTempFile::new_in(self.path.parent().ok_or(failed)?).map_err(|_| failed)?;
        let size = io::copy(&mut data, &mut file).map_err(|_| failed)?;
        if size == 0 || expected.is_some_and(|len| size != len) {
            return Err("接收的会话不完整，文件未写入。".into());
        }
        file.as_file().sync_all().map_err(|_| failed)?;
        // The system save panel confirms replacements. A later edit or a newly created file was not confirmed.
        if revision(&self.path)? != self.original {
            return Err(changed.into());
        }
        if self.original.is_none() {
            file.persist_noclobber(&self.path).map_err(|_| failed)?;
        } else {
            file.persist(&self.path).map_err(|_| failed)?;
        }
        Ok(self.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn export_titles_fit_a_single_file_component_without_splitting_unicode() {
        assert_eq!(Format::Html.name(" 风速 // 西港 \n 记录 "), "noic-风速-西港-记录.html");
        assert_eq!(Format::Markdown.name("..."), "noic-会话.md");
        let large = Format::Html.name(&format!("../\u{202E}key\\dir: {}", "🔍".repeat(300)));
        assert!(large.len() <= 220 && large.ends_with(".html"));
        assert!(!large.contains(['/', '\\', '\u{202E}', ':']));
        assert_eq!(Path::new(&large).components().count(), 1);
    }

    #[test]
    fn missing_extension_is_completed_but_a_different_format_is_never_disguised() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("摘要");
        let file = Export::new("chat", path.clone(), Format::Markdown).unwrap();
        assert_eq!(file.path, dir.path().join("摘要.md"));
        fs::write(&file.path, "not confirmed").unwrap();
        assert!(Export::new("chat", path.clone(), Format::Markdown).is_err());
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "not confirmed");
        assert!(Export::new("chat", path.with_extension("sh"), Format::Html).is_err());
        assert!(Export::new("chat", path.with_extension("HTML"), Format::Html).is_ok());
        assert!(Export::new("chat", dir.path().to_path_buf(), Format::Html).is_err());
    }

    #[test]
    fn a_partial_download_or_intervening_edit_preserves_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.html");
        fs::write(&path, "original").unwrap();
        let request = Export::new("chat", path.clone(), Format::Html).unwrap();
        assert!(request.write(&b"partial"[..], Some(91)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        fs::write(&path, "different").unwrap();
        assert!(request.write(&b"full"[..], Some(4)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "different");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let confirmed = Export::new("chat", path.clone(), Format::Html).unwrap();
        assert_eq!(confirmed.write(&b"full"[..], Some(4)).unwrap(), path);
        assert_eq!(fs::read_to_string(&path).unwrap(), "full");
    }

    #[test]
    fn save_as_never_replaces_a_new_file_and_writes_no_placeholder_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.md");
        let file = Export::new("chat", path.clone(), Format::Markdown).unwrap();
        assert!(file.write(io::empty(), None).is_err());
        assert!(!path.exists());
        fs::write(&path, "other window").unwrap();
        assert!(file.write(&b"new"[..], Some(3)).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "other window");
    }

    #[cfg(unix)]
    #[test]
    fn export_does_not_follow_a_link_over_another_document() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("saved.html");
        let target = dir.path().join("other");
        fs::write(&target, "private").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(Export::new("chat", link, Format::Html).is_err());
        assert_eq!(fs::read_to_string(target).unwrap(), "private");
    }
}
