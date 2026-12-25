/**
 * "Rerun Failed Tests": derives a run configuration that runs only the failed
 * tests of a previous run, using each framework's own filter syntax.
 */
import { selectPluginTests } from "@/workbench/contributions";
import type { RunConfig } from "@/platform/ipc";
import { isJunitRunner } from "../application";
import { JUNIT_RUNNER_MAIN } from "@/platform/javaLaunch";
import { lastGradleTestTask } from "@/platform/buildModel";
import { withMavenTests } from "../mavenTests";
import { frameworkFor } from "./index";
import { jvmMethodName } from "./jvm";
import { nodeStatus, type TestNode, type TestResults } from "./results";

/** Paths of failed tests: failed leaves, plus failed suites without any failed children reported. */
export function failedTestPaths(results: Pick<TestResults, "roots">): string[][] {
  const out: string[][] = [];
  const visit = (n: TestNode) => {
    if (n.children.length === 0) {
      if (n.own === "failed") out.push(n.path);
      return;
    }
    const failedChildren = n.children.filter((c) => nodeStatus(c) === "failed");
    if (failedChildren.length === 0) {
      if (n.own === "failed") out.push(n.path);
      return;
    }
    failedChildren.forEach(visit);
  };
  results.roots.forEach(visit);
  return out;
}


const unique = <T>(xs: T[]) => [...new Set(xs)];


/** Removes `flag value` / `flag=value` pairs. */
function dropFlag(args: string[], flags: string[]): string[] {
  const out: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const a = args[i]!;
    if (flags.includes(a)) {
      i++;
      continue;
    }
    if (flags.some((f) => a.startsWith(f + "="))) continue;
    out.push(a);
  }
  return out;
}

function jvmArgs(config: RunConfig, paths: string[][]): string[] | null {
  // `[class, method]`, or `[class, method, invocation]`: an invocation reruns its method.
  const tests = paths.filter((p) => p.length >= 2).map((p) => ({ cls: p[0]!, method: jvmMethodName(p[1]!) }));
  const classes = unique(paths.filter((p) => p.length === 1).map((p) => p[0]!));
  if (!tests.length && !classes.length) return null;
  if (isJunitRunner(config)) {
    const runner = config.args.slice(0, config.args.indexOf(JUNIT_RUNNER_MAIN) + 1);
    return [...runner, ...unique(tests.map((t) => `${t.cls}#${t.method}`)), ...classes];
  }
  if (config.kind === "maven" || /\bmvnw?\b/.test(config.command)) {
    const byClass = new Map<string, string[]>();
    for (const t of tests) byClass.set(t.cls, [...(byClass.get(t.cls) ?? []), t.method]);
    const specs = [
      ...[...byClass].map(([cls, ms]) => `${cls}#${unique(ms).join("+")}`),
      ...classes.filter((c) => !byClass.has(c)),
    ];
    return withMavenTests(config.args, specs.join(","));
  }
  const filters = [...unique(tests.map((t) => `${t.cls}.${t.method}`)), ...classes].flatMap((f) => ["--tests", f]);
  const args = dropFlag(config.args, ["--tests"]);
  // `--tests` applies to the task just before it: the run's last test task (`checkstyleMain
  // :api:unitTests jar`), else `test` (a `build` or `check` run).
  const at = lastGradleTestTask(args);
  return at < 0 ? [...args, "test", ...filters] : [...args.slice(0, at + 1), ...filters, ...args.slice(at + 1)];
}

/** Leaf test paths under the given nodes (a node without reported children stands for itself). */
export function leafTestPaths(nodes: readonly TestNode[]): string[][] {
  const out: string[][] = [];
  const seen = new Set<string>();
  const visit = (n: TestNode) => {
    if (n.children.length) return n.children.forEach(visit);
    const key = n.path.join("\u0000");
    if (seen.has(key)) return;
    seen.add(key);
    out.push(n.path);
  };
  nodes.forEach(visit);
  return out;
}

/** Config running only `paths` (failed test paths from the results tree), or null when unsupported. */
export function rerunFailedConfig(config: RunConfig, paths: string[][]): RunConfig | null | Promise<RunConfig | null> {
  const configs = rerunFailedConfigs(config, paths);
  const single = (configs: RunConfig[]) => (configs.length === 1 ? configs[0]! : null);
  return configs instanceof Promise ? configs.then(single) : single(configs);
}

export function rerunFailedConfigs(config: RunConfig, paths: string[][]): RunConfig[] | Promise<RunConfig[]> {
  const baseName = config.name.replace(/^Failed: /, "");
  return testsConfigs(config, paths, `Failed: ${baseName}`);
}

export function testsConfigs(config: RunConfig, paths: string[][], name: string): RunConfig[] | Promise<RunConfig[]> {
  const selected = testsConfig(config, paths, name);
  const list = (c: RunConfig | null) => c ? [c] : [];
  return selected instanceof Promise ? selected.then(list) : list(selected);
}

/** Config running only the tests at `paths` (test tree paths), named `name`; null when unsupported. */
export function testsConfig(
  config: RunConfig,
  paths: string[][],
  name: string,
): RunConfig | null | Promise<RunConfig | null> {
  if (!paths.length) return null;
  if (config.params?.framework === "plugin") {
    return selectPluginTests(config.id, paths)
      .then((args) => (args === null ? null : { ...config, args, name, detected: true, env: { ...config.env } }))
      .catch(() => null);
  }
  return builtinTestsConfig(config, paths, name);
}

function builtinTestsConfig(config: RunConfig, paths: string[][], name: string): RunConfig | null {
  if (!paths.length) return null;
  const args = frameworkFor(config) === "jvm" ? jvmArgs(config,paths) : null;
  if (!args) return null;
  return {
    ...config,
    args,
    name,
    detected: true,
    env: { ...config.env },
  };
}
