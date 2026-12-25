/**
 * Runtime lookup for run-context producers: `sdk_locate_tools` (project-local
 * `node_modules/.bin`, then the search path, with versions), cached for a
 * minute per directory. Without that command (an older backend) Node.js and
 * Rust come from SDK discovery and everything else resolves at launch.
 */
import { useProject } from "@/platform/project";
import { call, commands, isTauri } from "@/platform/ipc";
import { isWindows } from "./jvmTypes";
import { projectJavaLauncher, type LocatedTool, type ToolEnv } from "./producers";

const TTL = 60_000;

interface Entry {
  at: number;
  tool: LocatedTool | null | undefined;
}

const cache = new Map<string, Entry>();
let compileDir: string | null = null;
let locateUnavailable = false;

export function clearRuntimeCache() {
  cache.clear();
  locateUnavailable = false;
}

const dirOf = (p: string) => p.slice(0, p.lastIndexOf("/")) || "/";

async function viaSdkDetect(names: string[]): Promise<Map<string, LocatedTool | null | undefined>> {
  const out = new Map<string, LocatedTool | null | undefined>();
  for (const n of names) out.set(n, undefined);
  return out;
}

/** Looks up `names` near `file` (cached). */
export async function locateTools(
  names: string[],
  file: string | null,
): Promise<Map<string, LocatedTool | null | undefined>> {
  const near = file ? dirOf(file) : "";
  const now = Date.now();
  const out = new Map<string, LocatedTool | null | undefined>();
  const todo: string[] = [];
  for (const n of names) {
    const hit = cache.get(`${near}|${n}`);
    if (hit && now - hit.at < TTL) out.set(n, hit.tool);
    else todo.push(n);
  }
  if (!todo.length || !isTauri()) return out;
  let found: Map<string, LocatedTool | null | undefined>;
  if (!locateUnavailable) {
    try {
      const res = await call(commands.sdkLocateTools(todo, near || null));
      compileDir = res.compileDir;
      found = new Map(res.tools.map((t) => [t.name, t.path ? { path: t.path, version: t.version } : null]));
    } catch {
      // The backend predates `sdk_locate_tools` (needs a restart).
      locateUnavailable = true;
      found = await viaSdkDetect(todo);
    }
  } else {
    found = await viaSdkDetect(todo);
  }
  for (const n of todo) {
    const tool = found.get(n);
    out.set(n, tool);
    cache.set(`${near}|${n}`, { at: now, tool });
  }
  return out;
}

export async function toolEnv(names:string[], file:string|null): Promise<ToolEnv> {
  const tools = await locateTools(names, file);
  const {project,settings} = useProject.getState();
  return {
    tool: (n) => tools.get(n),
    compileDir: compileDir ?? "/tmp/openidea-run",
    windows: isWindows(),
    // A single Java file runs on the Project JDK, like the project's own launch
    // configurations; the `java` on the PATH only stands in when none is set.
    java: names.includes("java")
      ? projectJavaLauncher(settings?.languages?.java?.jdk, project?.root ?? null, isWindows())
      : null,
  };
}
