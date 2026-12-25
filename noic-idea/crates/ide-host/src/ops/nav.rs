use super::{blocking, library_files};
use crate::Host;
use crate::Project;
use ide_command::command;
use ide_core::{DocId, IdeResult, IpcPath, Location, Pos};
use ide_index::{ExtensionCount, FileMatch, IndexStatus, SymbolFilter, SymbolMatch};
use ide_language::{CSS_VARIABLE, FileReference, WebReference};
use ide_workspace::file_refs::{self, PathCompletion};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::{Path, PathBuf};

/// A web reference no language server resolves and where it points: `class="card"` →
/// `.card` selectors, `id` → `#id` selectors, `href="#top"` → the element, `var(--x)` →
/// `--x:` declarations.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WebGoto {
    pub reference: WebReference,
    pub targets: Vec<Location>,
}

const MAX_WEB_TARGETS: usize = 200;

/// A custom property declaration (`--accent: #3b82f6`), for `var(--…)` completion and hover.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CssVariable {
    pub name: String,
    /// The declared value, whitespace collapsed.
    pub value: Option<String>,
    pub location: Location,
}

const MAX_CSS_VARIABLES: usize = 5000;

/// The project root and its resource roots (served at `/`), for file references.
fn reference_roots(project: &Project) -> (PathBuf, Vec<PathBuf>) {
    let resources = project.roots().resource_dirs().iter().map(|d| project.root.join(d)).collect();
    (project.root.clone(), resources)
}

/// The folders a web server answers `/` with: the Web facets' content folders, else the one
/// Eclipse's deployment assembly or a `WEB-INF/web.xml` marks.
fn web_content_roots(project: &Project) -> Vec<PathBuf> {
    let configured: Vec<String> = project.settings.read_effective(|s| {
        s.project_structure
            .facets
            .iter()
            .filter(|f| f.kind == "web")
            .map(ide_core::settings::FacetConfig::web_dir)
            .filter(|d| !d.trim().is_empty())
            .collect()
    });
    if configured.is_empty() {
        return ide_workspace::roots::eclipse::web_root(&project.root)
            .map(|web| vec![project.root.join(web)])
            .unwrap_or_default();
    }
    configured.iter().map(|d| project.root.join(d)).collect()
}

#[command(trust = always)]
pub fn index_status(host: &Host, window: &str) -> IdeResult<IndexStatus> {
    Ok(host.project(window)?.index.status())
}

#[command(trust = always)]
pub fn index_set_paused(host: &Host, window: &str, id: ide_core::TaskId, paused: bool) -> IdeResult<()> {
    host.project(window)?.index.set_scan_paused(id, paused);
    Ok(())
}

#[command(trust = always)]
pub fn index_file_extensions(host: &Host, window: &str) -> IdeResult<Vec<ExtensionCount>> {
    // Most common first.
    Ok(host.project(window)?.index.file_extensions())
}

#[command(trust = always)]
pub async fn find_files(host: &Host, window: &str, query: String, limit: u32) -> IdeResult<Vec<FileMatch>> {
    let project = host.project(window)?;
    blocking(move || Ok(project.index.find_files(&query, limit as usize))).await
}

/// Entries of the library archives among `roots` (`<archive>!`, or a folder inside one such as the
/// JDK's `src.zip!/java.base`) matching a Files query, scored like project files: up to `limit` other
/// files, then up to `limit` `.class` entries.
#[command(trust = always)]
pub async fn find_library_files(
    host: &Host,
    window: &str,
    roots: Vec<IpcPath>,
    query: String,
    limit: u32,
) -> IdeResult<Vec<FileMatch>> {
    let project = host.project(window)?;
    blocking(move || {
        let roots: Vec<PathBuf> = roots.into_iter().map(PathBuf::from).collect();
        Ok(library_files::find(&project.library_files, &roots, &query, limit as usize))
    })
    .await
}

#[command(trust = always)]
pub async fn find_files_named(host: &Host, window: &str, name: String) -> IdeResult<Vec<IpcPath>> {
    let project = host.project(window)?;
    blocking(move || Ok(project.index.files_named(&name).into_iter().map(Into::into).collect())).await
}

/// The files of a custom scope (`file:src//*.ts`), for the Project view's scope panes.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScopeFiles {
    pub paths: Vec<IpcPath>,
    /// More files than `limit` matched; `paths` holds the first ones.
    pub truncated: bool,
}

#[command(trust = always)]
pub async fn scope_files(host: &Host, window: &str, pattern: String, limit: u32) -> IdeResult<ScopeFiles> {
    let project = host.project(window)?;
    blocking(move || {
        let mask = ide_search::FileMask::new(&[], &project.search_excludes())?;
        let scope = ide_search::SearchScope::Pattern { pattern };
        let mut files =
            ide_search::scope_files(&project.root, &scope, &mask, None, &ide_core::CancellationToken::new())?;
        files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        let truncated = files.len() > limit as usize;
        files.truncate(limit as usize);
        Ok(ScopeFiles { paths: files.into_iter().map(|f| f.path.into()).collect(), truncated })
    })
    .await
}

/// Folders holding indexed files, for `@` references.
#[command(trust = always)]
pub async fn find_dirs(host: &Host, window: &str, query: String, limit: u32) -> IdeResult<Vec<FileMatch>> {
    let project = host.project(window)?;
    blocking(move || Ok(project.index.find_dirs(&query, limit as usize))).await
}

#[command(trust = always)]
pub async fn find_symbols(
    host: &Host,
    window: &str,
    query: String,
    filter: SymbolFilter,
    limit: u32,
) -> IdeResult<Vec<SymbolMatch>> {
    let project = host.project(window)?;
    blocking(move || Ok(project.index.find_symbols(&query, filter, limit as usize))).await
}

/// Index symbols named exactly one of `names` inside `within` (an agent task's folder).
#[command(trust = always)]
pub async fn find_symbols_named(
    host: &Host,
    window: &str,
    names: Vec<String>,
    within: IpcPath,
) -> IdeResult<Vec<SymbolMatch>> {
    // At most `SYMBOLS_PER_NAME` each: every name an agent reply shows, in one lookup.
    const SYMBOLS_PER_NAME: usize = 50;
    let project = host.project(window)?;
    blocking(move || Ok(project.index.symbols_named_any(&names, &PathBuf::from(within), SYMBOLS_PER_NAME))).await
}

#[command(trust = always)]
pub fn mark_recent(host: &Host, window: &str, path: PathBuf) -> IdeResult<()> {
    host.project(window)?.index.mark_recent(&path);
    Ok(())
}

#[command(trust = always)]
pub fn remove_recent(host: &Host, window: &str, path: PathBuf) -> IdeResult<()> {
    host.project(window)?.index.remove_recent(&path);
    Ok(())
}

/// Recently opened files, most recent first (⌘E).
#[command(trust = always)]
pub fn recent_files(host: &Host, window: &str) -> IdeResult<Vec<ide_core::IpcPath>> {
    Ok(host.project(window)?.index.recent_files().into_iter().map(Into::into).collect())
}

/// The web reference at `pos` of `doc` and its targets; `None` when there is no reference.
#[command(trust = always)]
pub async fn web_goto(host: &Host, window: &str, doc: DocId, pos: Pos) -> IdeResult<Option<WebGoto>> {
    let project = host.project(window)?;
    let syntax = host.syntax();
    blocking(move || {
        let snap = project.documents.snapshot(doc)?;
        if snap.large {
            return Ok(None);
        }
        let Some(reference) = syntax.web_reference_at(&snap.language, &snap.text, pos) else { return Ok(None) };
        let here = |range| Location { path: snap.path.clone(), range, uri: None };
        let targets = match reference.symbol() {
            None => syntax.web_anchors(&snap.language, &snap.text, &reference.name).into_iter().map(here).collect(),
            Some((name, kind)) => {
                // The open document from its (possibly unsaved) text, other files from the index.
                let mut targets: Vec<Location> = syntax
                    .web_definitions(&snap.language, &snap.text)
                    .into_iter()
                    .filter(|t| t.name == name && t.kind == kind)
                    .map(|t| here(t.range))
                    .collect();
                targets.extend(
                    project
                        .index
                        .symbols_named(&name, Some(kind), MAX_WEB_TARGETS)
                        .into_iter()
                        .filter(|m| *m.path != *snap.path)
                        .map(|m| Location { path: m.path, range: m.range, uri: None }),
                );
                targets
            }
        };
        Ok(Some(WebGoto { reference, targets }))
    })
    .await
}

/// Custom properties declared in `doc` (from its current text, first) and in the project's
/// other stylesheets (from the index, so kept up to date as files change).
#[command(trust = always)]
pub async fn web_css_variables(host: &Host, window: &str, doc: DocId) -> IdeResult<Vec<CssVariable>> {
    let project = host.project(window)?;
    let syntax = host.syntax();
    blocking(move || {
        let snap = project.documents.snapshot(doc)?;
        let own = if snap.large { Vec::new() } else { syntax.web_definitions(&snap.language, &snap.text) };
        let mut out: Vec<CssVariable> = own
            .into_iter()
            .filter(|t| t.kind == CSS_VARIABLE)
            .map(|t| CssVariable {
                name: t.name,
                value: t.container,
                location: Location { path: snap.path.clone(), range: t.range, uri: None },
            })
            .collect();
        out.extend(
            project
                .index
                .symbols_prefixed("--", CSS_VARIABLE, MAX_CSS_VARIABLES)
                .into_iter()
                .filter(|m| *m.path != *snap.path)
                .map(|m| CssVariable {
                    name: m.name,
                    value: m.container,
                    location: Location { path: m.path, range: m.range, uri: None },
                }),
        );
        Ok(out)
    })
    .await
}

/// Index definitions named `name` within the roots `from` may navigate into (its own root
/// plus its configured dependencies).
#[command(trust = always)]
pub async fn nav_index_definitions(
    host: &Host,
    window: &str,
    name: String,
    from: IpcPath,
) -> IdeResult<Vec<SymbolMatch>> {
    // The cross-root answer when the language server cannot resolve an import into an attached
    // dependency project. `from`'s own root is left out: the server sees it, so a name it could
    // not resolve there is not answered by every declaration that happens to share it (any `save`
    // for `repo.save()`).
    let project = host.project(window)?;
    blocking(move || {
        let roots = crate::project::navigation_roots(&project, &from);
        let Some((_own, roots)) = roots.split_first() else { return Ok(Vec::new()) };
        if roots.is_empty() {
            return Ok(Vec::new());
        }
        // Filter inside the index: a cap applied before the root filter can fill with
        // own-root matches and evict the dependency roots entirely.
        Ok(project.index.symbols_named_within(&name, None, roots, 500))
    })
    .await
}

/// The existing file or directory a path written in `from` names (`href`, `url()`, a string literal).
#[command(trust = always)]
pub async fn fs_resolve_reference(
    host: &Host,
    window: &str,
    from: IpcPath,
    value: String,
) -> IdeResult<Option<IpcPath>> {
    let project = host.project(window).ok();
    blocking(move || {
        // A `/`-rooted path is what the server serves: in a web project that is the web content
        // folder, before the project root and the resource folders (#8975: a JSP
        // `<jsp:include page="/jsp/a.jsp"/>` names a file under `WebRoot/`).
        if value.starts_with('/')
            && let Some(project) = project.as_deref()
            && let Some(path) =
                web_content_roots(project).iter().find_map(|web| file_refs::resolve_served(&value, web, &from))
        {
            return Ok(Some(path.into()));
        }
        let (root, resources) = project.as_deref().map(reference_roots).unzip();
        let resources = resources.unwrap_or_default();
        Ok(file_refs::resolve(&value, &from, root.as_deref(), &resources).map(Into::into))
    })
    .await
}

/// The file `path` names elsewhere in the project when it reaches it through a symlink: a
/// workspace package a language server links through `node_modules`. `None` for other paths.
#[command(trust = always)]
pub async fn fs_real_project_path(host: &Host, window: &str, path: IpcPath) -> IdeResult<Option<IpcPath>> {
    let Ok(project) = host.project(window) else { return Ok(None) };
    let root = project.root.clone();
    blocking(move || Ok(real_project_path(&path, &root).map(Into::into))).await
}

/// Only for paths spelled under the (canonical) project `root`: shares and other paths are not probed.
fn real_project_path(path: &Path, root: &Path) -> Option<PathBuf> {
    if !path.starts_with(root) || ide_core::network_path::is_network_path(path) {
        return None;
    }
    let real = dunce::canonicalize(path).ok()?;
    (real != path && real.starts_with(root)).then_some(real)
}

/// The file whose folder a path typed in `doc` resolves against.
#[command(trust = always)]
pub async fn nav_document_file(host: &Host, window: &str, doc: DocId) -> IdeResult<Option<IpcPath>> {
    let project = host.project(window)?;
    blocking(move || Ok(project.documents.snapshot(doc).ok().map(|snap| snap.path))).await
}

/// Files and folders that continue `prefix`, a path being typed in `from`.
#[command(trust = always)]
pub async fn path_completions(
    host: &Host,
    window: &str,
    from: IpcPath,
    prefix: String,
) -> IdeResult<Vec<PathCompletion>> {
    let project = host.project(window).ok();
    blocking(move || {
        let (root, resources) = project.as_deref().map(reference_roots).unzip();
        let resources = resources.unwrap_or_default();
        Ok(file_refs::complete(&prefix, &from, root.as_deref(), &resources))
    })
    .await
}

/// Paths in an HTML document or stylesheet that name no existing file.
#[command(trust = always)]
pub async fn web_unresolved_references(host: &Host, window: &str, doc: DocId) -> IdeResult<Vec<FileReference>> {
    let project = host.project(window)?;
    let syntax = host.syntax();
    blocking(move || {
        let snap = project.documents.snapshot(doc)?;
        if snap.large {
            return Ok(Vec::new());
        }
        let (root, resources) = reference_roots(&project);
        Ok(syntax
            .web_file_references(&snap.language, &snap.text)
            .into_iter()
            .filter(|r| {
                file_refs::is_file_reference(&r.value)
                    && !file_refs::path_part(&r.value).is_empty()
                    && file_refs::resolve(&r.value, &snap.path, Some(&root), &resources).is_none()
            })
            .collect())
    })
    .await
}

ide_command::domain!(
    nav:
    find_dirs,
    find_files,
    find_files_named,
    find_library_files,
    find_symbols,
    find_symbols_named,
    fs_real_project_path,
    fs_resolve_reference,
    index_file_extensions,
    index_status,
    index_set_paused,
    mark_recent,
    nav_document_file,
    nav_index_definitions,
    path_completions,
    recent_files,
    remove_recent,
    scope_files,
    web_css_variables,
    web_goto,
    web_unresolved_references,
);

#[cfg(all(test, unix))]
mod real_project_path_tests {
    use super::*;

    #[test]
    fn links_through_symlinks_resolve_to_the_file_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("repo");
        let core = root.join("packages/core");
        std::fs::create_dir_all(&core).unwrap();
        std::fs::write(core.join("_colors.scss"), "").unwrap();
        std::fs::create_dir_all(root.join("node_modules/@scope")).unwrap();
        std::os::unix::fs::symlink(&core, root.join("node_modules/@scope/core")).unwrap();
        std::os::unix::fs::symlink(root.join("node_modules/@scope/core"), root.join("node_modules/again")).unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.scss"), "").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("node_modules/ext")).unwrap();

        let real = |p: &Path| real_project_path(p, &root);
        let colors = Some(core.join("_colors.scss"));
        assert_eq!(real(&root.join("node_modules/@scope/core/_colors.scss")), colors);
        assert_eq!(real(&root.join("node_modules/again/_colors.scss")), colors, "nested links");
        assert_eq!(real(&core.join("_colors.scss")), None, "already the file itself");
        assert_eq!(real(&root.join("node_modules/ext/a.scss")), None, "resolves outside the project");
        assert_eq!(real(&root.join("node_modules/@scope/core/missing.scss")), None);
        assert_eq!(real(&outside.join("a.scss")), None, "outside the project");
    }
}
