use crate::resources;
use reqwest::blocking::{Client, Response};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[path = "conversation_export.rs"]
pub mod export;

pub type Reply = Result<Value, String>;

pub fn valid_session_id(id: &str) -> bool {
    !matches!(id, "" | "." | "..") && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn service_error(data: &Value) -> String {
    match data["code"].as_str() {
        Some("session_changed") => "会话有更新，请重新核对后再移到废纸篓。".into(),
        Some("trash_collision") => "废纸篓已有相同编号。为保留草稿，当前会话已保留，可以先归档。".into(),
        Some("trash_changed") => "这条记录已被其他窗口改动，请刷新废纸篓。".into(),
        Some("connection_changed") => "默认连接已更改，消息未发送。请检查当前连接。".into(),
        Some("git_push_pending") => {
            let revision = data["revision"].as_str().unwrap_or("HEAD");
            format!("提交 {revision} 已保存在本地。推送结果未确认，请先刷新 Git，再视情况重试推送。")
        }
        Some("git_pr_pending") => "分支已推送。请先在远端确认是否已有 PR，再决定是否重试。".into(),
        _ => data["error"].as_str().unwrap_or("本地请求未成功").into(),
    }
}

pub fn core_command() -> Command {
    let mut cmd = Command::new(resources().join("core/noic"));
    if let Some(home) = std::env::var_os("HOME") {
        cmd.current_dir(home);
    }
    cmd
}

// Users who install just the app have no CLI in PATH. Copy one line they can inspect before running it.
fn shell_line(program: &Path, profile: Option<&Path>, session: Option<&str>) -> Option<String> {
    fn quoted(path: &Path) -> Option<String> {
        let value = path.to_str()?;
        if !path.is_absolute() || value.chars().any(char::is_control) {
            return None;
        }
        Some(format!("'{}'", value.replace('\'', "'\\''")))
    }
    let mut line = String::new();
    if let Some(folder) = profile {
        line = format!("NOIC_HOME={} ", quoted(folder)?);
    }
    line.push_str(&quoted(program)?);
    match session {
        Some(id) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) => {
            line.push_str(&format!(" --live --resume {id}"));
        }
        Some(_) => return None,
        None => line.push_str(" login"),
    }
    Some(line)
}

pub fn cli_line(session: Option<&str>) -> Option<String> {
    let cmd = core_command();
    let profile = std::env::var_os("NOIC_HOME")
        .filter(|s| !s.is_empty())
        .map(|s| cmd.get_current_dir().unwrap_or(Path::new("")).join(s));
    shell_line(Path::new(cmd.get_program()), profile.as_deref(), session)
}

#[derive(Clone)]
pub struct Api {
    client: Client,
    port: u16,
    origin: String,
    bearer: String,
    pub retained: bool,
}

impl Api {
    pub fn start(mut cli: Command) -> Result<Self, String> {
        // The launcher's stdout contains a credential. Don't inherit, print, or include it in errors.
        let output = cli
            .args(["web", "--background"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "无法启动随包的 Python 核心，请检查安装")?;
        if !output.status.success() {
            return Err("本地会话服务未能启动，请重试".into());
        }
        let data: Value = serde_json::from_slice(&output.stdout).map_err(|_| "无法识别本地服务")?;
        let mut api = Self::from_address(data["url"].as_str().unwrap_or_default())?;
        api.retained = data["stale"] == true;
        Ok(api)
    }

    pub(crate) fn from_address(address: &str) -> Result<Self, String> {
        let bad = "仅允许连接由本机核心启动的回环地址";
        let (origin, bearer) = address.split_once("/?token=").ok_or(bad)?;
        let port = origin
            .strip_prefix("http://127.0.0.1:")
            .ok_or(bad)?
            .parse::<u16>()
            .map_err(|_| bad)?;
        if port == 0
            || bearer.is_empty()
            || !bearer.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err(bad.into());
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(4))
            .timeout(None)
            .build()
            .map_err(|_| "无法初始化本地连接")?;
        Ok(Self {
            client,
            port,
            origin: format!("http://127.0.0.1:{port}"),
            bearer: bearer.to_string(),
            retained: false,
        })
    }

    fn reply(&self, req: reqwest::blocking::RequestBuilder, seconds: u64) -> Reply {
        let resp = req
            .bearer_auth(&self.bearer)
            .timeout(Duration::from_secs(seconds))
            .send()
            .map_err(|_| "本地服务连接中断")?;
        let status = resp.status();
        let data = resp.json::<Value>().map_err(|_| "本地服务返回格式错误")?;
        if !status.is_success() {
            return Err(service_error(&data));
        }
        Ok(data)
    }

    pub fn get(&self, path: &str) -> Reply {
        self.query(path, &[])
    }
    pub fn query(&self, path: &str, query: &[(&str, &str)]) -> Reply {
        self.reply(self.client.get(format!("{}/api/{path}", self.origin)).query(query), 40)
    }
    pub fn post(&self, path: &str, body: &Value) -> Reply {
        self.reply(
            self.client
                .post(format!("{}/api/{path}", self.origin))
                .header("Origin", &self.origin)
                .json(body),
            // A check can include one sign-in refresh before the model call.
            match path {
                "workbench/git" => 300,
                "login/check" => 120,
                _ => 40,
            },
        )
    }

    #[cfg(test)]
    pub fn archived(&self, project: Option<&str>) -> Reply {
        let scope = project.map_or(("no_project", "1"), |path| ("path", path));
        self.query("archived", &[scope])
    }

    /// Read an explicitly selected project asset through the service's scoped file route.
    pub fn project_asset(&self, id: &str, path: &str, limit: usize) -> Result<Vec<u8>, String> {
        let error = "无法读取项目文件，请刷新后重试";
        let mut bytes = Vec::new();
        // The linked-file API accepts URL-escaped Markdown destinations in addition to the
        // query string unescaping. A literal percent sign in a filename must survive both.
        self.client
            .get(format!("{}/api/sessions/{id}/download", self.origin))
            .query(&[("path", path.replace('%', "%25"))])
            .bearer_auth(&self.bearer)
            .timeout(Duration::from_secs(25))
            .send()
            .and_then(Response::error_for_status)
            .map_err(|_| error)?
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| error)?;
        if bytes.len() > limit {
            return Err("文件过大，请使用系统应用查看".into());
        }
        Ok(bytes)
    }

    pub fn picture(&self, id: &str, name: &str) -> Result<Vec<u8>, &'static str> {
        self.read_picture(id, "images", name)
    }

    pub fn queued_picture(&self, id: &str, name: &str) -> Result<Vec<u8>, &'static str> {
        self.read_picture(id, "queued-images", name)
            .map_err(|_| "无法读取排队图片，已取消撤回")
    }

    fn read_picture(&self, id: &str, source: &str, name: &str) -> Result<Vec<u8>, &'static str> {
        const ERROR: &str = "历史图片不可用";
        let (index, ext) = name.split_once('.').ok_or(ERROR)?;
        if !(4..=12).contains(&index.len())
            || index == "0000"
            || (index.len() > 4 && index.starts_with('0'))
            || !index.bytes().all(|b| b.is_ascii_digit())
            || !matches!(ext, "png" | "jpg" | "webp" | "gif")
        {
            return Err(ERROR);
        }
        let mut bytes = Vec::new();
        self.client
            .get(format!("{}/api/sessions/{id}/{source}/{name}", self.origin))
            .bearer_auth(&self.bearer)
            .timeout(Duration::from_secs(8))
            .send()
            .and_then(Response::error_for_status)
            .map_err(|_| ERROR)?
            .take(crate::attachments::MAX_INPUT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ERROR)?;
        Ok(bytes)
    }

    pub fn snapshot(&self, id: &str) -> Reply {
        let data = self.get(&format!("sessions/{id}"))?;
        if data["state"]["id"].as_str() != Some(id) || data["seq"].as_u64().is_none() {
            return Err("会话信息已变化，请刷新后重新打开".into());
        }
        Ok(data)
    }

    pub fn events(&self, id: &str) -> Result<(Events, EventAbort), String> {
        self.open_events(id, None)?
            .ok_or_else(|| "会话不存在或已被删除。".into())
    }

    pub fn open_events(&self, id: &str, after: Option<u64>) -> Result<Option<(Events, EventAbort)>, String> {
        if !valid_session_id(id) {
            return Err("无效的会话标识".into());
        }
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let mut stream =
            TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|_| "无法连接实时会话")?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
        let cursor = after.map(|seq| format!("Last-Event-ID: {seq}\r\n")).unwrap_or_default();
        let request = format!(
            "GET /api/sessions/{id}/events HTTP/1.1\r\n\
             Host: 127.0.0.1:{}\r\n\
             Authorization: Bearer {}\r\n\
             {cursor}Accept: text/event-stream\r\n\
             Connection: close\r\n\r\n",
            self.port, self.bearer
        );
        stream.write_all(request.as_bytes()).map_err(|_| "无法连接实时会话")?;
        let abort = EventAbort(stream.try_clone().map_err(|_| "无法连接实时会话")?);
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|_| "无法连接实时会话")?;
        let mut status = line.split_ascii_whitespace();
        match (status.next(), status.next()) {
            (Some("HTTP/1.1" | "HTTP/1.0"), Some("200")) => {}
            (Some("HTTP/1.1" | "HTTP/1.0"), Some("404")) => return Ok(None),
            _ => return Err("无法连接实时会话".into()),
        }
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or_default() == 0 {
                return Err("无法连接实时会话".into());
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
        }
        let mut events = Events {
            reader,
            resumed: false,
            head: 0,
        };
        let hello = events.next()?;
        if hello["type"] != "hello" || hello["state"]["id"].as_str().is_some_and(|session| session != id) {
            return Err("未收到会话确认".to_string());
        }
        events.resumed = hello["resumed"] == true;
        events.head = hello["seq"].as_u64().unwrap_or_default();
        // The core sends a heartbeat every 15 seconds. A silent half-open socket must not freeze the page forever.
        let _ = events.reader.get_ref().set_read_timeout(Some(Duration::from_secs(45)));
        Ok(Some((events, abort)))
    }
}

pub struct EventAbort(TcpStream);
impl EventAbort {
    pub fn abort(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

pub struct Events {
    reader: BufReader<TcpStream>,
    pub resumed: bool,
    pub head: u64,
}
impl Events {
    // The service sends one JSON value per data line, with comment heartbeats between turns.
    pub fn next(&mut self) -> Reply {
        let mut line = String::new();
        loop {
            line.clear();
            if self.reader.read_line(&mut line).unwrap_or_default() == 0 {
                return Err("会话连接已关闭".into());
            }
            if line.starts_with(':') {
                return Ok(Value::Null);
            }
            if let Some(data) = line.strip_prefix("data: ") {
                return serde_json::from_str(data).map_err(|_| "无法读取会话事件".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_partial_git_action_identifies_the_completed_part_before_suggesting_a_retry() {
        let saved = service_error(&json!({"code":"git_push_pending", "revision":"aef1234"}));
        assert!(saved.contains("aef1234") && saved.contains("已保存在本地") && saved.contains("重试推送"));
        let published = service_error(&json!({"code":"git_pr_pending"}));
        assert!(published.contains("已推送") && published.contains("PR"));
        assert_eq!(service_error(&json!({"error":"Branch is busy."})), "Branch is busy.");
    }

    #[test]
    fn local_origin_only() {
        for address in [
            "http://elsewhere:5050/",
            "https://127.0.0.1:1234/",
            "http://127.0.0.1:44/elsewhere",
            "file:///tmp/nothing",
            "http://127.0.0.1/",
        ] {
            assert!(Api::from_address(address).is_err());
        }
        assert!(Api::from_address("http://127.0.0.1:4000/").is_err());
    }

    #[test]
    fn copied_cli_commands_preserve_spaces_and_cannot_inject_another_command() {
        let core = Path::new("/Applications/No ic's.app/Contents/Resources/core/noic");
        let dir = Path::new("/tmp/测试 $(date)");
        let line = shell_line(core, Some(dir), None).unwrap();
        assert_eq!(
            line,
            "NOIC_HOME='/tmp/测试 $(date)' '/Applications/No ic'\\''s.app/Contents/Resources/core/noic' login"
        );
        let live = shell_line(core, None, Some("s_1-x")).unwrap();
        assert!(live.starts_with("'/Applications/") && live.ends_with(" --live --resume s_1-x"));
        for bad in ["", "a;exit", "a\nx", "$(date)"] {
            assert!(shell_line(core, None, Some(bad)).is_none());
        }
        assert!(shell_line(core, Some(Path::new("/tmp/new\nline")), None).is_none());
        assert!(shell_line(Path::new("./core/noic"), None, None).is_none());
    }

    #[test]
    fn event_abort_immediately_unblocks_idle_sse_stream() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = conn.read(&mut req);
            conn.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                  data: {\"type\":\"hello\",\"seq\":1}\n\n",
            )
            .unwrap();
            // Keep the server side open far longer than our abort deadline.
            let mut hold = [0u8; 16];
            let _ = conn.read(&mut hold);
        });
        let api = Api::from_address(&format!("http://127.0.0.1:{port}/?token=test_tok")).unwrap();
        let (mut events, abort) = api.events("sess-1").unwrap();
        let reader = std::thread::spawn(move || events.next());
        std::thread::sleep(Duration::from_millis(40));
        let started = std::time::Instant::now();
        abort.abort();
        assert!(reader.join().unwrap().is_err());
        assert!(started.elapsed() < Duration::from_secs(1), "SSE abort stalled");
        server.join().unwrap();
    }

    #[test]
    #[ignore = "requires the packaged Python service and bash, never a model"]
    fn upgrades_reuse_the_running_service_until_a_local_command_has_finished() {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let launch = |build| {
            let mut cmd = core_command();
            cmd.env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", home.path())
                .env("NOIC_HOME", home.path())
                .env("NOIC_WEB_IDLE_S", "10")
                .env("NOIC_WEB_BUILD", build)
                .current_dir(&project);
            Api::start(cmd).unwrap()
        };
        let original = launch("first");
        assert!(!original.retained);
        original.post("trust", &json!({"cwd":project,"trusted":true})).unwrap();
        let created = original.post("sessions", &json!({"cwd":project})).unwrap();
        let id = created["id"].as_str().unwrap();
        let path = format!("sessions/{id}/shell");
        let running = original.clone();
        let command = std::thread::spawn(move || {
            let command = "touch ready; for i in {1..200}; do test -f done && exit 0; sleep 0.1; done; exit 1";
            running.post(&path, &json!({"command":command,"share":false}))
        });
        let started = std::time::Instant::now();
        while !project.join("ready").exists() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(25));
        }
        let kept = launch("second");
        assert!(kept.retained);
        assert_eq!(kept.get("ping").unwrap()["build"], "first");
        assert!(kept.post("shutdown", &json!({})).is_err());
        std::fs::write(project.join("done"), b"").unwrap();
        assert_eq!(command.join().unwrap().unwrap()["rc"], 0);
        let switched = launch("second");
        assert!(!switched.retained);
        assert_eq!(switched.get("ping").unwrap()["build"], "second");
        assert_eq!(switched.snapshot(id).unwrap()["state"]["id"], id);
        switched.post("shutdown", &json!({})).unwrap();
    }

    #[test]
    #[ignore = "uses the packaged Python service with a temporary home, never a model"]
    fn real_local_service() {
        let home = tempfile::tempdir().unwrap();
        let mut cmd = core_command();
        cmd.env("NOIC_HOME", home.path())
            .env("NOIC_WEB_IDLE_S", "3")
            .current_dir(home.path());
        let api = Api::start(cmd).unwrap();
        assert!(api.get("state?no_project=1").unwrap()["projects"].is_array());
        let missing = api.events("missing-session").err().unwrap();
        assert_eq!(missing, "会话不存在或已被删除。");
        let created = api.post("sessions", &json!({"no_project":true})).unwrap();
        let id = created["id"].as_str().unwrap();
        let path = format!("sessions/{id}");
        let snapshot = api.snapshot(id).unwrap();
        assert!(snapshot["history"].is_array());
        let pictures = home.path().join("sessions").join(id).join("images");
        std::fs::create_dir_all(&pictures).unwrap();
        std::fs::write(pictures.join("10000.png"), b"numbered picture").unwrap();
        assert_eq!(api.picture(id, "10000.png").unwrap(), b"numbered picture");
        assert!(api.picture(id, "non-picture.png").is_err());
        let (mut stream, _abort) = api.events(id).unwrap();
        api.post(&format!("{path}/title"), &json!({"title":"本地工作区"}))
            .unwrap();
        let title = stream.next().unwrap();
        assert_eq!(title["type"], "title");
        drop(stream);
        let (mut resumed, _) = api.open_events(id, snapshot["seq"].as_u64()).unwrap().unwrap();
        assert!(resumed.resumed);
        assert_eq!(resumed.next().unwrap(), title);
        drop(resumed);
        assert_eq!(api.get(&path).unwrap()["state"]["title"], "本地工作区");
        use export::{Export, Format};
        for (kind, marker) in [(Format::Html, "<!doctype html>"), (Format::Markdown, "# 本地工作区")] {
            let name = home.path().join(kind.name("本地工作区"));
            let request = Export::new(id, name.clone(), kind).unwrap();
            assert!(request.save(&api, Some("other-session")).is_err());
            assert!(!name.exists());
            assert_eq!(request.save(&api, Some(id)).unwrap(), name);
            let body = std::fs::read_to_string(name).unwrap();
            assert!(body.starts_with(marker) && body.contains("本地工作区") && body.contains("NOIC"));
            assert!(!body.contains("Freehand"));
            if matches!(kind, Format::Html) {
                assert!(body.contains("返回顶部") && body.contains("Content-Security-Policy"));
            }
        }
        assert!(api.get("settings?no_project=1").unwrap()["credentials"].is_array());
        for archived in [true, false] {
            api.post(&format!("{path}/flag"), &json!({"name":"archived","on":archived}))
                .unwrap();
            let hits = api.archived(None).unwrap();
            assert_eq!(api.get(&path).unwrap()["state"]["archived"], archived);
            // Only sessions with turns are listed. The window probe covers archiving after a real exchange.
            assert!(hits["hits"].as_array().unwrap().is_empty());
        }
        use crate::workbench::Page;
        // Temp paths on macOS can traverse /var -> /private/var. Exercise an alias on every runner.
        let actual = home.path().join("project");
        std::fs::create_dir(&actual).unwrap();
        let project = home.path().join("linked project");
        std::os::unix::fs::symlink(&actual, &project).unwrap();
        assert!(
            Command::new("git")
                .arg("init")
                .arg("-q")
                .current_dir(&project)
                .status()
                .unwrap()
                .success()
        );
        let name = "demo.md";
        std::fs::write(project.join(name), "NOIC local example").unwrap();
        api.post("trust", &json!({"cwd":project,"trusted":false})).unwrap();
        let session = api.post("sessions", &json!({"cwd":project})).unwrap();
        let sid = session["id"].as_str().unwrap();
        let dir = Page::Folder(".".into()).load(&api, sid).unwrap();
        assert_eq!(dir["items"][0]["name"], name);
        assert!(Page::Folder("..".into()).load(&api, sid).is_err());
        let file = Page::Preview(dir["items"][0]["path"].as_str().unwrap().into())
            .load(&api, sid)
            .unwrap();
        assert_eq!(file["text"], "NOIC local example");
        let git = Page::Git.load(&api, sid).unwrap();
        assert_eq!(git["files"][0]["path"], name);
        let patch = Page::Diff {
            path: name.into(),
            staged: false,
            untracked: true,
        }
        .load(&api, sid)
        .unwrap();
        assert_eq!(patch["patch"], "+NOIC local example");
        let preview = || api.get(&format!("sessions/{sid}/removal")).unwrap();
        let reviewed = preview();
        let reported = std::path::Path::new(reviewed["project"].as_str().unwrap());
        assert_eq!(reported, actual.canonicalize().unwrap());
        let remove = |item: &Value| {
            api.post(
                &format!("sessions/{sid}/delete"),
                &json!({"revision":item["revision"],"receipt":true,"preserve_id":true}),
            )
        };
        api.post(&format!("sessions/{sid}/title"), &json!({"title":"第二版"}))
            .unwrap();
        assert!(remove(&reviewed).unwrap_err().contains("有更新"));
        let moved = remove(&preview()).unwrap();
        assert_eq!(moved["trash"]["id"], sid);
        assert!(api.snapshot(sid).is_err());
        assert_eq!(api.post("workbench/restore", &moved["trash"]).unwrap()["id"], sid);
        assert_eq!(api.snapshot(sid).unwrap()["state"]["title"], "第二版");
        assert_eq!(
            std::fs::read_to_string(project.join(name)).unwrap(),
            "NOIC local example"
        );
        assert!(api.post("shutdown", &json!({})).is_ok());
    }
}
