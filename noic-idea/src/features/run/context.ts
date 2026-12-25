/** Maven and Gradle test configurations scoped to the nearest linked module. */
import type { RunConfig } from "@/platform/ipc";
import { jvmModuleDir } from "@/platform/javaLaunch";
import { inGradleModule } from "./gradleModuleTests";
import { withMavenTests } from "./mavenTests";
const stem = (p: string) => (p.split("/").pop() ?? p).replace(/\.[^.]+$/, "");
/** The module owning a configuration's targets, relative to the project root. */
export function configScope(config: RunConfig): string {
  return (config.module ?? config.cwd ?? "")
    .replace(/^\.(?:\/|$)/, "")
    .replace(/\/+$/, "");
}

/** Configs whose working directory most specifically contains `relPath` (ties in their original order). */
export function allClosest(configs: readonly RunConfig[], relPath: string): RunConfig[] {
  const score = (c: RunConfig) => {
    const cwd = configScope(c);
    if (!cwd) return 0;
    return relPath === cwd || relPath.startsWith(cwd + "/") ? cwd.length : -1;
  };
  const scored = configs
    .filter((c) => !c.id.startsWith("context:"))
    .map((c) => [c, score(c)] as const)
    .filter(([, s]) => s >= 0);
  const best = Math.max(...scored.map(([, s]) => s));
  return scored.filter(([, s]) => s === best).map(([c]) => c);
}
function derived(base: RunConfig, relPath: string, patch: Partial<RunConfig>): RunConfig {
  const name = relPath.split("/").pop() ?? relPath;
  return {
    ...base,
    id: `context:${base.id}:${relPath}`,
    name,
    detected: true,
    env: { ...base.env },
    ...patch,
  };
}

export function testBasesFor(relPath: string, configs: RunConfig[], _content?: string): RunConfig[] {
  if (!relPath.endsWith(".java")) return [];
  const candidates = configs.filter(c=>c.isTest && (c.kind==="maven" || c.kind==="gradle"));
  return allClosest(candidates, relPath);
}

/**
 * File-level test configuration for `relPath` (the closest matching test config,
 * or `base`, narrowed to the file).
 */
export function testConfigFor(
  relPath: string,
  configs: RunConfig[],
  base?: RunConfig,
  content?: string,
): RunConfig | null {
  base ??= testBasesFor(relPath, configs, content)[0];
  if (!base) return null;
  switch (base.kind) {
    case "gradle": {
      // Class and method runs narrow this file configuration, so they inherit its subproject task.
      const dir = jvmModuleDir(relPath, configs);
      const module = inGradleModule(base, dir, relPath);
      return derived(module, relPath, { args: [...module.args, "--tests", `*${stem(relPath)}`] });
    }
    case "maven":
      return derived(base, relPath, { args: withMavenTests(base.args, stem(relPath)) });
    default: return null;
  }
}
