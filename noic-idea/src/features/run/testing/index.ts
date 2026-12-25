/** Picks the test output parser for a run configuration. */
import type { RunConfig } from "@/platform/ipc";
import { isJunitRunner } from "../application";
import { jvmParser } from "./jvm";
import type { TestEvent, TestOutputParser } from "./types";

export type { TestEvent, TestOutputParser, TestStatus } from "./types";
export { formatDuration, parseDuration } from "./types";
export { TestResults, nodeDuration, nodeOutput, nodeStatus, type TestNode } from "./results";
export { jvmParser };
export type Framework="jvm" | "auto";
type FrameworkConfig = Pick<RunConfig, "kind" | "command" | "args"> &
  Partial<Pick<RunConfig, "testRunner" | "env" | "watch">>;

export function frameworkFor(config: FrameworkConfig): Framework {
  if (config.testRunner === "jvm" || isJunitRunner(config) || config.kind === "maven" || config.kind === "gradle") return "jvm";
  const cmd = [config.command, ...config.args].join(" ");
  if (/\b(gradlew?|mvnw?)\b/.test(cmd)) return "jvm";
  return "auto";
}

/** Plugins feed typed events through PluginTestOutput; free-form console output uses the JVM parser. */
export function createTestParser(): TestOutputParser { return jvmParser(); }

/** Convenience for tests and batch parsing. */
export function parseAll(parser: TestOutputParser, text: string): TestEvent[] {
  const events = text.split("\n").flatMap((l) => parser.feed(l.replace(/\r$/, "")));
  return [...events, ...(parser.end?.() ?? [])];
}
