//! Run configuration detection from build files at the project root, or from the
//! builds nested in a folder that holds several repositories.
//!
//! Detection never fails: unreadable or malformed files simply contribute nothing.

pub(crate) mod cmake;
pub(crate) mod xcode;

use crate::RunConfig;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn detect(root: &Path) -> Vec<RunConfig> {
    detect_excluding(root, &[])
}

pub(crate) fn detect_excluding(root: &Path, excluded_poms: &[PathBuf]) -> Vec<RunConfig> {
    detect_jvm(root, Some(excluded_poms), &|_| false)
}

pub(crate) fn detect_with_profiles(
    root: &Path,
    excluded_poms: &[PathBuf],
    profiles: Option<&[ide_core::settings::CMakeProfile]>,
) -> Vec<RunConfig> {
    let mut out = detect_jvm(root, Some(excluded_poms), &|_| false);
    detect_cmake_projects(root, profiles, None, &|_| false, &mut out);
    out
}

/// The root CMake project uses the settings' profiles and its presets; nested CMake projects
/// (a folder of several repositories) use their own presets, filtered by the same settings.
pub(crate) fn detect_with_cmake(
    root: &Path,
    excluded_poms: &[PathBuf],
    settings: &ide_core::settings::CMakeSettings,
    toolchains: &[ide_core::settings::Toolchain],
) -> Vec<RunConfig> {
    detect_with_cmake_skipping(root, Some(excluded_poms), settings, toolchains, &|_| false)
}

pub(crate) fn detect_with_cmake_skipping(
    root: &Path,
    excluded_poms: Option<&[PathBuf]>,
    settings: &ide_core::settings::CMakeSettings,
    toolchains: &[ide_core::settings::Toolchain],
    skip_dir: &dyn Fn(&Path) -> bool,
) -> Vec<RunConfig> {
    let profiles = cmake::presets::profiles(root, settings, toolchains);
    let mut out = detect_jvm(root, excluded_poms, skip_dir);
    detect_cmake_projects(root, profiles.as_deref(), Some((settings, toolchains)), skip_dir, &mut out);
    out
}

pub fn detect_jvm(
    root: &Path,
    excluded_poms: Option<&[PathBuf]>,
    skip_dir: &dyn Fn(&Path) -> bool,
) -> Vec<RunConfig> {
    let mut out = Vec::new();
    detect_gradle(root, skip_dir, &mut out);
    if let Some(excluded) = excluded_poms {
        detect_maven(root, excluded, skip_dir, &mut out);
    }
    crate::external::detect(root, &mut out);

    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.id.clone()));
    out
}

/// Detects only CMake configurations (root profile/presets plus nested CMake projects),
/// avoiding unrelated language detectors and SDK queries when planning a CMake build.
pub(crate) fn detect_cmake_only(
    root: &Path,
    settings: &ide_core::settings::CMakeSettings,
    toolchains: &[ide_core::settings::Toolchain],
    skip_dir: &dyn Fn(&Path) -> bool,
) -> Vec<RunConfig> {
    let profiles = cmake::presets::profiles(root, settings, toolchains);
    let mut out = Vec::new();
    detect_cmake_projects(root, profiles.as_deref(), Some((settings, toolchains)), skip_dir, &mut out);
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.id.clone()));
    out
}

fn detect_cmake_projects(
    root: &Path,
    profiles: Option<&[ide_core::settings::CMakeProfile]>,
    cmake_settings: Option<(&ide_core::settings::CMakeSettings, &[ide_core::settings::Toolchain])>,
    skip_dir: &dyn Fn(&Path) -> bool,
    out: &mut Vec<RunConfig>,
) {
    for dir in ide_core::project_roots::discover_skipping(root, &["CMakeLists.txt"], skip_dir) {
        let start = out.len();
        if dir == root {
            cmake::detect(&dir, profiles, out);
        } else {
            // The settings' own profiles describe the root project's build directories only.
            let nested = cmake_settings.and_then(|(settings, toolchains)| {
                let presets_only = ide_core::settings::CMakeSettings { profiles: None, ..settings.clone() };
                cmake::presets::profiles(&dir, &presets_only, toolchains)
            });
            cmake::detect(&dir, nested.as_deref(), out);
        }
        if dir != root {
            let scope = Scope::new(root, &dir);
            for config in &mut out[start..] {
                config.id = scope.id(&config.id);
                config.name = scope.name(&config.name);
                for task in &mut config.extras.before_launch {
                    if matches!(task.kind.as_str(), "run" | "build") && !task.target.is_empty() {
                        task.target = scope.id(&task.target);
                    }
                }
                crate::scope::rebase(config, &dir, Some(root));
            }
        }
    }
}

fn config(id: impl Into<String>, name: impl Into<String>, kind: &str, command: &str, args: &[&str]) -> RunConfig {
    RunConfig {
        id: id.into(),
        name: name.into(),
        kind: kind.to_owned(),
        command: command.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: None,
        env: BTreeMap::new(),
        detected: true,
        is_test: false,
        debug_adapter: None,
        allow_parallel: false,
        extras: Default::default(),
    }
}

trait ConfigExt {
    fn test(self) -> Self;
    fn debug(self, adapter: &str) -> Self;
    fn in_dir(self, dir: Option<PathBuf>) -> Self;
}

impl ConfigExt for RunConfig {
    fn test(mut self) -> Self {
        self.is_test = true;
        self
    }
    fn debug(mut self, adapter: &str) -> Self {
        self.debug_adapter = Some(adapter.to_owned());
        self
    }
    fn in_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.cwd = dir.map(Into::into);
        self
    }
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

fn first_existing(root: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().map(|n| root.join(n)).find(|p| p.is_file())
}

fn relative(root: &Path, dir: &Path) -> PathBuf {
    dir.strip_prefix(root).map(Path::to_path_buf).unwrap_or_else(|_| dir.to_path_buf())
}


pub(crate) fn is_test_script(name: &str) -> bool {
    matches!(name, "test" | "vitest" | "jest") || name.starts_with("test:")
}

// ---------------------------------------------------------------- gradle / maven

fn wrapper(root: &Path, unix: &str, windows: &str, fallback: &str) -> String {
    if cfg!(windows) {
        if root.join(windows).is_file() {
            return windows.to_owned();
        }
    } else if root.join(unix).is_file() {
        return format!("./{unix}");
    }
    fallback.to_owned()
}

/// Root build file plus one level of subproject build files.
fn collect_texts(root: &Path, names: &[&str]) -> Option<String> {
    let mut text = names.iter().find_map(|n| read(&root.join(n)))?;
    for dir in ide_core::project_roots::children(root) {
        for name in names {
            if let Some(t) = read(&dir.join(name)) {
                text.push('\n');
                text.push_str(&t);
            }
        }
    }
    Some(text)
}

fn applies_application_plugin(text: &str) -> bool {
    text.lines().any(|line| {
        let compact: String =
            line.split("//").next().unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect();
        compact == "application"
            || compact.starts_with("application{")
            || ["id'application'", "id\"application\"", "id(\"application\")", "id('application')"]
                .iter()
                .any(|p| compact.contains(p))
            || ["plugin:'application'", "plugin:\"application\"", "plugin=\"application\""]
                .iter()
                .any(|p| compact.contains(p))
    })
}

/// Ids, names and working directory of the configurations of a build nested in
/// `rel` (`None`: the build at the project root).
struct Scope(Option<String>);

impl Scope {
    fn new(root: &Path, dir: &Path) -> Self {
        Self((dir != root).then(|| relative(root, dir).to_string_lossy().replace('\\', "/")))
    }
    fn id(&self, base: &str) -> String {
        match &self.0 {
            Some(l) => format!("{base}:{l}"),
            None => base.to_owned(),
        }
    }
    fn name(&self, base: &str) -> String {
        match &self.0 {
            Some(l) => format!("{l}: {base}"),
            None => base.to_owned(),
        }
    }
    fn cwd(&self) -> Option<PathBuf> {
        self.0.as_ref().map(PathBuf::from)
    }
}

const GRADLE_SETTINGS: &[&str] = &["settings.gradle.kts", "settings.gradle"];
const GRADLE_BUILDS: &[&str] = &["build.gradle.kts", "build.gradle"];

fn detect_gradle(root: &Path, skip_dir: &dyn Fn(&Path) -> bool, out: &mut Vec<RunConfig>) {
    let markers: Vec<&str> = GRADLE_SETTINGS.iter().chain(GRADLE_BUILDS).copied().collect();
    for dir in ide_core::project_roots::discover_jvm(root, &markers, skip_dir) {
        detect_gradle_build(root, &dir, out);
    }
}

fn detect_gradle_build(root: &Path, dir: &Path, out: &mut Vec<RunConfig>) {
    let has_settings = first_existing(dir, GRADLE_SETTINGS).is_some();
    let text = match collect_texts(dir, GRADLE_BUILDS) {
        Some(t) => t,
        None if has_settings => collect_texts_from_subdirs(dir, GRADLE_BUILDS),
        None => return,
    };
    let scope = Scope::new(root, dir);
    let cmd = wrapper(dir, "gradlew", "gradlew.bat", "gradle");
    let gradle = |id: &str, task: &str| {
        config(scope.id(id), scope.name(&format!("gradle {task}")), "gradle", &cmd, &[task]).in_dir(scope.cwd())
    };
    spring_boot_apps(root, dir, out);
    out.push(gradle("gradle:build", "build"));
    out.push(gradle("gradle:test", "test").test());
    if applies_application_plugin(&text) {
        out.push(gradle("gradle:run", "run"));
    }
    if text.contains("org.springframework.boot") {
        out.push(gradle("gradle:bootRun", "bootRun"));
    }
}

fn collect_texts_from_subdirs(root: &Path, names: &[&str]) -> String {
    let mut text = String::new();
    for dir in ide_core::project_roots::children(root) {
        for name in names {
            if let Some(t) = read(&dir.join(name)) {
                text.push_str(&t);
                text.push('\n');
            }
        }
    }
    text
}

fn detect_maven(root: &Path, excluded_poms: &[PathBuf], skip_dir: &dyn Fn(&Path) -> bool, out: &mut Vec<RunConfig>) {
    for dir in ide_core::project_roots::discover_jvm(root, &["pom.xml"], skip_dir) {
        let pom = dir.join("pom.xml");
        let relative = pom.strip_prefix(root).unwrap_or(&pom);
        if !excluded_poms.iter().any(|excluded| excluded == relative) {
            detect_maven_build(root, &dir, out);
        }
    }
}

/// Configurations of the Maven / Gradle builds a user linked explicitly,
/// however deep below `root` or outside it (ids and working directory then absolute).
pub(crate) fn detect_builds(root: &Path, maven: &[PathBuf], gradle: &[PathBuf]) -> Vec<RunConfig> {
    let mut out = Vec::new();
    for dir in maven {
        detect_maven_build(root, dir, &mut out);
    }
    for dir in gradle {
        if GRADLE_SETTINGS.iter().chain(GRADLE_BUILDS).any(|name| dir.join(name).is_file()) {
            detect_gradle_build(root, dir, &mut out);
        }
    }
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.id.clone()));
    out
}

fn detect_maven_build(root: &Path, dir: &Path, out: &mut Vec<RunConfig>) {
    let Some(text) = collect_texts(dir, &["pom.xml"]) else { return };
    let scope = Scope::new(root, dir);
    let cmd = wrapper(dir, "mvnw", "mvnw.cmd", "mvn");
    let maven = |id: &str, goal: &str| {
        config(scope.id(id), scope.name(&format!("mvn {goal}")), "maven", &cmd, &[goal]).in_dir(scope.cwd())
    };
    spring_boot_apps(root, dir, out);
    out.push(maven("maven:package", "package"));
    out.push(maven("maven:test", "test").test());
    if text.contains("spring-boot-maven-plugin") {
        out.push(maven("maven:spring-boot:run", "spring-boot:run"));
    }
}

// ---------------------------------------------------------------- spring boot

/// Source files read per build when looking for `@SpringBootApplication` classes.
const SPRING_SCAN_FILES: usize = 400;

/// "Spring Boot" configurations for the `@SpringBootApplication` main classes of the
/// modules of the build in `build` that apply the Spring Boot plugin:
/// `java -cp ${classpath} <class>` in the module, the classpath resolved at launch.
fn spring_boot_apps(root: &Path, build: &Path, out: &mut Vec<RunConfig>) {
    let mut modules = vec![build.to_path_buf()];
    let mut level = vec![build.to_path_buf()];
    for _ in 0..ide_core::project_roots::SEARCH_DEPTH {
        level =
            level.iter().flat_map(|d| ide_core::project_roots::children(d)).filter(|d| !d.ends_with("src")).collect();
        modules.extend(level.iter().cloned());
    }
    let mut annotations = BootAnnotations::new(&modules);
    for module in &modules {
        if !applies_spring_boot(build, module) {
            continue;
        }
        // A budget per module: a large common library must not starve later app modules.
        let mut budget = SPRING_SCAN_FILES;
        let module_rel = (module != root).then(|| relative(root, module).to_string_lossy().replace('\\', "/"));
        for class in spring_boot_classes(module, &mut budget, &mut annotations) {
            let simple = class.rsplit(['.', '$']).next().unwrap_or(&class).to_owned();
            let id = match &module_rel {
                Some(m) => format!("application:{m}:{class}"),
                None => format!("application:{class}"),
            };
            let mut app =
                config(id, simple, "spring-boot", "java", &["-cp", "${classpath}", &class]).debug("java-debug");
            app.extras.module = Some(module_rel.clone().unwrap_or_default());
            out.push(app);
        }
    }
}

/// The module has main sources and Spring Boot on its classpath, as far as its build files
/// tell: its own build, or a build above it in `build` that hands Spring Boot to its modules,
/// references it (a dependency, the starter parent, the BOM or the plugin). A Maven module that
/// depends on Spring Boot through a parent or another module is a Spring Boot application even
/// without the packaging plugin; only `<pluginManagement>` alone doesn't count.
fn applies_spring_boot(build: &Path, module: &Path) -> bool {
    if !["java", "kotlin"].iter().any(|l| module.join("src/main").join(l).is_dir()) {
        return false;
    }
    if let Some(pom) = read(&module.join("pom.xml")) {
        if pom.contains("<packaging>pom</packaging>") {
            return false;
        }
        if references_spring_boot(&without_plugin_management(&pom)) {
            return true;
        }
    } else if GRADLE_BUILDS
        .iter()
        .filter_map(|n| read(&module.join(n)))
        .any(|text| applies_boot_gradle_plugin(&text) || text.contains("org.springframework.boot:"))
    {
        return true;
    }
    module.ancestors().skip(1).take_while(|dir| dir.starts_with(build)).any(|dir| {
        if let Some(pom) = read(&dir.join("pom.xml")) {
            return references_spring_boot(&without_plugin_management(&pom));
        }
        GRADLE_BUILDS.iter().filter_map(|n| read(&dir.join(n))).any(|text| {
            (text.contains("subprojects") || text.contains("allprojects")) && applies_boot_gradle_plugin(&text)
        })
    })
}

/// A POM (without its `<pluginManagement>`) referencing Spring Boot: a dependency or the parent
/// (`org.springframework.boot`), a starter, the BOM import or the plugin.
fn references_spring_boot(pom: &str) -> bool {
    ["org.springframework.boot", "spring-boot-starter", "spring-boot-dependencies", "spring-boot-maven-plugin"]
        .iter()
        .any(|m| pom.contains(m))
}

/// A Gradle build applying the plugin (`id("org.springframework.boot")`, `apply plugin: '…'`),
/// not only depending on Spring Boot (`org.springframework.boot:…`).
fn applies_boot_gradle_plugin(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.split("//").next().unwrap_or_default();
        ["org.springframework.boot\"", "org.springframework.boot'"].iter().any(|p| l.contains(p))
            && !l.contains("apply false")
    })
}

/// A POM without its `<pluginManagement>` sections, which configure plugins without applying them.
fn without_plugin_management(pom: &str) -> String {
    let mut out = String::with_capacity(pom.len());
    let mut rest = pom;
    while let Some(at) = rest.find("<pluginManagement>") {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find("</pluginManagement>") else { return out };
        rest = &rest[at + end + "</pluginManagement>".len()..];
    }
    out.push_str(rest);
    out
}

/// Annotations that mark a Spring Boot application class: `@SpringBootApplication`,
/// `@SpringCloudApplication`, and the project's own annotations meta-annotated with either.
struct BootAnnotations {
    /// `src/main/{java,kotlin}` of every module, where a project annotation is looked up.
    roots: Vec<PathBuf>,
    known: HashMap<String, bool>,
}

const BOOT_ANNOTATIONS: [&str; 2] = ["SpringBootApplication", "SpringCloudApplication"];

impl BootAnnotations {
    fn new(modules: &[PathBuf]) -> Self {
        let roots = modules
            .iter()
            .flat_map(|m| ["java", "kotlin"].map(|l| m.join("src/main").join(l)))
            .filter(|d| d.is_dir())
            .collect();
        Self { roots, known: HashMap::new() }
    }

    /// Whether `@name`, as written in a file of `package` with `imports`, marks an application.
    fn marks_application(&mut self, name: &str, package: Option<&str>, imports: &[&str]) -> bool {
        let simple = name.rsplit('.').next().unwrap_or(name);
        if BOOT_ANNOTATIONS.contains(&simple) {
            return true;
        }
        let qualified = if name.contains('.') {
            name.to_owned()
        } else if let Some(import) = imports.iter().find(|i| i.rsplit('.').next() == Some(name)) {
            (*import).to_owned()
        } else {
            match package {
                Some(p) => format!("{p}.{name}"),
                None => name.to_owned(),
            }
        };
        if qualified.starts_with("org.springframework.") {
            return false;
        }
        if let Some(&known) = self.known.get(&qualified) {
            return known;
        }
        // Not yet known: no cycle through an annotation that names itself.
        self.known.insert(qualified.clone(), false);
        let found = self.declares_boot_annotation(&qualified);
        self.known.insert(qualified, found);
        found
    }

    /// The project declares annotation `qualified` and annotates it as an application.
    fn declares_boot_annotation(&mut self, qualified: &str) -> bool {
        let path = qualified.replace('.', "/");
        let simple = qualified.rsplit('.').next().unwrap_or(qualified);
        let source = self
            .roots
            .iter()
            .flat_map(|r| ["java", "kt"].map(|x| r.join(format!("{path}.{x}"))))
            .find_map(|f| read(&f));
        let Some(src) = source else { return false };
        let code = strip_line_comments(&src);
        let Some(decl) = [format!("@interface {simple}"), format!("annotation class {simple}")]
            .iter()
            .find_map(|d| code.find(d.as_str()))
        else {
            return false;
        };
        let (package, imports) = package_and_imports(&code);
        annotations_in(&code[..decl]).iter().any(|a| self.marks_application(a, package.as_deref(), &imports))
    }
}

fn strip_line_comments(src: &str) -> String {
    src.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

fn package_and_imports(code: &str) -> (Option<String>, Vec<&str>) {
    let package = code
        .lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("package "))
        .map(|p| p.trim_end_matches(';').trim().to_owned())
        .filter(|p| !p.is_empty());
    let imports = code
        .lines()
        .filter_map(|l| l.trim().strip_prefix("import "))
        .map(|i| i.trim_end_matches(';').trim())
        .filter(|i| !i.starts_with("static ") && !i.ends_with('*'))
        .collect();
    (package, imports)
}

/// Names of the annotations in `code` (`@Foo`, `@a.b.Foo(…)`), in order; `@interface` excluded.
fn annotations_in(code: &str) -> Vec<&str> {
    code.match_indices('@')
        .filter_map(|(at, _)| {
            let rest = &code[at + 1..];
            let len = rest.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).unwrap_or(rest.len());
            let name = rest[..len].trim_end_matches('.');
            (!name.is_empty() && name != "interface" && !name.starts_with("file:")).then_some(name)
        })
        .collect()
}

/// Binary names of the Spring Boot application classes with a `main` under
/// `src/main/{java,kotlin}`, from the shallowest packages that declare one (the
/// application class sits in the root package of the code it scans).
fn spring_boot_classes(module: &Path, budget: &mut usize, annotations: &mut BootAnnotations) -> Vec<String> {
    let mut found = Vec::new();
    let mut level: Vec<PathBuf> =
        ["java", "kotlin"].iter().map(|l| module.join("src/main").join(l)).filter(|d| d.is_dir()).collect();
    while !level.is_empty() && found.is_empty() && *budget > 0 {
        let mut next = Vec::new();
        for dir in &level {
            let Ok(entries) = fs::read_dir(dir) else { continue };
            let mut files = Vec::new();
            for e in entries.filter_map(Result::ok) {
                let path = e.path();
                match e.file_type() {
                    Ok(t) if t.is_dir() => next.push(path),
                    Ok(t) if t.is_file() && path.extension().is_some_and(|x| x == "java" || x == "kt") => {
                        files.push(path)
                    }
                    _ => {}
                }
            }
            files.sort();
            for file in files {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                if fs::metadata(&file).is_ok_and(|m| m.len() > 256 * 1024) {
                    continue;
                }
                if let Some(class) = read(&file).and_then(|src| spring_boot_class(&src, &file, annotations)) {
                    found.push(class);
                }
            }
        }
        next.sort();
        level = next;
    }
    found
}

/// The class to launch for a source file declaring a Spring Boot application class with a `main`.
fn spring_boot_class(src: &str, file: &Path, annotations: &mut BootAnnotations) -> Option<String> {
    let code = strip_line_comments(src);
    let (package, imports) = package_and_imports(&code);
    let qualify = |name: &str| match &package {
        Some(p) => format!("{p}.{name}"),
        None => name.to_owned(),
    };
    let kotlin = file.extension().is_some_and(|x| x == "kt");
    if !(if kotlin { code.contains("fun main(") } else { code.contains("void main(") }) {
        return None;
    }
    // The annotation right before a class declaration: `@SpringBootApplication` or one carrying it.
    let at = annotations_in(&code)
        .into_iter()
        .find(|a| !a.starts_with("file:") && annotations.marks_application(a, package.as_deref(), &imports))?;
    let at = code.find(&format!("@{at}"))?;
    if kotlin && code.lines().any(|l| l.starts_with("fun main(")) {
        // A top-level `fun main` compiles into the file facade (`AppKt`, or `@file:JvmName`).
        let jvm_name =
            code.lines().find_map(|l| l.trim().strip_prefix("@file:JvmName(")?.split('"').nth(1).map(str::to_owned));
        let facade = jvm_name.unwrap_or_else(|| {
            let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut chars = stem.chars();
            let upper: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
            format!("{upper}Kt")
        });
        return Some(qualify(&facade));
    }
    let name: String = code[at..]
        .split_whitespace()
        .skip_while(|t| *t != "class")
        .nth(1)?
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    (!name.is_empty()).then(|| qualify(&name))
}

/// How to invoke tools inside the project's Python environment.
enum PyEnv {
    /// `uv run …`, `poetry run …`, `pdm run …`
    Runner(&'static str),
    /// A project-local virtualenv directory (relative to root).
    Venv(String),
    /// A pixi environment directory `.pixi/envs/<env>` (relative to root); tools
    /// also run as `pixi run …`, the interpreter directly for the debugger.
    Pixi(String),
    System,
}

impl PyEnv {
    fn detect(root: &Path) -> Self {
        if root.join("uv.lock").is_file() {
            return Self::Runner("uv");
        }
        if root.join("poetry.lock").is_file() {
            return Self::Runner("poetry");
        }
        if root.join("pdm.lock").is_file() {
            return Self::Runner("pdm");
        }
        for venv in [".venv", "venv"] {
            if root.join(venv).join(Self::bin_dir()).join(Self::python_exe()).is_file() {
                return Self::Venv(venv.to_owned());
            }
        }
        if let Some(env) = Self::pixi_env(root) {
            return Self::Pixi(env);
        }
        Self::System
    }

    /// [`PyEnv::detect`] of `dir`, else of the first of its parents up to `top` that has an
    /// environment: a Django project in `src/` uses the virtualenv or lock file next to it.
    /// Paths stay relative to `dir`.
    fn detect_within(top: &Path, dir: &Path) -> Self {
        for (up, base) in dir.ancestors().enumerate() {
            if !base.starts_with(top) {
                break;
            }
            let parent = "../".repeat(up);
            match Self::detect(base) {
                Self::System => {}
                Self::Venv(v) => return Self::Venv(format!("{parent}{v}")),
                Self::Pixi(v) => return Self::Pixi(format!("{parent}{v}")),
                runner => return runner,
            }
        }
        Self::System
    }

    /// The first pixi environment `.pixi/envs/<env>` holding a Python, relative
    /// to the root, in name order.
    fn pixi_env(root: &Path) -> Option<String> {
        let envs = root.join(".pixi/envs");
        let mut dirs: Vec<_> =
            std::fs::read_dir(&envs).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| d.is_dir()).collect();
        dirs.sort_by_key(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        dirs.iter()
            .find(|d| d.join(Self::python_exe()).is_file() || d.join("bin").join(Self::python_exe()).is_file())
            .and_then(|d| d.strip_prefix(root).ok())
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
    }

    fn bin_dir() -> &'static str {
        if cfg!(windows) { "Scripts" } else { "bin" }
    }

    fn python_exe() -> &'static str {
        if cfg!(windows) { "python.exe" } else { "python" }
    }

    /// `(command, leading args)` to run `tool`, e.g. `("uv", ["run", "pytest"])`.
    fn tool(&self, root: &Path, tool: &str) -> (String, Vec<String>) {
        match self {
            Self::Runner(r) => ((*r).to_owned(), vec!["run".into(), tool.into()]),
            Self::Venv(v) => {
                let exe = if cfg!(windows) { format!("{tool}.exe") } else { tool.to_owned() };
                let rel = format!("{v}/{}/{exe}", Self::bin_dir());
                if root.join(&rel).is_file() {
                    (rel, Vec::new())
                } else {
                    let py = format!("{v}/{}/{}", Self::bin_dir(), Self::python_exe());
                    (py, vec!["-m".into(), tool.into()])
                }
            }
            Self::System => (tool.to_owned(), Vec::new()),
            // A pixi env's executables sit in `bin` (Unix) or `Scripts` (Windows)
            // like a venv's; else `pixi run` finds the tool.
            Self::Pixi(v) => {
                let exe = if cfg!(windows) { format!("{tool}.exe") } else { tool.to_owned() };
                for bin in ["Scripts", "bin"] {
                    let rel = format!("{v}/{bin}/{exe}");
                    if root.join(&rel).is_file() {
                        return (rel, Vec::new());
                    }
                }
                ("pixi".to_owned(), vec!["run".into(), tool.into()])
            }
        }
    }

    /// Whether a project virtualenv has `tool` installed.
    fn has_tool(&self, root: &Path, tool: &str) -> bool {
        let Self::Venv(v) = self else { return false };
        let exe = if cfg!(windows) { format!("{tool}.exe") } else { tool.to_owned() };
        root.join(v).join(Self::bin_dir()).join(exe).is_file()
    }

    fn python(&self) -> (String, Vec<String>) {
        match self {
            Self::Runner(r) => ((*r).to_owned(), vec!["run".into(), "python".into()]),
            Self::Venv(v) => (format!("{v}/{}/{}", Self::bin_dir(), Self::python_exe()), Vec::new()),
            Self::Pixi(v) => (Self::pixi_python(v), Vec::new()),
            Self::System => ((if cfg!(windows) { "python" } else { "python3" }).to_owned(), Vec::new()),
        }
    }

    /// `<env>/python.exe` (Windows) or `<env>/bin/python` of a pixi environment.
    fn pixi_python(env: &str) -> String {
        if cfg!(windows) {
            format!("{env}/{}", Self::python_exe())
        } else {
            format!("{env}/bin/{}", Self::python_exe())
        }
    }
}

/// The interpreter an imported debugger configuration runs with, as `(command, leading args)`:
/// a project virtualenv's `python` (what the debugger launches directly), else the detected
/// environment's (`uv run python`, `python3`). The command is relative to the root.
pub(crate) fn project_python(root: &Path) -> (String, Vec<String>) {
    for venv in [".venv", "venv"] {
        let rel = format!("{venv}/{}/{}", PyEnv::bin_dir(), PyEnv::python_exe());
        if root.join(&rel).is_file() {
            return (rel, Vec::new());
        }
    }
    if let Some(env) = PyEnv::pixi_env(root) {
        return (PyEnv::pixi_python(&env), Vec::new());
    }
    PyEnv::detect(root).python()
}
#[cfg(test)]
mod java_edition {
    use super::*;

    #[test]
    fn only_jvm_build_roots_are_detected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for marker in ["pubspec.yaml", "Cargo.toml", "Makefile", "pytest.ini", "CMakeLists.txt", "go.mod"] {
            fs::write(root.join(marker), "").unwrap();
        }
        fs::write(root.join("package.json"), r#"{"scripts":{"start":"node server.js"}}"#).unwrap();
        assert!(detect(root).is_empty());
        fs::write(root.join("pom.xml"), "<project/>").unwrap();
        fs::write(root.join("build.gradle.kts"), "plugins { java }").unwrap();
        let found = detect(root);
        for tool in ["maven", "gradle"] { assert!(found.iter().any(|config| config.kind == tool)); }
        assert!(found.iter().all(|config| matches!(config.kind.as_str(), "maven" | "gradle")));
    }
}
