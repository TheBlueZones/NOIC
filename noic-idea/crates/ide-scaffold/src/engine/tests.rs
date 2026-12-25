use super::*;
use crate::catalog::{defs, parse};
use std::sync::Mutex;

fn request(generator: &str, location: &Path, name: &str, values: &[(&str, &str)]) -> CreateRequest {
    CreateRequest {
        generator: generator.into(),
        location: location.to_path_buf().into(),
        name: name.into(),
        git: false,
        values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    }
}

/// Relative paths of the files under `dir`, sorted.
fn tree(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn source_def(id: &str) -> Def {
    parse(id, crate::catalog::SOURCES.iter().find(|(i, _)| *i == id).unwrap().1).unwrap()
}

/// Creates a template project, without the optional `after` steps (a Gradle wrapper) and the
/// tools it requires (Xcode for the Apple templates): the tests check what the template writes.
fn create_template(generator: &str, name: &str, values: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let mut def = source_def(generator);
    def.after.clear();
    def.requires.clear();
    let req = request(generator, tmp.path(), name, values);
    let path = create_with(&def, &req, None, &CancellationToken::new(), &|_| {}).unwrap();
    (tmp, path)
}

#[test]
fn java_maven_and_gradle_trees() {
    let (_tmp, dir) = create_template("java", "My App", &[("jdk", "/opt/jdk-21")]);
    assert_eq!(dir.file_name().unwrap(), "My App");
    assert_eq!(
        tree(&dir),
        [".gitignore", ".openidea/settings.toml", "pom.xml", "src/main/java/com/example/myapp/Main.java"]
    );
    let pom = std::fs::read_to_string(dir.join("pom.xml")).unwrap();
    assert!(pom.contains("<artifactId>my-app</artifactId>"), "{pom}");
    assert!(pom.starts_with("<?xml"));
    let main = std::fs::read_to_string(dir.join("src/main/java/com/example/myapp/Main.java")).unwrap();
    assert!(main.starts_with("package com.example.myapp;"));
    let settings = std::fs::read_to_string(dir.join(".openidea/settings.toml")).unwrap();
    assert_eq!(settings.trim(), "[java]\njdk = \"/opt/jdk-21\"");
    // The staging directory is gone.
    assert_eq!(std::fs::read_dir(dir.parent().unwrap()).unwrap().count(), 1);

    let (_tmp, dir) = create_template("java", "demo", &[("build", "gradle"), ("sample", "false")]);
    assert_eq!(tree(&dir), [".gitignore", "build.gradle.kts", "settings.gradle.kts"]);
}

#[test]
fn empty_template_has_no_scaffolding() {
    let (_tmp, dir) = create_template("empty", "nothing", &[]);
    assert!(tree(&dir).is_empty());
}

#[test]
fn command_lines() {
    for def in defs() {
        let values = with_defaults(def, "my-app", &Values::new());
        let steps: Vec<String> = def
            .steps
            .iter()
            .chain(&def.after)
            .filter(|s| s.applies(&values))
            .map(|s| argv(s, &values).join(" "))
            .collect();
        assert!(steps.is_empty(), "{} starts external tools by default: {steps:?}", def.id);
    }
}

/// `dotnet` of a runtime-only install: `--version` fails ("No .NET SDKs were found").
#[cfg(unix)]
#[test]
fn a_failing_version_command_does_not_meet_a_minimum() {
    use std::os::unix::fs::PermissionsExt;
    let bin = tempfile::tempdir().unwrap();
    let tool = bin.path().join("fake-dotnet");
    std::fs::write(&tool, "#!/bin/sh\necho 'No .NET SDKs were found. Install 8.0 from the site.'\nexit 145\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let search = Toolchain { search: bin.path().as_os_str().to_owned(), goroot: None };
    let def = |min: &str| -> RequireDef { toml::from_str(&format!("program = \"fake-dotnet\"\n{min}")).unwrap() };
    let (req, denied) = check_requirement(&def(r#"min = "8.0""#), &Values::new(), &search, None);
    assert!(!req.satisfied);
    assert_eq!(req.found, None);
    assert_eq!(denied, None);
    // Only a minimum asks for a usable version; the program alone is found.
    let (req, denied) = check_requirement(&def(""), &Values::new(), &search, None);
    assert!(req.satisfied);
    assert_eq!(denied, None);
}

fn failing_def(steps: &str) -> Def {
    toml::from_str(&format!(
        r#"
id = "t"
name = "T"
group = "T"
icon = "folder"
[[files]]
path = "a.txt"
content = "a"
{steps}
"#
    ))
    .unwrap()
}

#[test]
fn a_failed_step_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let def = failing_def(
        r#"
[[after]]
label = "Fail"
program = "definitely-not-a-program-openidea"
"#,
    );
    let err =
        create_with(&def, &request("t", tmp.path(), "p", &[]), None, &CancellationToken::new(), &|_| {}).unwrap_err();
    assert!(err.message.contains("not installed"), "{}", err.message);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn an_optional_missing_program_is_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let def = failing_def(
        r#"
[[after]]
label = "Maybe"
program = "definitely-not-a-program-openidea"
optional = true
"#,
    );
    let lines = Mutex::new(Vec::new());
    let dir = create_with(&def, &request("t", tmp.path(), "p", &[]), None, &CancellationToken::new(), &|e| {
        lines.lock().unwrap().push(format!("{e:?}"))
    })
    .unwrap();
    assert_eq!(tree(&dir), ["a.txt"]);
    assert!(lines.lock().unwrap().iter().any(|l| l.contains("skipped")));
}

#[test]
fn cancelling_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let def = failing_def("");
    let err = create_with(&def, &request("t", tmp.path(), "p", &[]), None, &cancel, &|_| {}).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn refuses_a_non_empty_target_and_bad_names() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("p")).unwrap();
    std::fs::write(tmp.path().join("p/x"), "").unwrap();
    let def = failing_def("");
    assert!(create_with(&def, &request("t", tmp.path(), "p", &[]), None, &CancellationToken::new(), &|_| {}).is_err());
    assert!(std::fs::read_dir(tmp.path().join("p")).unwrap().count() == 1);
    for bad in ["", " ", "a/b", "..", ".hidden"] {
        assert!(name_error(bad).is_some(), "{bad:?}");
    }
    // An existing empty folder is used.
    std::fs::create_dir(tmp.path().join("q")).unwrap();
    let dir = create_with(&def, &request("t", tmp.path(), "q", &[]), None, &CancellationToken::new(), &|_| {}).unwrap();
    assert_eq!(tree(&dir), ["a.txt"]);
}

#[test]
fn zip_top_folder_is_hoisted() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("demo/src")).unwrap();
    std::fs::write(tmp.path().join("demo/pom.xml"), "").unwrap();
    hoist_single_dir(tmp.path()).unwrap();
    assert_eq!(tree(tmp.path()), ["pom.xml"]);
    assert!(tmp.path().join("src").is_dir());
}

#[test]
fn versions_and_ansi() {
    assert!(version_at_least("20.19.1", "20.19"));
    assert!(version_at_least("22.0.0", "20.19"));
    assert!(!version_at_least("20.18.3", "20.19"));
    assert!(version_at_least("0.15.1", "0.14"));
    assert_eq!(strip_ansi("\u{1b}[32m✔\u{1b}[0m done\r"), "✔ done");
    assert_eq!(strip_ansi("\u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}"), "link");
}

#[test]
fn taken_targets_and_free_names() {
    let tmp = tempfile::tempdir().unwrap();
    let at = |n: &str| tmp.path().join(n);
    assert!(!target_taken(&at("untitled")));
    assert_eq!(free_name(tmp.path(), "untitled"), "untitled");

    std::fs::create_dir(at("untitled")).unwrap();
    assert!(!target_taken(&at("untitled")), "an empty folder takes the project");
    std::fs::write(at("untitled/a.txt"), "").unwrap();
    assert!(target_taken(&at("untitled")));
    std::fs::write(at("untitled1"), "").unwrap();
    assert!(target_taken(&at("untitled1")), "a file is in the way");
    assert_eq!(free_name(tmp.path(), "untitled"), "untitled2");
}
