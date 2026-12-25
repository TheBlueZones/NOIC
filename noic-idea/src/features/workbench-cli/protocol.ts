import { commands, nextRequestId } from "@/platform/ipc";
import { useProject } from "@/platform/project";

export interface Invocation {
  id: number;
  window: string;
  project: string | null;
  trusted: boolean;
  grants: string[];
  method: string;
  params: Record<string, unknown>;
  deadlineMs: number;
}

export type Access = "window" | "project" | "trusted" | "edit" | "run" | "build" | "debug" | "git" | "review" | "layout";
export type Context = Invocation & { signal: AbortSignal };
export class CliError extends Error {
  constructor(readonly code: string, message: string, readonly details?: unknown) {
    super(message);
  }
}
export function fail(code: string, message: string, details?: unknown): never {
  throw new CliError(code, message, details);
}
export function check(ctx: Context, access: Access = "window") {
  if (ctx.signal.aborted || Date.now() >= ctx.deadlineMs) fail("timeout", "Deadline elapsed; check state before retrying");
  const { project, opening, openingPath } = useProject.getState();
  if (opening || openingPath) fail("not_ready", "Project is opening");
  if ((project?.root ?? null) !== ctx.project) fail("target_changed", "The target project changed");
  if (access === "window") return;
  if (!ctx.project) fail("no_target", "A local project is required");
  if (access === "project") return;
  if (!ctx.trusted || project?.trusted !== true) fail("untrusted", "Requires a trusted local project");
  if (access !== "trusted" && !ctx.grants.includes(access))
    fail("confirmation_required", `The owner must approve ${access} for this project in the private CLI policy`);
}

const types = {
  string: (value: unknown) => typeof value === "string" && !!value.trim() && value.length <= 4096 && !value.includes("\0"),
  signed: (value:unknown) => Number.isSafeInteger(value) && Math.abs(value as number)<=0x7fffffff,
  integer: (value: unknown) => Number.isSafeInteger(value) && (value as number) >= 0 && (value as number) <= 0x7fffffff,
  positive: (value: unknown) => types.integer(value) && value !== 0,
  boolean: (value: unknown) => typeof value === "boolean",
  scalar: (value: unknown) => types.boolean(value) || types.string(value) || types.integer(value),
  text: (value: unknown) => typeof value === "string" && value.length <= 65536 && !value.includes("\0"),
};
type Kind = keyof typeof types;
export type Schema = Record<string, Kind | `${Kind}?`>;
type ValueOf<T> = T extends `${infer U}?` ? ValueOf<U> | undefined :
  T extends "integer" | "positive" | "signed" ? number : T extends "boolean" ? boolean : T extends "scalar" ? string | boolean | number : string;
type Args<S extends Schema> = { [K in keyof S]: ValueOf<S[K]> };
export function validate<S extends Schema>(schema: S, input: Record<string, unknown>): Args<S> {
  for (const key of Object.keys(input)) {
    if (!Object.hasOwn(schema, key)) fail("invalid_arguments", `Unexpected parameter: ${key}`);
  }
  for (const [key, type] of Object.entries(schema)) {
    if (!Object.hasOwn(input, key) && type.endsWith("?")) continue;
    if (!types[type.replace(/\?$/, "") as Kind](input[key])) fail("invalid_arguments", `${key}: expected ${type}`);
  }
  return input as Args<S>;
}
export interface Command {
  access: Access;
  schema: Schema;
  run(ctx: Context): Promise<unknown>;
}
export function command<const S extends Schema>(access: Access, schema: S, run: (ctx: Context, args: Args<S>) => unknown): Command {
  return { access, schema, async run(ctx) {
    const values = validate(schema, ctx.params);
    check(ctx, access);
    const result = await run(ctx, values);
    check(ctx, access);
    return result;
  } };
}

export async function cancellable<T>(ctx: Context, start: (id: number) => Promise<T>) {
  check(ctx);
  const request = nextRequestId();
  const cancel = () => void commands.cancelRequest(request).catch(() => {});
  ctx.signal.addEventListener("abort", cancel, { once: true });
  try { return await start(request); } finally { ctx.signal.removeEventListener("abort", cancel); }
}

/** Observe the same state the UI renders; subscribe before work that can finish synchronously. */
export function until<T>(ctx: Context, subscribe: (wake: () => void) => () => void, read: () => T | undefined): Promise<T> {
  check(ctx);
  const initial = read();
  if (initial !== undefined) return Promise.resolve(initial);
  let resolve!: (result:T) => void;
  let reject!: (reason:unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  const abort = () => reject(new CliError("timeout", "No completion event before the deadline"));
  const wake = () => {
    try {
      check(ctx);
      const current = read();
      if (current !== undefined) resolve(current);
    } catch (error) { reject(error); }
  };
  ctx.signal.addEventListener("abort", abort, { once: true });
  const off = subscribe(wake);
  wake();
  return promise.finally(() => { off(); ctx.signal.removeEventListener("abort", abort); });
}
export function rendered<T>(ctx: Context, read: () => T | undefined): Promise<T> {
  return until(ctx, wake => {
    const observer = new MutationObserver(wake);
    observer.observe(document.documentElement, { attributes: true, childList: true, subtree: true, characterData: true });
    const resize = new ResizeObserver(wake);
    resize.observe(document.documentElement);
    document.addEventListener("scroll", wake, true);
    return () => { observer.disconnect(); resize.disconnect(); document.removeEventListener("scroll",wake,true); };
  }, read);
}
export function page<T>(values: readonly T[], offset = 0, limit = 100) {
  if (limit < 1 || limit > 500) fail("invalid_arguments", "limit must be 1..500");
  const next = offset + limit;
  return { total: values.length, offset, items: values.slice(offset,next), next: next < values.length ? next : null };
}
export const pagination = { offset: "integer?", limit: "positive?" } as const;
