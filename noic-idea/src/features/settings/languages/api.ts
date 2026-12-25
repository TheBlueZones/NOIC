/**
 * Interpreter / toolchain backend (`sdk_*` commands) with a small per-kind
 * cache, so switching between settings pages doesn't re-run `--version` probes.
 */
import { create } from "zustand";
import { tx } from "@/platform/i18n";
import type { RunTargetValid } from "@/platform/remoteSettings";
import type { SelectOption } from "@/ui";
import { call, commands, isTauri, type Sdk, type SdkKind } from "@/platform/ipc";


interface SdkCache {
  /** Metadata from explicit file picks. A probe alone never adds an installation to a list. */
  probed: Partial<Record<SdkKind, Sdk[]>>;
  byKind: Partial<Record<SdkKind, Sdk[]>>;
  loading: Partial<Record<SdkKind, boolean>>;
  errors: Partial<Record<SdkKind, string>>;
}

export const useSdks = create<SdkCache>(() => ({ byKind: {}, probed: {}, loading: {}, errors: {} }));

const inflight = new Map<SdkKind, Promise<Sdk[]>>();

/** Detected SDKs of `kind`; cached unless `force`. */
export function detectSdks(kind: SdkKind, force = false): Promise<Sdk[]> {
  const cached = useSdks.getState().byKind[kind];
  if (cached && !force) return Promise.resolve(cached);
  const running = inflight.get(kind);
  if (running) return running;
  if (!isTauri()) {
    useSdks.setState((s) => ({ byKind: { ...s.byKind, [kind]: [] } }));
    return Promise.resolve([]);
  }
  useSdks.setState((s) => ({ loading: { ...s.loading, [kind]: true } }));
  const p = call(commands.sdkDetect(kind))
    .then((list) => {
      useSdks.setState((s) => ({
        byKind: { ...s.byKind, [kind]: list },
        errors: { ...s.errors, [kind]: undefined },
      }));
      return list;
    })
    .catch((e: unknown) => {
      useSdks.setState((s) => ({ errors: { ...s.errors, [kind]: String((e as Error)?.message ?? e) } }));
      return [] as Sdk[];
    })
    .finally(() => {
      inflight.delete(kind);
      useSdks.setState((s) => ({ loading: { ...s.loading, [kind]: false } }));
    });
  inflight.set(kind, p);
  return p;
}

/** Adds an SDK (e.g. a just-created virtualenv) to the cached list. */
export function rememberSdk(kind: SdkKind, sdk: Sdk) {
  const remember = () =>
    useSdks.setState((s) => {
      const list = s.byKind[kind] ?? [];
      return { byKind: { ...s.byKind, [kind]: [sdk, ...list.filter((x) => x.path !== sdk.path)] } };
    });
  remember();
  // An already-running scan may not include this newly added environment.
  void inflight.get(kind)?.then(remember);
}


/** What `languages.python.interpreter` starts with when the interpreter is a run target's. */
const TARGET_PREFIX = "target:";

/** The run target id of a `target:<id>` interpreter value; null for a local interpreter. */
export function interpreterTarget(value: string | null | undefined): string | null {
  const v = value?.trim() ?? "";
  if (!v.startsWith(TARGET_PREFIX)) return null;
  return v.slice(TARGET_PREFIX.length).trim() || null;
}

/** The run target kinds whose Python can be the project interpreter (its libraries are read here). */
const INTERPRETER_TARGET_KINDS: ReadonlySet<string> = new Set(["docker", "compose", "wsl"]);

/** Docker, Compose and WSL run targets as interpreter choices (`target:<id>`). A new kind is
 * added here once its libraries can be read; SSH targets have none on this machine. */
export function targetChoices(targets: readonly RunTargetValid[]): SelectOption[] {
  return targets
    .filter((t) => INTERPRETER_TARGET_KINDS.has(t.kind))
    .map((t) => {
      const python = t.python || "python3";
      return {
        value: `${TARGET_PREFIX}${t.id}`,
        label: t.name || t.id,
        verbatim: true,
        detail:
          t.kind === "wsl"
            ? tx`${python} in WSL ${t.distro}`
            : t.kind === "compose"
              ? tx`Docker Compose service ${t.service}`
              : tx`Docker image ${t.image}`,
      };
    });
}

/** Installed WSL distributions; empty off Windows. */
export function wslDistros(): Promise<string[]> {
  return isTauri() ? call(commands.wslDistros()) : Promise.resolve([]);
}

/** The Pythons found in a WSL distribution (paths there). */
