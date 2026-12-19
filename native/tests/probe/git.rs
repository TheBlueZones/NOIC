//! End-to-end workbench actions: the packaged API, an isolated HOME, and a local bare remote only.
use super::editor::Editor;
use super::git::{GitPanel, git};
use super::{Page, Write};
use crate::api::{Api, core_command};
use serde_json::json;
use std::fs;
use std::process::Command;

#[test]
#[ignore = "needs the bundled core and git; never contacts the network"]
fn native_save_commit_and_publish() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("新 项目");
    let bare = home.path().join("remote.git");
    fs::create_dir(&root).unwrap();
    let local = |args: &[&str]| {
        let mut cmd = Command::new("git");
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
        let result = cmd
            .current_dir(&root)
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "git {} failed", args[0]);
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    local(&["init", "-q", "-b", "main"]);
    local(&["config", "user.name", "Test"]);
    local(&["config", "user.email", "test@example.invalid"]);
    local(&["config", "commit.gpgsign", "false"]);
    local(&["config", "core.hooksPath", "/dev/null"]);
    local(&["init", "--bare", "-q", "-b", "main", bare.to_str().unwrap()]);
    local(&["remote", "add", "origin", bare.to_str().unwrap()]);
    let mut cmd = core_command();
    cmd.env("NOIC_HOME", home.path().join("state"))
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("NOIC_WEB_IDLE_S", "10")
        .current_dir(&root);
    let api = Api::start(cmd).unwrap();
    api.post("trust", &json!({"cwd":root,"trusted":false})).unwrap();
    let session = api.post("sessions", &json!({"cwd":root})).unwrap();
    let id = session["id"].as_str().unwrap();
    let inspect = || Page::Git.load(&api, id).unwrap();
    let apply = |op: Write| op.apply(&api, id).unwrap();
    let act = |op, args| apply(git(&inspect(), op, "test", args, "confirmed".into()));
    let name = "文件 50%20.txt";
    let dir = Page::Folder(".".into()).load(&api, id).unwrap();
    let folder = dir["folder"].as_str().unwrap();
    assert_eq!(root.canonicalize().unwrap(), std::path::Path::new(folder));
    let mut editor = Editor::new_file(format!("{folder}/{name}"));
    editor.body = "staged\n".into();
    let result = apply(editor.save());
    editor.saved(&editor.save(), &result).unwrap();
    assert!(!editor.dirty());
    assert_eq!(
        Page::Preview(editor.path.clone()).load(&api, id).unwrap()["text"],
        "staged\n"
    );
    let linked = Page::Reference(super::Reference {
        address: "文件%2050%2520.txt".into(),
        lines: None,
    })
    .load(&api, id)
    .unwrap();
    assert_eq!(linked["path"], editor.path);
    assert_eq!(linked["text"], "staged\n");
    fs::create_dir(root.join("keep")).unwrap();
    fs::write(root.join("keep/other.txt"), "not selected").unwrap();
    let mut panel = GitPanel::default();
    panel.chosen.insert(name.into());
    for operation in ["stage", "unstage", "stage"] {
        let view = inspect();
        let paths = panel.paths(&view, operation);
        assert_eq!(paths, [name]);
        apply(git(&view, operation, "test", json!({"paths":paths}), String::new()));
    }
    let old = inspect();
    editor.body = "unstaged\n".into();
    apply(editor.save());
    assert!(editor.save().apply(&api, id).is_err());
    panel.message = "first commit".into();
    assert!(panel.commit(&old, "commit").apply(&api, id).is_err());
    apply(panel.commit(&inspect(), "commit"));
    assert_eq!(local(&["show", &format!("HEAD:{name}")]), "staged");
    assert_eq!(
        local(&["-c", "core.quotePath=false", "ls-tree", "--name-only", "HEAD"]),
        name
    );
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "unstaged\n");
    act("discard", json!({"paths":[name]}));
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), "staged\n");
    act("push", json!({"upstream":"origin"}));
    assert_eq!(
        local(&["rev-parse", "HEAD"]),
        local(&["--git-dir", bare.to_str().unwrap(), "rev-parse", "main"])
    );
    assert_eq!(inspect()["upstream"], "origin/main");
    for op in ["fetch", "pull", "stash", "stash-pop"] {
        act(op, json!({}));
    }
    assert_eq!(fs::read_to_string(root.join("keep/other.txt")).unwrap(), "not selected");
    local(&["mv", "--", name, "renamed.txt"]);
    let view = inspect();
    panel.chosen.clear();
    panel.chosen.insert("renamed.txt".into());
    let paths = panel.paths(&view, "unstage");
    assert_eq!(paths, ["renamed.txt", name]);
    apply(git(&view, "unstage", "test", json!({"paths":paths}), String::new()));
    assert!(local(&["diff", "--cached", "--name-only"]).is_empty());
    fs::rename(root.join("renamed.txt"), root.join(name)).unwrap();
    act("branch", json!({"branch":"demo"}));
    assert_eq!(inspect()["branch"], "demo");
    act("switch", json!({"branch":"main"}));
    act("merge", json!({"branch":"demo"}));
    act("branch-delete", json!({"branch":"demo"}));
    let tree = act("worktree-add", json!({"branch":"isolated"}));
    act("worktree-remove", json!({"path":tree["path"]}));
    act(
        "remote-add",
        json!({"name":"review", "url":"https://example.invalid/scoped.git"}),
    );
    act("remote-remove", json!({"name":"review"}));
    assert_eq!(local(&["remote"]), "origin");
    // An external edit after review must still block a save, including CRLF/BOM round-trips.
    let log = format!("{folder}/records.txt");
    let baseline = "\u{feff}一\r\n二\r\n三\r\n";
    fs::write(&log, baseline).unwrap();
    let mut record = Editor::load(&Page::Document(log.clone()).load(&api, id).unwrap()).unwrap();
    record.body = "一\n二\nTHREE\n".into();
    let disk = baseline.replace("一", "ONE");
    fs::write(&log, &disk).unwrap();
    assert!(record.save().apply(&api, id).is_err());
    let ctx = eframe::egui::Context::default();
    assert!(record.begin_review());
    record.received(Page::Revision(log.clone()).load(&api, id));
    record.apply_review(&ctx);
    assert_eq!(record.body, "ONE\n二\nTHREE\n");
    assert_eq!(fs::read_to_string(&log).unwrap(), disk);
    let newer = disk.replace("二", "TWO");
    fs::write(&log, &newer).unwrap();
    assert!(record.save().apply(&api, id).is_err());
    assert_eq!(fs::read_to_string(&log).unwrap(), newer);
    assert!(record.begin_review());
    record.received(Page::Revision(log.clone()).load(&api, id));
    record.apply_review(&ctx);
    record.saved(&record.save(), &apply(record.save())).unwrap();
    assert!(!record.dirty());
    let final_text = newer.replace("三", "THREE");
    assert_eq!(fs::read_to_string(&log).unwrap(), final_text);
    record.body.push_str("四\n");
    let copy = record.save_as("副本.txt").unwrap();
    let result = apply(copy.clone());
    assert!(copy.clone().apply(&api, id).is_err());
    record.saved(&copy, &result).unwrap();
    assert_eq!(fs::read_to_string(log).unwrap(), final_text);
    assert_eq!(fs::read_to_string(&record.path).unwrap(), final_text + "四\r\n");
    let picture = format!("{folder}/照片 50%20.png");
    image::RgbImage::from_pixel(30, 20, image::Rgb([12, 34, 56]))
        .save(&picture)
        .unwrap();
    let data = Page::Preview(picture.clone()).load(&api, id).unwrap();
    assert_eq!(data["kind"], "image");
    assert!(super::Picture::load(&ctx, &api, id, &picture).is_ok());
    assert!(api.project_asset(id, &picture, 12).is_err());
    let notes = format!("{folder}/记录 50%20.docx");
    let mut zip = zip::ZipWriter::new(fs::File::create(&notes).unwrap());
    zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut zip, "<d><p><t>核对日期</t></p></d>".as_bytes()).unwrap();
    zip.finish().unwrap();
    assert!(Page::Preview(notes.clone()).load(&api, id).unwrap()["unavailable"].is_string());
    let info = Page::Extracted(notes).load(&api, id).unwrap();
    assert_eq!(info["text"], "核对日期");
    api.post("shutdown", &json!({})).unwrap();
}
