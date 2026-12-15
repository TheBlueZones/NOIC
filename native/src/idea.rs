use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) fn include(mut tasks: Value) -> Value {
    let home = std::env::var_os("NOIC_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".noic"));
    tasks["development"] = Value::Array(load(&home));
    tasks
}

// The plugin publishes one file per ticket. Never infer ownership from coincidentally equal folder names.
fn load(home: &Path) -> Vec<Value> {
    let Ok(files) = std::fs::read_dir(home.join("idea-projects")) else {
        return vec![];
    };
    let mut projects = Vec::new();
    for file in files.flatten() {
        let path = file.path();
        if path.extension().is_none_or(|ext| ext != "json") || !file.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(data) = std::fs::read(path.as_path()) else {
            continue;
        };
        let Ok(project) = serde_json::from_slice::<Value>(&data) else {
            continue;
        };
        let Some(id) = project["id"].as_str() else { continue };
        let Some(active) = project["active"].as_str().map(Path::new) else {
            continue;
        };
        if path.file_stem().is_some_and(|stem| stem == id)
            && active.is_absolute()
            && active.join(".git").exists()
            && project["roots"]
                .as_array()
                .is_some_and(|r| r.contains(&project["active"]))
            && project["sessions"].is_array()
        {
            projects.push(project);
        }
    }
    projects.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    projects
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_ticket_two_worktrees_only_the_active_root_starts_new_work() {
        let home = tempfile::tempdir().unwrap();
        let a = home.path().join("a");
        let b = home.path().join("b");
        for folder in [&a, &b] {
            std::fs::create_dir_all(folder.join(".git")).unwrap();
        }
        let index = home.path().join("idea-projects");
        std::fs::create_dir(&index).unwrap();
        let path = index.join("TEST-7.json");
        let mut project = json!({"id":"TEST-7", "active":a, "roots":[a,b], "sessions":["one","two"]});
        std::fs::write(index.join("pending.tmp"), "not yet written").unwrap();
        std::fs::write(index.join("invalid.json"), "invalid").unwrap();
        for active in [&a, &b] {
            project["active"] = json!(active);
            std::fs::write(&path, project.to_string()).unwrap();
            let projects = load(home.path());
            assert_eq!(projects.len(), 1);
            assert_eq!(projects[0]["active"], json!(active));
            assert_eq!(projects[0]["sessions"], json!(["one", "two"]));
        }
        project["active"] = json!(home.path());
        std::fs::write(&path, project.to_string()).unwrap();
        assert!(load(home.path()).is_empty());
        project["active"] = json!(b);
        std::fs::write(&path, project.to_string()).unwrap();
        std::fs::remove_dir(b.join(".git")).unwrap();
        assert!(load(home.path()).is_empty());
    }
}
