/**
 * Run-context producers (IDEA's `RunConfigurationProducer`s): the temporary
 * configuration that runs the element at the caret (a test, a test class, a
 * main function), the file (`node hi.js`, `python3 hi.py`, `go run hi.go`,
 * `rustc` + run …) or a test directory. Pure: runtimes come in through a
 * `ToolEnv`; menus produce with `OPTIMISTIC` (names only), launches with the
 * located tools (`runtimes.ts`).
 *
 * Files outside the project (scratches) run from their own directory with
 * globally installed tools.
 */
import type { RunConfig } from "@/platform/ipc";
import { ipcPath, isAbsolutePath } from "@/platform/paths";
import { applicationConfig, jvmModuleDir } from "./application";
import { gradleTestFolder, inGradleModule } from "./gradleModuleTests";
import { formatArgs } from "./configs";
import { allClosest, testBasesFor, testConfigFor } from "./context";
import { firstTopLevelType, scanJvmTargets, simpleClassName } from "./jvmTargets";
import { isWindows } from "./jvmTypes";
import { inheritedRunTargets } from "./inheritedMain";
import { withMavenTests } from "./mavenTests";
import { detectRunTargets, targetConfig, type RunTarget } from "./targets";
import { tx } from "@/platform/i18n";

export interface LocatedTool {
  path: string | null;
  version: string | null;
}

export interface ToolEnv {
  /** `undefined`: unknown (no lookup) → the bare name, resolved at launch; `null`: not installed. */
  tool(name: string): LocatedTool | null | undefined;
  /** Where single source files are compiled to. */
  compileDir: string;
  /** Windows: compile-and-run lines are for `cmd /c` (quoting, `.exe`, `mkdir`). */
  windows?: boolean;
  /** The project JDK's `java` launcher (Java single files run and compile on it). */
  java?: string | null;
}

/** Names only: every tool unknown. */
export const OPTIMISTIC: ToolEnv = { tool: () => undefined, compileDir: "/tmp/openidea-run" };

export interface ContextInput {
  /** Absolute path of the file or directory. */
  path: string;
  /** Project root (null without a project). */
  root: string | null;
  configs: readonly RunConfig[];
  /** File text (at least the first 20 000 characters) when known. */
  content?: string;
  /** 0-based caret line: the element at the caret wins over the file. */
  line?: number;
  /**
   * Absolute folders outside `root` that belong to the project (IDEA's module content
   * roots: `includeFlat` Gradle modules, Project Structure roots); their files run like
   * the project's own, through its build.
   */
  contentRoots?: readonly string[];
}

export interface Missing {
  title: string;
  body: string;
}

export interface Produced {
  /** Configuration name, as in "Run '<name>'". */
  name: string;
  scope: "element" | "file" | "directory";
  config?: RunConfig;
  /** The runtime is not installed: what to install. */
  missing?: Missing;
  /** Compiled single files: build `build`, then debug `config` (the binary). */
  debug?: { build: RunConfig; config: RunConfig };
  /** Among several choices: the configuration it derives from (`npm run test:unit`). */
  detail?: string;
  /** Stable identity of the test configuration before narrowing it to a file or element. */
  baseId?: string;
}

// ---------------------------------------------------------------------------
// Paths

const baseName = (p: string) => p.slice(p.lastIndexOf("/") + 1);
const dirName = (p: string) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) || "/" : "");
const stemOf = (p: string) => baseName(p).replace(/\.[^.]+$/, "");

function inProject(path: string, root: string | null): boolean {
  return !!root && (path === root || path.startsWith(root + "/"));
}

function relTo(path: string, root: string | null): string {
  return root && path.startsWith(root + "/") ? path.slice(root.length + 1) : path;
}

function scopedInput<T extends Pick<ContextInput, "root" | "configs">>(input: T): T {
  const root = input.root && ipcPath(input.root).replace(/\/+$/, "");
  if (!root) return input;
  const relative = (value: string) => {
    const path = ipcPath(value);
    return path === root ? "" : path.startsWith(root + "/") ? path.slice(root.length + 1) : path;
  };
  return {
    ...input,
    configs: input.configs.map((c) => ({
      ...c,
      cwd: c.cwd == null ? c.cwd : relative(c.cwd),
      ...(c.module == null ? {} : { module: relative(c.module) }),
    })),
  };
}

/** Short stable hash, so compiled binaries of same-named files don't collide. */
function hash(s: string): string {
  let h = 5381;
  for (let i = 0; i < s.length; i++) h = ((h * 33) ^ s.charCodeAt(i)) >>> 0;
  return h.toString(36);
}

/** One word for the platform shell: POSIX `sh` quoting, or `cmd`'s double quotes. */
export function shellWord(s: string, windows = false): string {
  if (!windows) return formatArgs([s]);
  if (s === "") return '""';
  return /[\s"&|<>^(),;=%!']/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
}

/** A command for the platform shell; `cmd` runs a batch file (`kotlinc.bat`) with `call` so `&&` sees its exit code. */
function shellLine(words: readonly string[], windows = false): string {
  const line = words.map((w) => shellWord(w, windows)).join(" ");
  return windows && /\.(bat|cmd)$/i.test(words[0] ?? "") ? `call ${line}` : line;
}

/** A path for the platform shell (backslashes for `cmd`). */
const nativePath = (p: string, windows = false) => (windows ? p.replace(/\//g, "\\") : p);

/** Creates `dir` (with parents) if missing, as a shell command. */
function mkdirLine(dir: string, windows = false): string {
  if (!windows) return `mkdir -p ${shellWord(dir)}`;
  const d = shellWord(nativePath(dir, true), true);
  return `(if not exist ${d} mkdir ${d})`;
}

export type ScriptLanguage = "shell" | "shebang" | "bat" | "java";

/** `#!/usr/bin/env -S deno run` → `["deno", "run"]`; `#!/bin/zsh -f` → `["/bin/zsh", "-f"]`. */
export function shebang(content: string | undefined): string[] | null {
  const m = /^#!\s*(\S+)(.*)$/m.exec(content?.split("\n", 1)[0] ?? "");
  if (!m) return null;
  const rest = m[2]!.trim().split(/\s+/).filter(Boolean);
  if (/(^|\/)env$/.test(m[1]!)) {
    const args = rest[0] === "-S" ? rest.slice(1) : rest.filter((a) => !a.startsWith("-"));
    return args.length ? args : null;
  }
  return [m[1]!, ...rest];
}

const interpreterName = (cmd: string) => baseName(ipcPath(cmd)).replace(/\.exe$/, "");

export function scriptLanguage(path: string, content?: string): ScriptLanguage | null {
  const name = baseName(path);
  if (/\.(sh|bash|zsh)$/.test(name)) return "shell";
  if (/\.(bat|cmd)$/i.test(name)) return "bat";
  if (/\.java$/.test(name)) return "java";
  if (!name.includes(".") && /^(?:ba|z|k|da|fi)?sh$/.test(interpreterName(shebang(content)?.[0] ?? ""))) return "shebang";
  return null;
}

/** Tools a file of `lang` may run with, in preference order. */
export function toolsFor(lang: ScriptLanguage, content?: string): string[] {
  switch (lang) {
    case "shell":
    case "shebang": {
      const sb = shebang(content);
      const fromShebang = sb ? [interpreterName(sb[0]!)] : [];
      return [...fromShebang, ...(lang === "shell" ? ["bash", "zsh", "sh"] : [])].filter(
        (n, i, all) => all.indexOf(n) === i,
      );
    }
    case "bat":
      return [];
    case "java":
      return ["java"];
  }
}

/** Install suggestions for a missing runtime. */
const INSTALL: Record<string, string> = {
  java: "Install a JDK 11+ (`brew install openjdk`), or download one in Settings › Languages & Frameworks › Java (Project JDK › Download JDK…).",
  shell: "Install the shell named in the script's #! line.",
  shebang: "Install the interpreter named in the script's #! line.",
};

const LANGUAGE_NAMES: Partial<Record<ScriptLanguage, string>> = {
  java: "Java",
};

function missing(lang: ScriptLanguage, file: string, tools: string[]): Missing {
  const what = LANGUAGE_NAMES[lang] ?? tools[0] ?? lang;
  return {
    title: tx`Cannot run '${file}'`,
    body: `${what} was not found (looked for ${tools.map((t) => `\`${t}\``).join(", ")}). ${INSTALL[lang] ?? ""}`.trim(),
  };
}

/** First available tool: its path (bare name when unknown), or null when none is installed. */
function pick(env: ToolEnv, names: readonly string[]): { name: string; command: string; tool?: LocatedTool } | null {
  for (const name of names) {
    const t = env.tool(name);
    if (t === undefined) return { name, command: name };
    if (t?.path) return { name, command: t.path, tool: t };
  }
  return null;
}

/**
 * The `java` launcher a Project JDK setting (`languages.java.jdk`) names: the setting is a JDK
 * home, its `bin`, or the launcher itself. Relative values are relative to the project root.
 * Null when no JDK is set.
 */
export function projectJavaLauncher(
  jdk: string | null | undefined,
  root: string | null,
  windows: boolean,
): string | null {
  const value = jdk?.trim();
  if (!value) return null;
  const path = value.replace(/\\/g, "/").replace(/\/+$/, "");
  const relative = !isAbsolutePath(value);
  const base = relative && root ? `${root.replace(/\\/g, "/").replace(/\/+$/, "")}/${path}` : path;
  if (/\/java(\.exe)?$/i.test(base)) return base;
  return `${/\/bin$/i.test(base) ? base : `${base}/bin`}/java${windows ? ".exe" : ""}`;
}

interface FileSite {
  /** Id path (project-relative inside the project). */
  idPath: string;
  /** File argument and working directory: project-relative from the root, or the file name from its directory. */
  arg: string;
  cwd: string | null;
  file: string;
  inProject: boolean;
}

/** In the project folder or one of its content roots: run through the project's build. */
function isProjectPath(input: Pick<ContextInput, "path" | "root" | "contentRoots">): boolean {
  if (!input.root) return false;
  return [input.root, ...(input.contentRoots ?? [])].some((r) => inProject(input.path, r));
}

function site(input: ContextInput): FileSite {
  const inside = isProjectPath(input);
  const rel = relTo(input.path, input.root);
  return {
    idPath: rel,
    arg: inside ? rel : baseName(input.path),
    cwd: inside ? null : dirName(input.path),
    file: baseName(input.path),
    inProject: inside,
  };
}

function fileConfig(
  s: FileSite,
  kind: string,
  command: string,
  args: string[],
  debugAdapter: string | null = null,
): RunConfig {
  return {
    id: `context:file:${s.idPath}`,
    name: s.file,
    kind,
    command,
    args,
    cwd: s.cwd,
    env: {},
    detected: true,
    isTest: false,
    debugAdapter,
    // A script reads and prompts like it would in a shell: run it in a terminal (a PTY, TERM set).
    ...(kind === "shell" ? { emulateTerminal: true } : {}),
  };
}

/**
 * A single Java file. The source launcher (`java Hi.java`, JEP 330) runs the file's first
 * top-level type, so another main class (declared after it, nested, or picked in the gutter)
 * is compiled with the JDK's `javac` into a class directory and run with `java -cp`.
 */
function javaFile(input: ContextInput, env: ToolEnv, s: FileSite, mainClass?: string): Produced {
  const tools = toolsFor("java");
  // The project JDK (Settings › Java) runs the file, as it does for the project's own
  // launch configurations; the `java` found on the PATH is only the fallback.
  const java = env.java ? { name: "java", command: env.java } : pick(env, tools);
  if (!java) return { name: s.file, scope: "file", missing: missing("java", s.file, tools) };
  const source: Produced = {
    name: s.file,
    scope: "file",
    config: fileConfig(s, "java-file", java.command, [s.arg], "java-debug"),
  };
  if (input.content === undefined) return source;
  const targets = scanJvmTargets(input.content, s.idPath, false).filter((t) => t.kind === "main");
  const mains = targets.map((t) => t.className);
  const stem = stemOf(s.file);
  // A compact source file's implicit class is the one the source launcher runs.
  const first = targets.some((t) => t.compact) ? stem : firstTopLevelType(input.content);
  const fileMain =
    mains.find((c) => c === first) ?? mains.find((c) => c.slice(c.lastIndexOf(".") + 1) === stem) ?? mains[0];
  const launch = mainClass ?? fileMain;
  if (!launch || launch === first) return source;
  const win = !!env.windows;
  const dir = env.compileDir.replace(/\\/g, "/").replace(/(.)\/+$/, "$1");
  const out = nativePath(`${dir}/${stem}-${hash(input.path)}-classes`, win);
  // The `javac` of the JDK that runs the class, so their class file versions match.
  const javac = java.command.replace(/(^|[\\/])java(\.exe)?$/i, "$1javac$2");
  const build = `${mkdirLine(out, win)} && ${shellLine([javac, "-g", "-d", out, s.arg], win)}`;
  const run = shellLine([java.command, "-cp", out, launch], win);
  const config: RunConfig = {
    ...fileConfig(s, "java-file", `${build} && ${run}`, [], "java-debug"),
    ...(launch === fileMain ? {} : { id: `context:file:${s.idPath}#${launch}`, name: simpleClassName(launch) }),
  };
  return { name: config.name, scope: "file", config };
}
/**
 * The configs of the given build tools whose build contains the file (working
 * directory at or above it): a build nested in a folder of repositories owns only its files.
 */
function buildOwners(rel: string, configs: readonly RunConfig[], kinds: readonly string[]): RunConfig[] {
  return allClosest(
    configs.filter((c) => kinds.includes(c.kind)),
    rel,
  );
}

const hasBuildTool = (rel: string, configs: readonly RunConfig[], kinds: readonly string[]) =>
  buildOwners(rel, configs, kinds).length > 0;
const JVM_BUILDS = ["maven", "gradle"];
export function produceFile(input: ContextInput, env: ToolEnv): Produced | null {
  input = scopedInput(input);
  const s = site(input);
  const lang = scriptLanguage(input.path, input.content);
  const configs = [...input.configs];
  const rel = s.idPath;

  if (s.inProject && lang === "java" && hasBuildTool(rel, configs, JVM_BUILDS)) {
      if (input.content === undefined) return null;
      const targets = [
        ...detectRunTargets(input.content, rel),
        ...inheritedRunTargets(input.path, input.content),
      ].filter((t) => t.className);
      const target = targets.find((t) => t.kind === "main") ?? targets.find((t) => t.kind === "suite");
      const config = target ? targetConfig(target, rel, configs, input.content) : null;
      return config ? { name: config.name, scope: "file", config } : null;
    }
  if (!lang) return null;

  switch (lang) {
    case "shell":
    case "shebang": {
      const sb = shebang(input.content);
      const tools = toolsFor(lang, input.content);
      // A shell script: the shell of its #! line, else by extension.
      const preferred = sb
        ? interpreterName(sb[0]!)
        : /\.bash$/.test(s.file)
          ? "bash"
          : /\.zsh$/.test(s.file)
            ? "zsh"
            : "sh";
      const t = pick(env, [preferred]);
      if (!t) return { name: s.file, scope: "file", missing: missing("shell", s.file, tools) };
      return {
        name: s.file,
        scope: "file",
        config: fileConfig(s, "shell", t.command, [...(sb?.slice(1) ?? []), s.arg]),
      };
    }
    case "bat": {
      if (!(env.windows ?? isWindows())) return null;
      return {
        name: s.file,
        scope: "file",
        config: { ...fileConfig(s, "shell", "cmd.exe", ["/c", s.file]), cwd: dirName(s.idPath) || null },
      };
    }
    case "java":
      if (input.content !== undefined && !/\bvoid\s+main\s*\(/.test(input.content)) return null;
      return javaFile(input, env, s);
  }
  return null;
}

// ---------------------------------------------------------------------------
// Element at the caret

/** Last line (0-based, inclusive) of the declaration starting at `target.line`. */
export function targetEnd(lines: readonly string[], target: RunTarget, python: boolean): number {
  const start = target.line;
  if (python) {
    const indent = /^\s*/.exec(lines[start] ?? "")![0].length;
    let end = start;
    for (let i = start + 1; i < lines.length; i++) {
      const l = lines[i]!;
      if (!l.trim() || /^\s*#/.test(l)) continue;
      if (/^\s*/.exec(l)![0].length <= indent) break;
      end = i;
    }
    return end;
  }
  let depth = 0;
  let opened = false;
  for (let i = start; i < lines.length; i++) {
    const code = lines[i]!.replace(/\/\/.*$/, "")
      .replace(/"(?:[^"\\]|\\.)*"/g, '""')
      .replace(/'(?:[^'\\]|\\.)*'/g, "''")
      .replace(/`(?:[^`\\]|\\.)*`/g, "``");
    for (const ch of code) {
      if (ch === "{") {
        depth++;
        opened = true;
      } else if (ch === "}") depth--;
    }
    if (opened && depth <= 0) return i;
    if (!opened && i - start > 5) return start;
  }
  return opened ? lines.length - 1 : start;
}

/** The innermost run target whose declaration contains `line`. */
export function innermostTarget(
  content: string,
  targets: readonly RunTarget[],
  line: number,
  python = false,
): RunTarget | null {
  const lines = content.split("\n");
  let best: RunTarget | null = null;
  for (const t of targets) {
    if (t.line > line) continue;
    if (line > targetEnd(lines, t, python)) continue;
    if (!best || t.line >= best.line) best = t;
  }
  return best;
}
export function fileTargets(
  input: Pick<ContextInput, "path" | "root" | "configs" | "contentRoots">,
  content: string,
): RunTarget[] {
  input = scopedInput(input);
  if (!input.path.endsWith(".java")) return [];
  const targets = [...detectRunTargets(content, relTo(input.path, input.root)), ...inheritedRunTargets(input.path, content)];
  return isProjectPath(input) ? targets : targets.filter(t=>t.kind === "main");
}

function elementProduction(input: ContextInput, env: ToolEnv, target: RunTarget): Produced | null {
  const s = site(input);
  const rel = s.idPath;
  if (target.kind === "main") {
    // Java / Kotlin main classes in a Maven / Gradle project: an Application configuration.
    if (target.className && s.inProject && hasBuildTool(rel, input.configs, JVM_BUILDS)) {
      const config = applicationConfig({ className: target.className, spring: target.spring }, rel, input.configs);
      return { name: config.name, scope: "element", config };
    }
    if (target.className && /\.java$/.test(input.path))
      return { ...javaFile(input, env, s, target.className), scope: "element" };
    const file = produceFile(input, env);
    return file ? { ...file, scope: "element" } : null;
  }
  if (!s.inProject) return null;
  const config = targetConfig(target, rel, [...input.configs], input.content);
  return config ? { name: config.name, scope: "element", config } : null;
}

/**
 * IDEA's ⌃⇧R: the innermost context at the caret — a test or test class, a
 * main function — else the file.
 */
export function produceContext(input: ContextInput, env: ToolEnv): Produced | null {
  input = scopedInput(input);
  if (input.content !== undefined && input.line !== undefined) {
    const targets = fileTargets(input, input.content.slice(0, 400_000));
    const inner = innermostTarget(input.content, targets, input.line, false);
    if (inner) {
      const p = elementProduction(input, env, inner);
      if (p) return p;
    }
  }
  return produceFile(input, env);
}
export function produceContextChoices(input: ContextInput, env: ToolEnv): Produced[] {
  input = scopedInput(input);
  const produced = produceContext(input, env);
  if (!produced?.config || produced.scope === "directory" || !isProjectPath(input)) return produced ? [produced] : [];
  const rel = relTo(input.path, input.root);
  const bases = testBasesFor(rel, [...input.configs], input.content);
  if (bases.length < 2) return [produced];
  let element: RunTarget | null = null;
  if (produced.scope === "element") {
    const targets = fileTargets(input, (input.content ?? "").slice(0, 400_000));
    element = innermostTarget(input.content ?? "", targets, input.line ?? 0, false);
    if (!element || element.kind === "main") return [produced];
  } else if (!produced.config.isTest) {
    return [produced];
  }
  const out: Produced[] = [];
  for (const base of bases) {
    const config = element
      ? targetConfig(element, rel, [...input.configs], input.content, base)
      : testConfigFor(rel, [...input.configs], base, input.content);
    if (!config || out.some((o) => o.config?.id === config.id)) continue;
    out.push({ name: config.name, scope: produced.scope, config, detail: base.name, baseId: base.id });
  }
  return out.length > 1 ? out : [produced];
}
export function produceDirectory(input: ContextInput): Produced | null {
  input = scopedInput(input);
  const { root } = input;
  if (!root || !isProjectPath(input)) return null;
  const rel = input.path === root ? "" : relTo(input.path, root);
  const jvmRoot = /^(?:(.*)\/)?src\/test(?:\/(java|kotlin|scala|groovy))?$/.exec(rel);
  const jvmPackage = /^(?:(.*)\/)?src\/test\/(?:java|kotlin|scala|groovy)\/(.+)$/.exec(rel);
  // Other Gradle test source folders, as Gradle reported them (`src/integrationTest/java`).
  const gradleTests = gradleTestFolder(rel);
  const tests = input.configs.filter((c) => c.isTest);
  const closest = (kinds: string[]) =>
    allClosest(
      tests.filter((c) => kinds.includes(c.kind)),
      rel,
    )[0];
  const make = (base: RunConfig, label: string, args: string[]): Produced => ({
    name: label,
    scope: "directory",
    config: {
      ...base,
      id: `context:dir:${base.id}:${rel}`,
      name: label,
      args,
      env: { ...base.env },
      detected: true,
    },
  });
  if (jvmRoot || jvmPackage || gradleTests || /(^|\/)src\/test(\/|$)/.test(rel)) {
    const base = closest(["gradle", "maven"]);
    if (base) {
      const module = jvmModuleDir(rel + "/x.java", input.configs);
      // Maven runs in the module directory.
      const moduleBase =
        base.kind === "gradle" ? inGradleModule(base, module, rel) : { ...base, cwd: module || base.cwd };
      const packagePath = jvmPackage?.[2] ?? gradleTests?.packagePath;
      if (!packagePath) return make(moduleBase, "All Tests", [...moduleBase.args]);
      const pkg = packagePath.replace(/\//g, ".");
      return base.kind === "gradle"
        ? make(moduleBase, `Tests in '${pkg}'`, [...moduleBase.args, "--tests", `${pkg}.*`])
        : make(moduleBase, `Tests in '${pkg}'`, withMavenTests(base.args, `${pkg}.**.*`));
    }
  }
  return null;
}

/** All tools a production for this input may ask about (looked up before launching). */
export function neededTools(input: ContextInput): string[] {
  const lang = scriptLanguage(input.path, input.content);
  if (!lang) return [];
  return toolsFor(lang, input.content);
}
