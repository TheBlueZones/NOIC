import type { GradleProject, RunConfig } from "@/platform/ipc";
import { useBuildModel } from "@/platform/buildModel";

const slashes = (path: string) => path.replace(/\\/g, "/");

const gradleProjects = (): GradleProject[] => (useBuildModel.getState().model?.gradle ?? []).flatMap((g) => g.projects);

const projectOf = (module: string) => gradleProjects().find((p) => slashes(p.dir) === slashes(module));

/** The `Test` tasks running the source folder that holds `path` (project-relative). */
function tasksHolding(module: string, path: string) {
  const target = slashes(path);
  const holds = (folder: string) => target === slashes(folder) || target.startsWith(`${slashes(folder)}/`);
  return (projectOf(module)?.testTasks ?? []).filter((t) => t.sourceFolders.some(holds));
}

export function unitTestTaskFor(module: string, path: string | undefined): string {
  const fallback = "test";
  if (path === undefined) return fallback;
  const holding = tasksHolding(module, path);
  return holding.find((t) => t.name === "test")?.name ?? holding[0]?.name ?? fallback;
}

/**
 * The Gradle test source folder holding `path` (project-relative), as Gradle reported it, and the
 * package folders below it (`""` for the source folder itself).
 */
export function gradleTestFolder(path: string): { folder: string; packagePath: string } | null {
  const target = slashes(path);
  for (const folder of gradleProjects().flatMap((p) => (p.testTasks ?? []).flatMap((t) => t.sourceFolders))) {
    const f = slashes(folder);
    if (target === f) return { folder: f, packagePath: "" };
    if (target.startsWith(`${f}/`)) return { folder: f, packagePath: target.slice(f.length + 1) };
  }
  return null;
}

/**
 * The Gradle build and project path a module directory belongs to. `null` for non-Gradle
 * bases and modules the base configuration already runs. Without a loaded model, the Gradle
 * path is guessed from the directory's segments below the build: right for the standard
 * layout the wrapper itself implies.
 */
function gradleOwnerFor(module: string, base: RunConfig): { dir: string | null; path: string } | null {
  if (base.kind !== "gradle" || !module || module === base.cwd) return null;
  const dir = module.replace(/\\/g, "/");
  const gradle = useBuildModel
    .getState()
    .model?.gradle?.find((g) => g.projects.some((p) => p.dir.replace(/\\/g, "/") === dir));
  const project = gradle?.projects.find((p) => p.dir.replace(/\\/g, "/") === dir);
  const build = (base.cwd ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const inBuild = build && dir.startsWith(`${build}/`) ? dir.slice(build.length + 1) : dir;
  return {
    dir: gradle ? gradle.dir || null : base.cwd,
    path: project?.path ?? `:${inBuild.split("/").join(":")}`,
  };
}

/**
 * `base`, a Gradle test configuration, narrowed to the subproject in `module`: it runs from the
 * build root, where `./gradlew` resolves, with its `test` task qualified by the subproject's
 * Gradle path (`services/api` → `:services:api:test`). `--tests` on the plain `test` task
 * filters every subproject's tests, and one without a match fails the build ("No tests found
 * for given includes") before the subproject holding the test runs. With `path`, the file or
 * folder to test, the task is the one running its source set (`integrationTest` for a JVM test
 * suite): `test` finds no test outside its own source set either.
 */
export function inGradleModule(base: RunConfig, module: string, path?: string): RunConfig {
  if (base.kind !== "gradle") return base;
  const task = unitTestTaskFor(module, path);
  const owner = gradleOwnerFor(module, base);
  if (!owner && task === "test") return base;
  return {
    ...base,
    cwd: owner ? owner.dir : base.cwd,
    args: base.args.map((a) => (a === "test" ? (owner ? `${owner.path}:${task}` : task) : a)),
  };
}
