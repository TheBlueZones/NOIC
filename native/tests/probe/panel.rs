//! Native window-only acceptance checks. The workspace is created by the scripted conversation, never a user repo.
use super::*;
use std::process::Command;

impl Workbench {
    pub fn probe_panel(&mut self, step: u8, dir: &Path, bridge: &mut Bridge) -> bool {
        assert!(self.error.is_empty(), "workbench error: {}", self.error);
        if self.writing.is_some() || self.result.is_none() {
            return false;
        }
        let (page, result) = self.result.as_ref().unwrap();
        let data = result.as_ref().expect("workbench response");
        let name = "notes.md";
        match step {
            7 if matches!(page, Page::Changes) => {
                self.visit(Page::Folder(".".into()), bridge);
                return false;
            }
            7 if matches!(page, Page::Folder(_)) => {
                let folder = Path::new(text(&data["folder"]));
                assert_eq!(folder.parent().unwrap(), dir.canonicalize().unwrap().join("workspaces"));
                assert!(!folder.join(".git").exists());
                let status = Command::new("git")
                    .current_dir(folder)
                    .args(["init", "-q", "-b", "main"])
                    .status()
                    .unwrap();
                assert!(status.success());
                std::fs::write(folder.join("draft.txt"), "原样保留").unwrap();
                self.act(
                    ActionUi::Create(folder.join(name).to_string_lossy().into()),
                    bridge,
                    false,
                );
                self.editor.as_mut().unwrap().body =
                    "# NOIC 工作台\n\n- 编辑项目文件\n- 仅提交选中的暂存内容\n".into();
            }
            8 => {
                let editor = self.editor.as_ref().unwrap();
                assert!(editor.dirty());
                self.act(ActionUi::Write(editor.save()), bridge, false);
            }
            9 => {
                let editor = self.editor.as_ref().unwrap();
                assert!(!editor.dirty());
                assert_eq!(std::fs::read_to_string(&editor.path).unwrap(), editor.body);
                self.visit(Page::Git, bridge);
            }
            10 if matches!(page, Page::Git) => {
                self.git.chosen.insert(name.into());
                let files = self.git.paths(data, "stage");
                assert_eq!(files, [name]);
                let op = git::git(data, "stage", "暂存", json!({"paths":files}), String::new());
                self.act(ActionUi::Write(op), bridge, false);
            }
            11 if matches!(page, Page::Git) => {
                let files = rows(&data["files"]);
                assert!(files.iter().any(|f| f["path"] == name && f["index"] == "A"));
                assert!(files.iter().any(|f| f["path"] == "draft.txt" && f["index"] == "?"));
                self.git.message = "记录工作台使用说明".into();
            }
            12 => {
                let op = self.git.commit(data, "commit");
                assert!(op.detail.contains(name) && !op.detail.contains("draft.txt"));
                self.act(ActionUi::Write(op), bridge, false);
                assert!(self.confirm.is_some() && self.writing.is_none());
            }
            _ => return false,
        }
        true
    }
}
