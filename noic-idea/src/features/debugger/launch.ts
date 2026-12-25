/** Run configuration → DAP launch configuration, per adapter. */
import { call, commands, type LaunchConfig, type RunConfig } from "@/platform/ipc";
import { isAbsolutePath } from "@/platform/paths";

function join(base: string, p: string) {
  if (isAbsolutePath(p)) return p;
  const rel = p.replace(/^\.\//, "");
  return rel === "." || rel === "" ? base : `${base.replace(/\/$/, "")}/${rel}`;
}

/** A command path with a directory part resolved against `cwd`; bare names stay for PATH lookup. */
function resolveCommand(cmd: string, cwd: string) {
  return /[\\/]/.test(cmd) ? join(cwd, cmd) : cmd;
}

function base(rc: RunConfig, adapter: string, cwd: string): LaunchConfig {
  return {
    name: rc.name,
    adapter,
    request: "launch",
    program: null,
    args: [],
    cwd,
    env: { ...rc.env },
    extraJson: null,
  };
}

/**
 * `rc` with its `.env` files loaded underneath its explicit variables (mirrors Run):
 * Debug used to drop them because `base` only copies `env`. Absolute paths go to the
 * backend, which parses with the same loader runs use.
 */
export async function withEnvFiles(rc: RunConfig, root: string): Promise<RunConfig> {
  const files = rc.envFiles?.filter((f) => f.trim()) ?? [];
  if (!files.length) return rc;
  const loaded = await call(commands.runEnvFiles(files.map((f) => join(root, f))));
  return { ...rc, env: { ...loaded, ...rc.env } };
}

export function debugUnsupportedReason(rc: RunConfig): string | null {
  // java-debug runs inside jdtls: it launches Application configurations or attaches to a JDWP agent.
  if (rc.debugAdapter === "java-debug")
    return "The Java debugger can't start this command itself. Debug an Application, Spring Boot, Maven or Gradle configuration, or start the JVM with a JDWP agent and attach with a Remote JVM Debug configuration.";
  return null;
}

/**
 * The launch configuration that debugs `rc`, or `null` when it has no adapter.
 */
export function launchConfigFor(
  rc: RunConfig,
  root: string,
): LaunchConfig | null {
  const adapter = rc.debugAdapter;
  if (!adapter || debugUnsupportedReason(rc)) return null;
  const cwd = rc.cwd ? join(root, rc.cwd) : root;
  // Adapters without a template (hidden in Edit Configurations): generic arguments.
  return {
    ...base(rc, adapter, cwd),
    program: resolveCommand(rc.command, cwd),
    args: [...rc.args],
  };
}
