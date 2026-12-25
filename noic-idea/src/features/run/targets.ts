/** Java launch markers and test selection. Semantic navigation is served separately by JDT LS. */
import type { RunConfig } from "@/platform/ipc";
import { applicationConfig, junitRunnerConfig, jvmTestConfig, runsJunitInIde } from "./application";
import { testConfigFor } from "./context";
import { scanJvmTargets, simpleClassName } from "./jvmTargets";

export type TargetKind="main"|"test"|"suite";

export interface RunTarget {
  /** 0-based line of the declaration. */
  line: number;
  kind: TargetKind;
  /** Display name (`adds_numbers`, `math > adds`). */
  name: string;
  /** Test path: Rust module path, describe chain, Python class chain… (framework specific). */
  path: string[];
  /** Name pattern contains printf placeholders / template parts (`test.each`). */
  parameterized?: boolean;
  /** JVM: binary name of the class (main class, test class). */
  className?: string;
  /** JVM: a `@SpringBootApplication` main class. */
  spring?: boolean;
}

/** Above this size we skip detection (generated / minified files). */
export const MAX_SCAN = 400_000;

export const targetLanguage = (path:string) => path.endsWith(".java") ? "jvm" : null;

/** Java / Kotlin: classes and methods with binary class names (see `jvmTargets.ts`). */
function javaKotlinTargets(text: string, relPath: string): RunTarget[] {
  return scanJvmTargets(text, relPath, /\.kts?$/.test(relPath)).map((t): RunTarget => {
    const simple = simpleClassName(t.className);
    switch (t.kind) {
      case "main":
        return {
          line: t.line,
          kind: "main",
          name: simple,
          path: [t.className],
          className: t.className,
          spring: t.spring,
        };
      case "suite":
        return { line: t.line, kind: "suite", name: simple, path: [t.className], className: t.className };
      default:
        return {
          line: t.line,
          kind: "test",
          name: `${simple}.${t.method}`,
          path: [t.className, t.method!],
          className: t.className,
        };
    }
  });
}

export function detectRunTargets(text:string, relPath:string): RunTarget[] {
  return text.length <= MAX_SCAN && targetLanguage(relPath) ? javaKotlinTargets(text, relPath) : [];
}
export function targetConfig(
  target: RunTarget,
  relPath: string,
  configs: RunConfig[],
  content?: string,
  /** The test configuration to narrow (one of `testBasesFor`); the closest by default. */
  base?: RunConfig,
): RunConfig | null {
  if (target.kind === "main") {
    if (target.className)
      return applicationConfig({ className: target.className, spring: target.spring }, relPath, configs);
    return null;
  }
  const file = testConfigFor(relPath, configs, base, content);
  if (!file) return null;
  if (target.className && (file.kind === "maven" || file.kind === "gradle")) {
    const method = target.kind === "test" ? target.path[target.path.length - 1] : undefined;
    return runsJunitInIde(file, content)
      ? junitRunnerConfig(target.className, method, relPath, configs)
      : jvmTestConfig(file, target.className, method);
  }
  return null;
}
