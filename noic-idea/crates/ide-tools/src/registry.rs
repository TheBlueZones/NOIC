//! The installable tools, keyed by the server / adapter `name` used in
//! `languages/*.toml`.

use crate::platform::{Arch, AssetRule, Os, any_arch, rule};
use serde::Serialize;
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    LanguageServer,
    Debugger,
    /// Loaded into another tool's process, e.g. a jdtls agent.
    Plugin,
    Formatter,
    /// A command the IDE itself runs, e.g. the Dev Containers CLI.
    Cli,
}

/// Where release archives come from.
#[derive(Clone, Copy, Debug)]
pub enum ReleaseSource {
    /// One pinned archive, verified against its SHA-256 before extraction.
    Fixed { version: &'static str, url: &'static str, sha256: &'static str },
    /// Latest GitHub release of `owner/repo`; assets plus links in the release notes.
    GitHub { repo: &'static str },
    /// Assets from a specific GitHub release tag.
    GitHubTag { repo: &'static str, tag: &'static str },
    /// `api.releases.hashicorp.com` product.
    HashiCorp { product: &'static str },
    /// Latest Eclipse JDT LS milestone tarball from download.eclipse.org.
    EclipseJdtls,
    /// Latest version of a VS Code extension (`.vsix`) on open-vsx.org.
    OpenVsx { namespace: &'static str, extension: &'static str },
    /// Latest release of a Maven Central artifact (the `.jar` itself).
    MavenCentral { group: &'static str, artifact: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub enum Method {
    /// An app-owned plugin jar, materialized without a network download.
    Bundled { filename: &'static str, version: &'static str, bytes: &'static [u8] },
    /// `rustup component add <component>`.
    Rustup { component: &'static str },
    /// npm / pnpm packages installed into `<tools>/node_modules`; the first is the primary one.
    Npm { packages: &'static [&'static str] },
    /// `go install <module>` with `GOBIN=<tools>/<name>/bin`.
    Go { module: &'static str },
    /// A private virtualenv at `<tools>/<name>/venv` (uv when available).
    PipVenv { package: &'static str },
    /// `python3 -m pip install --user <package>`; detected by importing `module`.
    PipUser { package: &'static str, module: &'static str },
    /// A pure-Python package unpacked into `<tools>/<name>/lib` (`pip install --target`,
    /// universal wheel), put on `PYTHONPATH` of whichever interpreter runs it.
    PipTarget { package: &'static str, module: &'static str },
    /// `gem install` into `<tools>/<name>/gems`, launched through `GEM_HOME` wrappers in `bin/`.
    Gem { gem: &'static str },
    /// `gem install <gem>` into the active Ruby (the project's, installed from a project window),
    /// launched through that Ruby's own executables. For tools that re-launch themselves under
    /// Bundler (ruby-lsp), which breaks in a gem home under a path with spaces
    /// (`~/Library/Application Support`: Bundler `exec`s a lone path string, and Ruby splits it).
    GemActive { gem: &'static str },
    /// `dotnet tool install --tool-path <tools>/<name>/tool <package>`, launched
    /// through `DOTNET_ROOT` wrappers in `bin/`. `prerelease` installs the newest version,
    /// prerelease or not, for packages that publish no stable one; `min_sdk` is the lowest
    /// .NET SDK major that can install the package (0: any).
    DotnetTool { package: &'static str, prerelease: bool, min_sdk: u32 },
    /// Platform archive download into `<tools>/<name>/`.
    Release { source: ReleaseSource, assets: &'static [AssetRule], locate: &'static [&'static str] },
}

impl Method {
    pub fn label(&self) -> &'static str {
        match self {
            Method::Bundled { .. } => "Bundled",
            Method::Rustup { .. } => "rustup",
            Method::Npm { .. } => "npm",
            Method::Go { .. } => "go install",
            Method::Gem { .. } => "gem",
            Method::GemActive { .. } => "gem (project Ruby)",
            Method::DotnetTool { .. } => "dotnet tool",
            Method::PipVenv { .. } => "pip (virtualenv)",
            Method::PipUser { .. } => "pip --user",
            Method::PipTarget { .. } => "pip (private copy)",
            Method::Release { source: ReleaseSource::HashiCorp { .. }, .. } => "HashiCorp release",
            Method::Release { source: ReleaseSource::EclipseJdtls, .. } => "Eclipse download",
            Method::Release { source: ReleaseSource::OpenVsx { .. }, .. } => "Open VSX",
            Method::Release { source: ReleaseSource::MavenCentral { .. }, .. } => "Maven Central",
            Method::Release { source: ReleaseSource::Fixed { .. }, .. } => "Verified download",
            Method::Release { .. } => "GitHub release",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ToolSpec {
    pub name: &'static str,
    pub display: &'static str,
    pub kind: ToolKind,
    /// Executables provided; the first is the one launched by the IDE. A `.jar`
    /// is a plugin bundle loaded by another tool (copied to `bin/` under this name).
    pub commands: &'static [&'static str],
    pub method: Method,
    /// Used when the primary installer is unavailable.
    pub fallback: Option<Method>,
    /// Version query: a command (looked up next to the main binary first) and its args.
    pub version: Option<(&'static str, &'static [&'static str])>,
    pub homepage: &'static str,
    /// Runtimes the tool runs on, found on `PATH`: command and why it is needed.
    pub needs: &'static [(&'static str, &'static str)],
}

impl ToolSpec {
    pub fn asset_rules(&self) -> &'static [AssetRule] {
        match self.method {
            Method::Release { assets, .. } => assets,
            _ => &[],
        }
    }
}

use Arch::{Arm64, X64};
use Os::{Linux, Mac, Windows};
use ToolKind::{Cli, Debugger, Formatter, LanguageServer, Plugin};

const V: Option<(&str, &[&str])> = None;
const JAVA: &[(&str, &str)] = &[("java", "Java is required (https://adoptium.net)")];
const NODE: &[(&str, &str)] = &[("node", "Node.js is required (https://nodejs.org)")];
const fn ver(cmd: &'static str) -> Option<(&'static str, &'static [&'static str])> {
    Some((cmd, &["--version"]))
}

/// The TypeScript these npm servers load as a library (`tsserver.js`, `ts.server`):
/// TypeScript 7 (the native port) ships neither, and `@latest` resolves to it.
pub const TYPESCRIPT: &str = "typescript@6";

/// The CSS Modules tsserver plugin vtsls loads, at an exact version: a newer one comes with a
/// new pin here (the installed one then reads as missing and is offered again).
pub const CSS_MODULES_KIT: &str = "@css-modules-kit/ts-plugin@1.4.2";

/// The tsserver plugin for CSS in styled-components / emotion templates, pinned likewise.
pub const TYPESCRIPT_STYLED_PLUGIN: &str = "@styled/typescript-styled-plugin@1.1.1";

pub static TOOLS: &[ToolSpec] = &[
    ToolSpec {
        name: "prettier",
        display: "Prettier",
        kind: Formatter,
        commands: &["prettier"],
        method: Method::Npm { packages: &["prettier"] },
        fallback: None,
        version: ver("prettier"),
        needs: NODE,
        homepage: "https://prettier.io",
    },
    ToolSpec {
        name: "devcontainer",
        display: "Dev Containers CLI",
        kind: Cli,
        commands: &["devcontainer"],
        method: Method::Npm { packages: &["@devcontainers/cli"] },
        fallback: None,
        version: ver("devcontainer"),
        needs: NODE,
        homepage: "https://github.com/devcontainers/cli",
    },
    ToolSpec {
        name: "gh",
        display: "GitHub CLI",
        kind: Cli,
        commands: &["gh"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "cli/cli" },
            assets: &[
                rule(Mac, Arm64, "gh_*_macOS_arm64.zip"),
                rule(Mac, X64, "gh_*_macOS_amd64.zip"),
                rule(Linux, Arm64, "gh_*_linux_arm64.tar.gz"),
                rule(Linux, X64, "gh_*_linux_amd64.tar.gz"),
                rule(Windows, Arm64, "gh_*_windows_arm64.zip"),
                rule(Windows, X64, "gh_*_windows_amd64.zip"),
            ],
            locate: &["gh"],
        },
        fallback: None,
        version: ver("gh"),
        needs: &[],
        homepage: "https://cli.github.com",
    },
    ToolSpec {
        name: "bash-language-server",
        display: "Bash Language Server",
        kind: LanguageServer,
        commands: &["bash-language-server"],
        method: Method::Npm { packages: &["bash-language-server"] },
        fallback: None,
        version: ver("bash-language-server"),
        homepage: "https://github.com/bash-lsp/bash-language-server",
        needs: &[],
    },
    ToolSpec {
        name: "shuck",
        display: "shuck (Shell)",
        kind: LanguageServer,
        commands: &["shuck"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "ewhauser/shuck" },
            assets: &[
                rule(Mac, Arm64, "shuck-cli-aarch64-apple-darwin.tar.xz"),
                rule(Linux, Arm64, "shuck-cli-aarch64-unknown-linux-gnu.tar.xz"),
                rule(Linux, X64, "shuck-cli-x86_64-unknown-linux-gnu.tar.xz"),
                rule(Windows, X64, "shuck-cli-x86_64-pc-windows-msvc.zip"),
            ],
            locate: &["shuck"],
        },
        fallback: None,
        version: ver("shuck"),
        homepage: "https://github.com/ewhauser/shuck",
        needs: &[],
    },
    ToolSpec {
        name: "yaml-language-server",
        display: "YAML Language Server",
        kind: LanguageServer,
        commands: &["yaml-language-server"],
        method: Method::Npm { packages: &["yaml-language-server"] },
        fallback: None,
        version: V,
        homepage: "https://github.com/redhat-developer/yaml-language-server",
        needs: &[],
    },
    ToolSpec {
        name: "vscode-json-language-server",
        display: "JSON Language Server",
        kind: LanguageServer,
        commands: &["vscode-json-language-server"],
        method: Method::Npm { packages: &["vscode-langservers-extracted"] },
        fallback: None,
        version: V,
        homepage: "https://github.com/hrsh7th/vscode-langservers-extracted",
        needs: &[],
    },
    ToolSpec {
        name: "sqls",
        display: "sqls",
        kind: LanguageServer,
        commands: &["sqls"],
        // `go install` needs a C compiler (its Oracle driver uses cgo), which Windows hosts rarely
        // have: take the release build there and on Linux. Those are x64 only, and the macOS one
        // would need Rosetta, so the other hosts keep building it.
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "sqls-server/sqls" },
            assets: &[rule(Linux, X64, "sqls-linux-*.zip"), rule(Windows, X64, "sqls-windows-*.zip")],
            locate: &["sqls"],
        },
        fallback: Some(Method::Go { module: "github.com/sqls-server/sqls@latest" }),
        version: Some(("sqls", &["--version"])),
        homepage: "https://github.com/sqls-server/sqls",
        needs: &[],
    },
    ToolSpec {
        name: "marksman",
        display: "Marksman (Markdown)",
        kind: LanguageServer,
        commands: &["marksman"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "artempyanykh/marksman" },
            assets: &[
                any_arch(Mac, "marksman-macos"),
                rule(Linux, X64, "marksman-linux-x64"),
                rule(Linux, Arm64, "marksman-linux-arm64"),
                rule(Windows, X64, "marksman.exe"),
            ],
            locate: &["marksman"],
        },
        fallback: None,
        version: ver("marksman"),
        homepage: "https://github.com/artempyanykh/marksman",
        needs: &[],
    },
    ToolSpec {
        name: "taplo",
        display: "Taplo (TOML)",
        kind: LanguageServer,
        commands: &["taplo"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "tamasfe/taplo" },
            assets: &[
                rule(Mac, Arm64, "taplo-darwin-aarch64.gz"),
                rule(Mac, X64, "taplo-darwin-x86_64.gz"),
                rule(Linux, X64, "taplo-linux-x86_64.gz"),
                rule(Linux, Arm64, "taplo-linux-aarch64.gz"),
                rule(Windows, X64, "taplo-windows-x86_64.zip"),
                rule(Windows, Arm64, "taplo-windows-aarch64.zip"),
            ],
            locate: &["taplo"],
        },
        fallback: None,
        version: ver("taplo"),
        homepage: "https://taplo.tamasfe.dev",
        needs: &[],
    },
    ToolSpec {
        name: "jdtls",
        display: "Eclipse JDT Language Server",
        kind: LanguageServer,
        commands: &["jdtls"],
        method: Method::Release {
            source: ReleaseSource::EclipseJdtls,
            assets: &[
                any_arch(Mac, "jdt-language-server-*.tar.gz"),
                any_arch(Linux, "jdt-language-server-*.tar.gz"),
                any_arch(Windows, "jdt-language-server-*.tar.gz"),
            ],
            locate: &["jdtls", "jdtls.bat"],
        },
        fallback: None,
        version: V,
        homepage: "https://github.com/eclipse-jdtls/eclipse.jdt.ls",
        needs: &[],
    },
    ToolSpec {
        name: "java-analyzer",
        display: "java-analyzer",
        kind: LanguageServer,
        commands: &["java-analyzer"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "l0ng-ai/java-analyzer" },
            assets: &[
                rule(Mac, Arm64, "java-analyzer-macos-aarch64.gz"),
                rule(Mac, X64, "java-analyzer-macos-x86_64.gz"),
                rule(Linux, Arm64, "java-analyzer-linux-aarch64.gz"),
                rule(Linux, X64, "java-analyzer-linux-x86_64.gz"),
                rule(Windows, Arm64, "java-analyzer-windows-aarch64.zip"),
                rule(Windows, X64, "java-analyzer-windows-x86_64.zip"),
            ],
            locate: &["java-analyzer"],
        },
        fallback: None,
        version: ver("java-analyzer"),
        homepage: "https://github.com/l0ng-ai/java-analyzer",
        needs: &[],
    },
    ToolSpec {
        name: "java-debug",
        display: "Java Debugger (Microsoft java-debug)",
        kind: Debugger,
        commands: &["com.microsoft.java.debug.plugin.jar"],
        // The jdtls bundle from vscode-java-debug (java-debug itself is EPL-1.0).
        method: Method::Release {
            source: ReleaseSource::OpenVsx { namespace: "vscjava", extension: "vscode-java-debug" },
            assets: &[
                any_arch(Mac, "vscjava.vscode-java-debug-*.vsix"),
                any_arch(Linux, "vscjava.vscode-java-debug-*.vsix"),
                any_arch(Windows, "vscjava.vscode-java-debug-*.vsix"),
            ],
            locate: &["com.microsoft.java.debug.plugin-*.jar"],
        },
        fallback: None,
        version: V,
        homepage: "https://github.com/microsoft/java-debug",
        needs: &[],
    },
    ToolSpec {
        name: "lombok",
        display: "Lombok (jdtls agent)",
        kind: Plugin,
        commands: &["lombok.jar"],
        // Equinox removed getModuleClassLoader(boolean), breaking lombok.config lookup (lombok#4059);
        // ECJ 3.46.200 keeps the constructor call in a constructor's statements, which
        // @SneakyThrows / @NonNull must not wrap or precede (lombok#4089).
        // Builders on compact record constructors and @SneakyThrows on interface methods need the
        // patches in java/lombok/patches.
        // Return to Maven Central once an official release includes all of these fixes.
        // Source commit, build instructions and checksum: java/lombok/README.md.
        method: Method::Bundled {
            filename: "lombok-1.18.48-openidea.4.jar",
            version: "1.18.48-openidea.4",
            bytes: include_bytes!("../../../java/lombok/lombok-1.18.48-openidea.4.jar"),
        },
        fallback: None,
        version: V,
        homepage: "https://projectlombok.org",
        needs: &[],
    },
    ToolSpec {
        name: "lemminx",
        display: "LemMinX (XML)",
        kind: LanguageServer,
        commands: &["lemminx"],
        method: Method::Release {
            source: ReleaseSource::GitHub { repo: "redhat-developer/vscode-xml" },
            assets: &[
                rule(Mac, Arm64, "lemminx-osx-aarch_64.zip"),
                rule(Mac, X64, "lemminx-osx-x86_64.zip"),
                rule(Linux, X64, "lemminx-linux-x86_64.zip"),
                rule(Linux, Arm64, "lemminx-linux-aarch_64.zip"),
                rule(Windows, X64, "lemminx-win32.zip"),
            ],
            locate: &["lemminx-*"],
        },
        fallback: None,
        version: V,
        homepage: "https://github.com/eclipse/lemminx",
        needs: &[],
    },
    ToolSpec {
        name: "bash-debug",
        display: "Bash Debug",
        kind: Debugger,
        commands: &["bash-debug-adapter"],
        method: Method::Release {
            source: ReleaseSource::OpenVsx { namespace: "rogalmic", extension: "bash-debug" },
            assets: &[
                any_arch(Mac, "rogalmic.bash-debug-*.vsix"),
                any_arch(Linux, "rogalmic.bash-debug-*.vsix"),
                any_arch(Windows, "rogalmic.bash-debug-*.vsix"),
            ],
            locate: &["bashDebug.js"],
        },
        fallback: None,
        version: V,
        homepage: "https://github.com/rogalmic/vscode-bash-debug",
        needs: NODE,
    },
];

/// Plugin tools and the tool that loads them.
pub const PLUGIN_HOSTS: &[(&str, &str)] = &[("lombok", "jdtls")];
pub const LANGUAGE_CLIS: &[(&str, &str)] = &[];

pub fn find(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = TOOLS.iter().map(|t| t.name).collect();
        names.sort_unstable();
        let len = names.len();
        names.dedup();
        assert_eq!(names.len(), len);
    }

    #[test]
    fn registry_names_match_language_configs() {
        let langs = ide_language::LanguageRegistry::load(None).unwrap().all();
        let mut known = std::collections::HashSet::new();
        // The Unity debugger comes with Unity projects, apart from the C# debugger.
        known.insert(("unity-debug".to_owned(), "unity-debug".to_owned()));
        for l in &langs {
            for s in &l.language_servers {
                known.insert((s.name.clone(), s.command.clone()));
            }
            if let Some(d) = &l.debugger {
                known.insert((d.adapter.clone(), d.command.clone()));
            }
        }
        // The host selects the formatter of each file (Prettier, oxfmt, Biome or dprint) and runs its own CLIs.
        for t in TOOLS.iter().filter(|t| !matches!(t.kind, Plugin | Formatter | Cli)) {
            assert!(
                known.contains(&(t.name.to_string(), t.commands[0].to_string())),
                "{} / {} is not referenced by languages/*.toml",
                t.name,
                t.commands[0]
            );
        }
    }

    #[test]
    fn plugins_have_a_known_host() {
        for t in TOOLS.iter().filter(|t| t.kind == Plugin) {
            let host = PLUGIN_HOSTS.iter().find(|(p, _)| *p == t.name).map(|(_, h)| *h);
            assert!(host.and_then(find).is_some(), "{} has no known host", t.name);
        }
    }

    #[test]
    fn every_release_tool_covers_mac_linux_windows() {
        for t in TOOLS {
            // A platform without an asset installs through the fallback.
            if let Method::Release { assets, .. } = t.method
                && t.fallback.is_none()
            {
                for os in [Mac, Linux, Windows] {
                    assert!(assets.iter().any(|r| r.os == os), "{} has no {os:?} asset", t.name);
                }
            }
        }
    }

    /// sqls' release zips are x64 builds for Linux, macOS and Windows; macOS and arm64 hosts
    /// build it with `go install` instead.
    #[test]
    fn sqls_takes_the_release_build_on_x64_linux_and_windows() {
        use crate::platform::{Platform, select_asset};
        let spec = find("sqls").unwrap();
        assert!(matches!(spec.fallback, Some(Method::Go { .. })));
        let names = ["sqls-darwin-0.2.48.zip", "sqls-linux-0.2.48.zip", "sqls-windows-0.2.48.zip"];
        let pick = |os, arch| select_asset(&names, spec.asset_rules(), Platform { os, arch });
        assert_eq!(pick(Linux, X64), Some("sqls-linux-0.2.48.zip"));
        assert_eq!(pick(Windows, X64), Some("sqls-windows-0.2.48.zip"));
        assert_eq!(pick(Mac, Arm64), None);
        assert_eq!(pick(Mac, X64), None);
        assert_eq!(pick(Linux, Arm64), None);
    }

    #[test]
    fn helm_ls_picks_the_pinned_native_binary() {
        use crate::platform::{Platform, select_asset};
        let spec = find("helm-ls").unwrap();
        assert!(matches!(
            spec.method,
            Method::Release { source: ReleaseSource::GitHubTag { repo: "mrjosh/helm-ls", tag: "v0.5.4" }, .. }
        ));
        let releases = [
            (Mac, Arm64, "helm_ls_darwin_arm64"),
            (Mac, X64, "helm_ls_darwin_amd64"),
            (Linux, Arm64, "helm_ls_linux_arm64"),
            (Linux, X64, "helm_ls_linux_amd64"),
            (Windows, X64, "helm_ls_windows_amd64.exe"),
        ];
        let checksums = releases.map(|(_, _, name)| format!("{name}.sha256sum"));
        let names: Vec<_> = checksums.iter().map(String::as_str).chain(releases.map(|(_, _, name)| name)).collect();
        for (os, arch, name) in releases {
            assert_eq!(select_asset(&names, spec.asset_rules(), Platform { os, arch }), Some(name));
        }
    }

    /// The v263 kotlin-server-* release notes: the CLI distribution archives plus
    /// the VS Code extension and checksums; each platform must pick its native
    /// distribution and the aarch64 archive must never be picked on x64.
    #[test]
    fn kotlin_lsp_runs_its_launcher_rather_than_the_deprecated_wrapper() {
        let Method::Release { locate, .. } = &find("kotlin-lsp").unwrap().method else { unreachable!() };
        let names: Vec<String> = locate.iter().map(|n| n.to_string()).collect();
        let tmp = tempfile::tempdir().unwrap();
        // Current releases: `kotlin-lsp.sh` warns that it will go and execs `bin/intellij-server`.
        let current = tmp.path().join("current");
        let dist = current.join("kotlin-server-263.7084.0");
        std::fs::create_dir_all(dist.join("bin")).unwrap();
        std::fs::write(dist.join("kotlin-lsp.sh"), "").unwrap();
        std::fs::write(dist.join("bin/intellij-server"), "").unwrap();
        assert_eq!(crate::archive::locate(&current, &names), Some(dist.join("bin/intellij-server")));
        // Older releases have only the script.
        let old = tmp.path().join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("kotlin-lsp.sh"), "").unwrap();
        assert_eq!(crate::archive::locate(&old, &names), Some(old.join("kotlin-lsp.sh")));
    }

    #[test]
    fn kotlin_lsp_picks_the_native_archive_for_each_platform() {
        use crate::platform::{Platform, select_asset};
        let names = [
            "kotlin-server-0.0.27-mac-amd64.vsix",
            "kotlin-server-0.0.27-mac-amd64.vsix.sha256",
            "kotlin-server-0.0.27-mac-aarch64.vsix",
            "kotlin-server-0.0.27-mac-aarch64.vsix.sha256",
            "kotlin-server-0.0.27-linux-amd64.vsix",
            "kotlin-server-0.0.27-linux-amd64.vsix.sha256",
            "kotlin-server-0.0.27-linux-aarch64.vsix",
            "kotlin-server-0.0.27-linux-aarch64.vsix.sha256",
            "kotlin-server-0.0.27-win-amd64.vsix",
            "kotlin-server-0.0.27-win-amd64.vsix.sha256",
            "kotlin-server-0.0.27-win-aarch64.vsix",
            "kotlin-server-0.0.27-win-aarch64.vsix.sha256",
            "kotlin-server-263.7084.0.sit",
            "kotlin-server-263.7084.0.sit.sha256",
            "kotlin-server-263.7084.0-aarch64.sit",
            "kotlin-server-263.7084.0-aarch64.sit.sha256",
            "kotlin-server-263.7084.0.tar.gz",
            "kotlin-server-263.7084.0.tar.gz.sha256",
            "kotlin-server-263.7084.0-aarch64.tar.gz",
            "kotlin-server-263.7084.0-aarch64.tar.gz.sha256",
            "kotlin-server-263.7084.0.win.zip",
            "kotlin-server-263.7084.0.win.zip.sha256",
            "kotlin-server-263.7084.0-aarch64.win.zip",
            "kotlin-server-263.7084.0-aarch64.win.zip.sha256",
        ];
        let rules = find("kotlin-lsp").unwrap().asset_rules();
        let mac_arm = Platform { os: Mac, arch: Arm64 };
        assert_eq!(select_asset(&names, rules, mac_arm), Some("kotlin-server-263.7084.0-aarch64.sit"));
        let mac_x64 = Platform { os: Mac, arch: X64 };
        assert_eq!(select_asset(&names, rules, mac_x64), Some("kotlin-server-263.7084.0.sit"));
        let linux_x64 = Platform { os: Linux, arch: X64 };
        assert_eq!(select_asset(&names, rules, linux_x64), Some("kotlin-server-263.7084.0.tar.gz"));
        let linux_arm = Platform { os: Linux, arch: Arm64 };
        assert_eq!(select_asset(&names, rules, linux_arm), Some("kotlin-server-263.7084.0-aarch64.tar.gz"));
        let win_x64 = Platform { os: Windows, arch: X64 };
        assert_eq!(select_asset(&names, rules, win_x64), Some("kotlin-server-263.7084.0.win.zip"));
        let win_arm = Platform { os: Windows, arch: Arm64 };
        assert_eq!(select_asset(&names, rules, win_arm), Some("kotlin-server-263.7084.0-aarch64.win.zip"));
    }

    #[test]
    fn gh_release_picks_portable_archive_for_every_supported_platform() {
        use crate::platform::{Platform, select_asset};
        let names = [
            "gh_2.106.0_checksums.txt",
            "gh_2.106.0_linux_386.deb",
            "gh_2.106.0_linux_386.tar.gz",
            "gh_2.106.0_linux_amd64.deb",
            "gh_2.106.0_linux_amd64.rpm",
            "gh_2.106.0_linux_amd64.tar.gz",
            "gh_2.106.0_linux_arm64.deb",
            "gh_2.106.0_linux_arm64.tar.gz",
            "gh_2.106.0_linux_armv6.tar.gz",
            "gh_2.106.0_macOS_amd64.zip",
            "gh_2.106.0_macOS_arm64.zip",
            "gh_2.106.0_macOS_universal.pkg",
            "gh_2.106.0_windows_386.zip",
            "gh_2.106.0_windows_amd64.msi",
            "gh_2.106.0_windows_amd64.zip",
            "gh_2.106.0_windows_arm64.msi",
            "gh_2.106.0_windows_arm64.zip",
        ];
        let spec = find("gh").unwrap();
        assert_eq!(spec.kind, Cli);
        let rules = spec.asset_rules();
        for (os, arch, expected) in [
            (Mac, Arm64, "gh_2.106.0_macOS_arm64.zip"),
            (Mac, X64, "gh_2.106.0_macOS_amd64.zip"),
            (Linux, Arm64, "gh_2.106.0_linux_arm64.tar.gz"),
            (Linux, X64, "gh_2.106.0_linux_amd64.tar.gz"),
            (Windows, Arm64, "gh_2.106.0_windows_arm64.zip"),
            (Windows, X64, "gh_2.106.0_windows_amd64.zip"),
        ] {
            assert_eq!(select_asset(&names, rules, Platform { os, arch }), Some(expected));
        }

        let Method::Release { locate, .. } = &spec.method else { unreachable!() };
        let tmp = tempfile::tempdir().unwrap();
        let unix_bin = tmp.path().join("gh_2.106.0_macOS_arm64/bin/gh");
        std::fs::create_dir_all(unix_bin.parent().unwrap()).unwrap();
        std::fs::write(&unix_bin, "").unwrap();
        let unix_names: Vec<String> = locate.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(crate::archive::locate(tmp.path(), &unix_names), Some(unix_bin));

        let win_dir = tempfile::tempdir().unwrap();
        let win_bin = win_dir.path().join("bin/gh.exe");
        std::fs::create_dir_all(win_bin.parent().unwrap()).unwrap();
        std::fs::write(&win_bin, "").unwrap();
        let win_names: Vec<String> = locate.iter().map(|n| format!("{n}.exe")).collect();
        assert_eq!(crate::archive::locate(win_dir.path(), &win_names), Some(win_bin));
    }
}
