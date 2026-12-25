//! JVM SDK discovery and the active project’s Java library model.
use super::{blocking, blocking_value, join_error};
use crate::Host;
use crate::ops::Channel;
use ide_command::command;

use ide_core::{IdeError, IdeResult, RequestId};
use ide_sdk::{Sdk, SdkKind};
use std::path::PathBuf;

pub mod container_python;

/// Executables found for "run this file", and where single files are compiled to.
#[derive(Clone, Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LocatedTools {
    pub tools: Vec<ide_sdk::locate::LocatedTool>,
    pub compile_dir: ide_core::IpcPath,
    /// macOS SDK for `clang -isysroot`; absent off macOS or when no SDK is installed.
    pub macos_sysroot: Option<ide_core::IpcPath>,
}

/// JVM tools only; local interpreters from unrelated files are never probed.
#[command(trust = outside_restricted)]
pub async fn sdk_detect(host: &Host, window: &str, kind: SdkKind) -> IdeResult<Vec<Sdk>> {
    host.require_trust_if_project(window)?;
    if !matches!(kind, SdkKind::Jdk | SdkKind::Maven) { return Err(IdeError::invalid("Only JDK and Maven SDKs are available")); }
    let root = host.project(window).ok().map(|p| p.root.clone());
    let registered = if kind == SdkKind::Jdk {
        host.apply_added_jdks();
        Vec::new()
    } else {
        host.global_settings.effective().languages.sdks.remove("maven").unwrap_or_default()
    };
    blocking_value(move || {
        let mut sdks = ide_sdk::detect(kind, root.as_deref());
        let registered = registered.into_iter().map(PathBuf::from).filter(|path| path.is_absolute());
        for path in registered {
            if !sdks.iter().any(|s| *s.path == *path)
                && let Some(sdk) = ide_sdk::inspect_sdk(kind, &path, root.as_deref())
                && !sdks.iter().any(|s| s.path == sdk.path)
            {
                sdks.push(sdk);
            }
        }
        sdks
    })
    .await
}

/// Inspect a path chosen in the SDK dialog before applying settings.
#[command(trust = outside_restricted)]
pub async fn sdk_inspect(host: &Host, window: &str, kind: SdkKind, path: PathBuf) -> IdeResult<Option<Sdk>> {
    host.require_trust_if_project(window)?;
    if !matches!(kind, SdkKind::Jdk | SdkKind::Maven) { return Err(IdeError::invalid("Only JDK and Maven SDKs are available")); }
    let root = host.project(window).ok().map(|p| p.root.clone());
    blocking_value(move || {
        if kind == SdkKind::Jdk { return ide_sdk::java::jdk_at_or_inside(&path).map(|j| ide_sdk::jdk_sdk(&j)); }
        ide_sdk::inspect_sdk(kind, &path, root.as_deref())
    }).await
}

/// The interpreter of the workspace member `near` belongs to, else the project's.
pub(crate) fn effective_python(
    config_dir: &std::path::Path,
    project: &crate::Project,
    near: Option<&std::path::Path>,
) -> Option<PathBuf> {
    let project_root = &project.root;
    let member = ide_workspace::workspace::Workspace::load(project_root).ok().flatten().and_then(|w| {
        let near = near?;
        w.projects.into_iter().filter(|root| near.starts_with(root)).max_by_key(|root| root.components().count())
    });
    let (root, settings) = match member {
        Some(root) => {
            let settings = ide_workspace::SettingsStore::load(config_dir, Some(&root)).effective();
            (root, settings)
        }
        None => (project_root.clone(), project.settings.effective()),
    };
    // A member with no Python of its own falls back to the primary project's
    // (the same chain run configurations use), so every answer names one interpreter.
    ide_sdk::apply::python_interpreter_near(&root, near, &settings).or_else(|| {
        (&root != project_root)
            .then(|| ide_sdk::apply::python_interpreter(project_root, &project.settings.effective()))
            .flatten()
    })
}

type LibraryBuild = (super::build::workspace::Scope, ide_build::BuildModel);

/// Reports and Gradle user homes belong to individual workspace members.
fn library_builds(
    root: &std::path::Path,
    cache: &std::path::Path,
    config: &std::path::Path,
    settings: ide_core::settings::Settings,
    cancel: &ide_core::CancellationToken,
) -> Vec<LibraryBuild> {
    super::build::workspace::scopes_in(root, cache, config, settings)
        .unwrap_or_default()
        .into_iter()
        .take_while(|_| !cancel.is_cancelled())
        .map(|scope| {
            let model = super::build::load(&scope.root, &scope.cache, &scope.settings);
            (scope, model)
        })
        .collect()
}

fn build_libraries(
    builds: &[LibraryBuild],
    classpaths: &std::collections::HashMap<PathBuf, Vec<PathBuf>>,
    cancel: &ide_core::CancellationToken,
) -> Vec<ide_sdk::libraries::LibraryGroup> {
    let mut groups = Vec::new();
    for (scope, model) in builds {
        if cancel.is_cancelled() {
            break;
        }
        let deps: Vec<_> =
            ide_build::dependency_coordinates_with_classpaths(&scope.root, model, &scope.cache, classpaths)
                .into_iter()
                .map(|c| ide_sdk::libraries::BuildDependency {
                    gradle: c.gradle,
                    group: c.group_id,
                    artifact: c.artifact_id,
                    version: c.version,
                })
                .collect();
        if cancel.is_cancelled() {
            break;
        }
        groups.extend(ide_sdk::libraries::dependency_groups(&scope.root, &scope.settings, &deps));
    }
    ide_sdk::libraries::merge_groups(groups)
}

async fn stream_build_libraries(
    mut builds: Vec<LibraryBuild>,
    classpaths: impl std::future::Future<Output = std::collections::HashMap<PathBuf, Vec<PathBuf>>>,
    cancel: &ide_core::CancellationToken,
    fanout: Channel<Vec<ide_sdk::libraries::LibraryGroup>>,
) -> Result<Vec<ide_sdk::libraries::LibraryGroup>, tokio::task::JoinError> {
    // A slow Java import must not hide known Maven jars or Gradle reports. Give a ready
    // server a short head start so its selected versions appear without a provisional pass.
    tokio::pin!(classpaths);
    let mut streamed = false;
    let paths = match tokio::time::timeout(std::time::Duration::from_millis(200), &mut classpaths).await {
        Ok(paths) => paths,
        Err(_) => {
            let token = cancel.clone();
            let (models, known) = tokio::task::spawn_blocking(move || {
                let groups = build_libraries(&builds, &Default::default(), &token);
                (builds, groups)
            })
            .await?;
            builds = models;
            if !known.is_empty() && !cancel.is_cancelled() {
                let _ = fanout.send(known.clone());
                streamed = true;
            }
            let paths = classpaths.await;
            if paths.is_empty() {
                return Ok(known);
            }
            paths
        }
    };
    let token = cancel.clone();
    let groups = tokio::task::spawn_blocking(move || build_libraries(&builds, &paths, &token)).await?;
    // Batches are additive. Only the final response can replace an earlier version.
    if !streamed && !cancel.is_cancelled() {
        let _ = fanout.send(groups.clone());
    }
    Ok(groups)
}

/// SDK / library source folders shown under "External Libraries" in the Project view,
/// with the Maven / Gradle dependency jars of the build model.
#[command(trust = trusted)]
pub async fn sdk_project_libraries(
    host: &Host,
    window: &str,
    request: RequestId,
    on_groups: Channel<Vec<ide_sdk::libraries::LibraryGroup>>,
) -> IdeResult<Vec<ide_sdk::libraries::LibraryGroup>> {
    host.require_trust(window)?;
    let project = host.project(window)?;
    let (root, cache, settings) = (project.root.clone(), project.build_cache_dir(), project.settings.effective());
    let config = host.config_dir.clone();
    let cancel = host.begin_project_request(window, request);
    let (exclusions, matcher) = match project.cached_excluded_dirs(&settings) {
        Some(hit) => hit,
        None => {
            let (project, settings) = (project.clone(), settings.clone());
            match host.blocking(move || Ok(project.excluded_dirs(&settings))).await {
                Ok(dirs) => dirs,
                Err(e) => {
                    host.end_request(request);
                    return Err(e);
                }
            }
        }
    };
    let settings_key = serde_json::to_string(&(
        &settings.languages.java,
        &settings.project_structure,
        project.lsp.java_classpath_revision(),
    ))
    .unwrap_or_default();
    let result = project
        .libraries_flight
        .run(
            // A scan with other excluded folders is never joined.
            |epoch| (epoch, settings_key.clone(), exclusions),
            &cancel,
            on_groups,
            |leader_cancel, fanout| {
                let lsp = project.lsp.clone();
                let (root, cache, settings, config, matcher) =
                    (root.clone(), cache.clone(), settings.clone(), config.clone(), matcher.clone());
                async move {
                    let libraries = {
                        let (root, settings, cancel, on_groups) =
                            (root.clone(), settings.clone(), leader_cancel.clone(), fanout.clone());
                        tokio::task::spawn_blocking(move || {
                            let skip_dir =
                                |dir: &std::path::Path| crate::project::is_excluded_dir(&root, &matcher, dir);
                            ide_sdk::libraries::project_libraries_stream(
                                &root,
                                &settings,
                                &[],
                                &skip_dir,
                                &cancel,
                                &|groups| {
                                    let _ = on_groups.send(groups);
                                },
                            )
                        })
                    };
                    let dependencies = async {
                        let cancel = leader_cancel.clone();
                        let builds = tokio::task::spawn_blocking(move || {
                            library_builds(&root, &cache, &config, settings, &cancel)
                        })
                        .await?;
                        let modules = builds
                            .iter()
                            .flat_map(|(scope, model)| {
                                model.gradle.iter().flat_map(|g| &g.projects).map(|p| scope.root.join(&p.dir))
                            })
                            .collect();
                        let classpaths = lsp.imported_java_libraries(modules, &leader_cancel);
                        stream_build_libraries(builds, classpaths, &leader_cancel, fanout).await
                    };
                    let (libraries, dependencies) = tokio::join!(libraries, dependencies);
                    if leader_cancel.is_cancelled() {
                        return Err(IdeError::cancelled());
                    }
                    Ok(ide_sdk::libraries::merge_groups(
                        [libraries.map_err(join_error)?, dependencies.map_err(join_error)?].concat(),
                    ))
                }
            },
        )
        .await;
    host.end_request(request);
    let groups = result?;
    if host.project(window).is_ok_and(|current| std::sync::Arc::ptr_eq(&current, &project)) {
        host.mcp_reports
            .set_libraries(window, groups.iter().flat_map(|g| g.roots.iter().map(|r| r.path.0.clone())).collect());
    }
    Ok(groups)
}

/// Looks up `names` (bare command names): `node_modules/.bin` above `near`, then the search path.
/// Also from Settings on the Welcome screen (the PHP interpreter).
#[command(trust = outside_restricted)]
pub async fn sdk_locate_tools(
    host: &Host,
    window: &str,
    names: Vec<String>,
    near: Option<PathBuf>,
) -> IdeResult<LocatedTools> {
    host.require_trust_if_project(window)?;
    blocking(move || {
        Ok(LocatedTools {
            tools: ide_sdk::locate::locate_tools(&names, near.as_deref()),
            compile_dir: ide_sdk::locate::compile_dir()?.into(),
            macos_sysroot: ide_sdk::locate::macos_sysroot().map(Into::into),
        })
    })
    .await
}

/// The JDK whose home is `path`, as the SDK list shows it; `None` when it is no JDK home. SDKs
/// are IDE-wide, so Add JDK from Disk works from the Welcome screen as well (#7361).
#[command(trust = outside_restricted)]
pub async fn sdk_jdk_at(path: String) -> IdeResult<Option<Sdk>> {
    // A macOS bundle too, or the folder just above the home (Add JDK from Disk…).
    blocking_value(move || ide_sdk::java::jdk_at_or_inside(std::path::Path::new(&path)).map(|j| ide_sdk::jdk_sdk(&j)))
        .await
}


#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::HostConfig;
    use std::sync::Mutex;

    #[tokio::test]
    async fn slow_classpaths_stream_known_dependencies_then_replace_the_selected_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        let home = root.join("gradle-home");
        std::fs::write(root.join("build.gradle"), "dependencies { implementation 'g:lib:1' }").unwrap();
        let jar = |version: &str| {
            let dir = home.join(format!("caches/modules-2/files-2.1/g/lib/{version}/abc"));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("lib-{version}.jar"));
            std::fs::write(&file, "").unwrap();
            file
        };
        jar("1");
        let selected = jar("2");
        let mut settings = ide_core::settings::Settings::default();
        settings.languages.java.gradle.user_home = home.display().to_string();
        let cancel = ide_core::CancellationToken::new();
        let builds = library_builds(&root, &root.join("cache"), &root.join("config"), settings, &cancel);
        let (send, mut batches) = tokio::sync::mpsc::unbounded_channel();
        let (release, reply) = tokio::sync::oneshot::channel();
        let groups = Channel::new(move |batch| {
            let _ = send.send(batch);
        });
        let scan = stream_build_libraries(builds, async { reply.await.unwrap() }, &cancel, groups);
        let check = async {
            let first = tokio::time::timeout(std::time::Duration::from_secs(3), batches.recv())
                .await
                .expect("known dependencies should arrive before the server replies")
                .unwrap();
            assert_eq!(first.len(), 1);
            assert_eq!(first[0].name, "Gradle: g:lib:1");
            release.send(std::collections::HashMap::from([(root, vec![selected])])).unwrap();
        };
        let (result, ()) = tokio::join!(scan, check);
        let result = result.unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].name, "Gradle: g:lib:2");
        assert!(batches.try_recv().is_err(), "do not append the selected version to the provisional batch");
    }

    #[test]
    fn external_libraries_use_workspace_members_gradle_reports() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        let member = root.join("member");
        let cache = root.join("cache");
        let config = root.join("config");
        std::fs::create_dir_all(&member).unwrap();
        std::fs::write(member.join("build.gradle"), "dependencies { implementation 'g:example' }").unwrap();
        ide_workspace::workspace::Workspace::save(&root, "Workspace", vec![member.clone()], true).unwrap();
        let home = root.join("gradle-home");
        ide_workspace::SettingsStore::load(&config, Some(&member))
            .set(ide_workspace::SettingsScope::Project, "languages.java.gradle.userHome", serde_json::json!(home))
            .unwrap();
        let dir = home.join("caches/modules-2/files-2.1/g/example/1/abc");
        std::fs::create_dir_all(&dir).unwrap();
        let jar = dir.join("example-1.jar");
        std::fs::write(&jar, "").unwrap();
        let cancel = ide_core::CancellationToken::new();
        let builds = || library_builds(&root, &cache, &config, Default::default(), &cancel);
        let paths = std::collections::HashMap::from([(member.clone(), vec![jar])]);
        let groups = build_libraries(&builds(), &paths, &cancel);
        assert!(groups.iter().any(|g| g.name == "Gradle: g:example:1"), "{groups:?}");

        let build = ide_build::gradle::load(&member).unwrap();
        let report = ide_build::GradleReport {
            project: ":".into(),
            configuration: "runtimeClasspath".into(),
            dependencies: vec![ide_build::GradleDependency {
                group: "g".into(),
                name: "example".into(),
                selected: Some("1".into()),
                ..Default::default()
            }],
        };
        let member_cache = cache.join(crate::project::project_key(&member));
        std::fs::create_dir_all(&member_cache).unwrap();
        ide_build::save_gradle_report(&member, &member_cache, &build, &report).unwrap();
        let groups = build_libraries(&builds(), &Default::default(), &cancel);
        assert!(groups.iter().any(|g| g.name == "Gradle: g:example:1"), "{groups:?}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn project_libraries_skip_excluded_folders_without_reopen() {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let root = base.join("project");
        for dir in ["", "scratch/clone"] {
            let package = root.join(dir);
            std::fs::create_dir_all(package.join("lib/classes")).unwrap();
            std::fs::write(package.join(".classpath"), r#"<classpath><classpathentry kind="lib" path="lib/classes"/></classpath>"#).unwrap();
        }
        let host = Host::new(HostConfig { local_data_dir: base.join("local"), ..HostConfig::for_test(&base) });
        host.trust.decide(&root, true, false).unwrap();
        host.open_project("main", &root).unwrap();
        let listed = |groups: &[ide_sdk::libraries::LibraryGroup]| -> Vec<PathBuf> {
            groups.iter().flat_map(|g| &g.roots).map(|r| r.path.0.clone()).collect()
        };

        let before = sdk_project_libraries(&host, "main", RequestId(1), Channel::new(|_| {})).await.unwrap();
        assert!(listed(&before).iter().any(|p| p.starts_with(root.join("scratch"))), "{before:?}");

        host.project("main")
            .unwrap()
            .settings
            .set(ide_workspace::SettingsScope::Project, "projectStructure.excluded", serde_json::json!(["scratch"]))
            .unwrap();
        let after = listed(&sdk_project_libraries(&host, "main", RequestId(2), Channel::new(|_| {})).await.unwrap());
        assert!(after.contains(&root.join("lib/classes")), "{after:?}");
        assert!(!after.iter().any(|p| p.starts_with(root.join("scratch"))), "{after:?}");

        let settings = &host.project("main").unwrap().settings;
        settings
            .set(ide_workspace::SettingsScope::Project, "projectStructure.excluded", serde_json::json!([]))
            .unwrap();
        let back = listed(&sdk_project_libraries(&host, "main", RequestId(3), Channel::new(|_| {})).await.unwrap());
        assert!(back.iter().any(|p| p.starts_with(root.join("scratch"))), "{back:?}");
        settings.set(ide_workspace::SettingsScope::Project, "files.exclude", serde_json::json!(["scratch"])).unwrap();
        let files = listed(&sdk_project_libraries(&host, "main", RequestId(4), Channel::new(|_| {})).await.unwrap());
        assert!(files.contains(&root.join("lib/classes")), "{files:?}");
        assert!(!files.iter().any(|p| p.starts_with(root.join("scratch"))), "{files:?}");
        host.close_project("main");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn project_libraries_follow_detected_roots_written_without_a_new_epoch() {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let root = base.join("project");
        for dir in ["", "scratch/clone"] {
            std::fs::create_dir_all(root.join(dir).join("lib/classes")).unwrap();
            std::fs::write(root.join(dir).join(".classpath"), r#"<classpath><classpathentry kind="lib" path="lib/classes"/></classpath>"#).unwrap();
        }
        let host = Host::new(HostConfig { local_data_dir: base.join("local"), ..HostConfig::for_test(&base) });
        host.trust.decide(&root, true, false).unwrap();
        host.open_project("main", &root).unwrap();
        let project = host.project("main").unwrap();
        let (generation, matcher) = project.excluded_dirs(&project.settings.effective());
        let again = project.excluded_dirs(&project.settings.effective());
        assert_eq!(again.0, generation);
        assert!(std::sync::Arc::ptr_eq(&again.1, &matcher));
        let listed = |groups: Vec<ide_sdk::libraries::LibraryGroup>| -> Vec<PathBuf> {
            groups.into_iter().flat_map(|g| g.roots).map(|r| r.path.0).collect()
        };
        let before = listed(sdk_project_libraries(&host, "main", RequestId(1), Channel::new(|_| {})).await.unwrap());
        assert!(before.iter().any(|p| p.starts_with(root.join("scratch"))), "{before:?}");

        // A watcher batch bumps the scan epoch before it writes the detected roots.
        project.detected_roots.write().push(ide_workspace::SourceFolder {
            path: "scratch".into(),
            kind: ide_workspace::roots::RootKind::Excluded,
            detected_from: Some("build.gradle".into()),
        });
        let after = listed(sdk_project_libraries(&host, "main", RequestId(2), Channel::new(|_| {})).await.unwrap());
        assert!(after.contains(&root.join("lib/classes")), "{after:?}");
        assert!(!after.iter().any(|p| p.starts_with(root.join("scratch"))), "{after:?}");
        assert_ne!(project.excluded_dirs(&project.settings.effective()).0, generation);
        host.close_project("main");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn excluded_folders_follow_a_pom_edit() {
        use std::time::{Duration, Instant};
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let root = base.join("project");
        std::fs::create_dir_all(root.join("a/child/target")).unwrap();
        std::fs::write(root.join("a/pom.xml"), "<project/>").unwrap();
        std::fs::write(root.join("a/child/pom.xml"), "<project/>").unwrap();
        let host = Host::new(HostConfig { local_data_dir: base.join("local"), ..HostConfig::for_test(&base) });
        host.trust.decide(&root, true, false).unwrap();
        host.open_project("main", &root).unwrap();
        let project = host.project("main").unwrap();
        project
            .settings
            .set(
                ide_workspace::SettingsScope::Project,
                "languages.java.maven.unlinkedProjects",
                serde_json::json!(["a/pom.xml"]),
            )
            .unwrap();
        // Only the detected build output, not the default `**/target`.
        project.settings.set(ide_workspace::SettingsScope::Project, "files.exclude", serde_json::json!([])).unwrap();
        let excluded = || {
            let (_, matcher) = project.excluded_dirs(&project.settings.effective());
            crate::project::is_excluded_dir(&root, &matcher, &root.join("a/child/target"))
        };
        assert!(excluded(), "`child` is linked: its build output is excluded");

        // `child` becomes a module of the unlinked project: its folders are no longer excluded.
        // Written once the watcher is up, as the other watcher tests do.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        std::fs::write(root.join("a/pom.xml"), "<project><modules><module>child</module></modules></project>").unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while excluded() {
            assert!(Instant::now() < deadline, "the exclusions kept the old POM");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        host.close_project("main");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_member_excluded_in_its_own_window_reloads_the_workspace_window() {
        use std::time::{Duration, Instant};
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let (root, nested) = (base.join("app"), base.join("app/mod"));
        for dir in [&root, &nested, &nested.join("scratch")] {
            std::fs::create_dir_all(dir.join("lib/classes")).unwrap();
            std::fs::write(dir.join(".classpath"), r#"<classpath><classpathentry kind="lib" path="lib/classes"/></classpath>"#).unwrap();
        }
        ide_workspace::workspace::Workspace::attach(&root, "app", vec![root.clone(), nested.clone()]).unwrap();
        use std::sync::Arc;
        let reloads = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = reloads.clone();
        let sink_for = move |window: &str| -> ide_core::event::SharedSink {
            let (seen, window) = (seen.clone(), window.to_owned());
            Arc::new(move |e: ide_core::IdeEvent| {
                if matches!(e, ide_core::IdeEvent::ProjectRootsChanged { .. }) {
                    seen.lock().unwrap().push(window.clone());
                }
            })
        };
        let host = Host::new(HostConfig {
            sink_for: Box::new(sink_for),
            local_data_dir: base.join("local"),
            ..HostConfig::for_test(&base)
        });
        for dir in [&root, &nested] {
            host.trust.decide(dir, true, false).unwrap();
        }
        host.open_project("a", &root).unwrap();
        host.open_project("b", &nested).unwrap();
        reloads.lock().unwrap().clear();

        crate::ops::project::set_settings(
            &host,
            "b",
            ide_workspace::SettingsScope::Project,
            "projectStructure.excluded",
            r#"["scratch"]"#,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !reloads.lock().unwrap().iter().any(|w| w == "a") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(reloads.lock().unwrap().iter().any(|w| w == "a"), "{:?}", reloads.lock().unwrap());
        let groups = sdk_project_libraries(&host, "a", RequestId(1), Channel::new(|_| {})).await.unwrap();
        let listed: Vec<PathBuf> = groups.iter().flat_map(|g| &g.roots).map(|r| r.path.0.clone()).collect();
        assert!(!listed.iter().any(|p| p.starts_with(nested.join("scratch"))), "{listed:?}");
        host.close_project("a");
        host.close_project("b");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn project_libraries_skip_folders_a_nested_workspace_project_excludes() {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let (root, nested) = (base.join("app"), base.join("app/mod"));
        for dir in [&root, &nested, &nested.join("scratch")] {
            std::fs::create_dir_all(dir.join("lib/classes")).unwrap();
            std::fs::write(dir.join(".classpath"), r#"<classpath><classpathentry kind="lib" path="lib/classes"/></classpath>"#).unwrap();
        }
        std::fs::create_dir_all(nested.join(".openidea")).unwrap();
        std::fs::write(nested.join(".openidea/settings.toml"), "[projectStructure]\nexcluded = [\"scratch\"]\n")
            .unwrap();
        ide_workspace::workspace::Workspace::attach(&root, "app", vec![root.clone(), nested.clone()]).unwrap();
        let host = Host::new(HostConfig { local_data_dir: base.join("local"), ..HostConfig::for_test(&base) });
        for dir in [&root, &nested] {
            host.trust.decide(dir, true, false).unwrap();
        }
        host.open_project("main", &root).unwrap();

        let groups = sdk_project_libraries(&host, "main", RequestId(1), Channel::new(|_| {})).await.unwrap();
        let listed: Vec<PathBuf> = groups.iter().flat_map(|g| &g.roots).map(|r| r.path.0.clone()).collect();
        assert!(listed.contains(&nested.join("lib/classes")), "{listed:?}");
        assert!(!listed.iter().any(|p| p.starts_with(nested.join("scratch"))), "{listed:?}");
        host.close_project("main");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn watcher_invalidates_cached_java_source_scan_for_nested_java_file() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        let root = base.join("project");
        std::fs::create_dir_all(root.join("src/com")).unwrap();

        let jdk = base.join("jdk21");
        std::fs::create_dir_all(jdk.join("bin")).unwrap();
        std::fs::write(jdk.join("release"), "JAVA_VERSION=\"21.0.1\"\n").unwrap();
        let java_bin = jdk.join("bin/java");
        std::fs::write(&java_bin, "#!/bin/sh\necho 'openjdk version \"21.0.1\"' >&2\n").unwrap();
        std::fs::set_permissions(&java_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let host = Host::new(HostConfig { local_data_dir: base.join("local"), ..HostConfig::for_test(&base) });
        host.trust.decide(&root, true, false).unwrap();
        host.open_project("main", &root).unwrap();
        host.project("main")
            .unwrap()
            .settings
            .set(
                ide_workspace::SettingsScope::Project,
                "languages.java.jdk",
                serde_json::to_value(jdk.to_string_lossy().as_ref()).unwrap(),
            )
            .unwrap();

        // Initially no `.java` files exist; `has_java_sources` caches `false` under the active watcher.
        let initial = sdk_project_libraries(&host, "main", RequestId(1), Channel::new(|_| {})).await.unwrap();
        assert!(!initial.iter().any(|g| g.kind == "jdk"), "{initial:?}");

        // Create a `.java` file two levels down (`src/com/App.java` — `root`'s mtime is unchanged).
        std::fs::write(root.join("src/com/App.java"), "class App {}").unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut found_jdk = false;
        let mut req = 2u32;
        while Instant::now() < deadline {
            let groups = sdk_project_libraries(&host, "main", RequestId(req), Channel::new(|_| {})).await.unwrap();
            req += 1;
            if groups.iter().any(|g| g.kind == "jdk") {
                found_jdk = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(found_jdk, "watcher should invalidate cached has_java_sources for nested .java creation");
        host.close_project("main");
    }
}

ide_command::domain!(
    sdk:
    sdk_detect,
    sdk_inspect,
    sdk_jdk_at,
    sdk_locate_tools,
    sdk_project_libraries,
);
