import { readdirSync, readFileSync, realpathSync } from 'node:fs';
import path from 'node:path';
import type { AnalysisSnapshot, BehaviorModel, Scenario, StubDefinition } from '@/types/code-logic';
import { validateCodeLogicArtifact, type ValidationContext } from '@/lib/code-logic/validate-code-logic';

export class SnapshotRepositoryError extends Error {
  constructor(readonly code: string, message: string) {
    super(message);
    this.name = 'SnapshotRepositoryError';
  }
}

export interface SnapshotBundle {
  snapshotId: string;
  snapshot: AnalysisSnapshot;
  behaviorModel: BehaviorModel;
  scenarios: Scenario[];
  stubs: StubDefinition[];
}

const SNAPSHOT_ID_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;
const MAX_BUNDLE_BYTES = 4 * 1024 * 1024;

function defaultRoot(): string {
  return path.join(process.cwd(), 'demo-data', 'code-logic');
}

function assertSnapshotId(snapshotId: string): void {
  if (!SNAPSHOT_ID_PATTERN.test(snapshotId) || snapshotId === 'latest') {
    throw new SnapshotRepositoryError('invalid-snapshot-id', `invalid snapshot id: ${snapshotId}`);
  }
}

function realpathInside(rootDir: string, candidate: string): string {
  const root = realpathSync(rootDir);
  let resolved: string;
  try {
    resolved = realpathSync(candidate);
  } catch {
    throw new SnapshotRepositoryError('snapshot-not-found', `snapshot-not-found: ${path.basename(candidate)}`);
  }
  if (resolved !== root && !resolved.startsWith(root + path.sep)) {
    throw new SnapshotRepositoryError('snapshot-out-of-root', 'snapshot path escapes the configured root');
  }
  return resolved;
}

export function resolveSnapshotDir(snapshotId: string, options: { rootDir?: string } = {}): string {
  assertSnapshotId(snapshotId);
  const rootDir = options.rootDir ?? defaultRoot();
  const candidate = path.join(rootDir, snapshotId);
  const resolved = realpathInside(rootDir, candidate);
  if (resolved !== path.join(realpathSync(rootDir), snapshotId)) {
    throw new SnapshotRepositoryError('snapshot-out-of-root', 'snapshot path must be a direct child of the root');
  }
  return resolved;
}

export function listSnapshotIds(options: { rootDir?: string } = {}): string[] {
  const rootDir = options.rootDir ?? defaultRoot();
  const root = realpathSync(rootDir);
  return readdirSync(root, { withFileTypes: true })
    .filter(entry => entry.isDirectory() && SNAPSHOT_ID_PATTERN.test(entry.name))
    .map(entry => entry.name)
    .sort();
}

function readJson(file: string): unknown {
  let raw: string;
  try {
    raw = readFileSync(file, 'utf8');
  } catch {
    throw new SnapshotRepositoryError('snapshot-not-found', `snapshot-not-found: missing bundle file ${path.basename(file)}`);
  }
  if (Buffer.byteLength(raw, 'utf8') > MAX_BUNDLE_BYTES) {
    throw new SnapshotRepositoryError('bundle-too-large', 'snapshot bundle exceeds the size budget');
  }
  try {
    return JSON.parse(raw);
  } catch {
    throw new SnapshotRepositoryError('bundle-corrupt', `invalid JSON in ${path.basename(file)}`);
  }
}

export function loadSnapshotBundle(snapshotId: string, options: { rootDir?: string } = {}): SnapshotBundle {
  const dir = resolveSnapshotDir(snapshotId, options);
  let snapshot: AnalysisSnapshot;
  let behaviorModel: BehaviorModel;
  try {
    snapshot = validateCodeLogicArtifact(readJson(path.join(dir, 'snapshot.json'))) as AnalysisSnapshot;
    behaviorModel = readJson(path.join(dir, 'behavior.json')) as BehaviorModel;
  } catch (error) {
    if (error instanceof SnapshotRepositoryError) throw error;
    throw new SnapshotRepositoryError('bundle-corrupt', 'snapshot bundle is invalid');
  }
  const scenariosRaw = readJson(path.join(dir, 'scenarios.json'));
  const stubsRaw = readJson(path.join(dir, 'stubs.json'));
  const scenarios = (Array.isArray(scenariosRaw) ? scenariosRaw : (scenariosRaw as { scenarios: unknown[] }).scenarios).map(entry => entry as Scenario);
  const stubs = (Array.isArray(stubsRaw) ? stubsRaw : (stubsRaw as { stubs: unknown[] }).stubs).map(entry => entry as StubDefinition);
  const context: ValidationContext = { snapshot, behaviorModel, scenarios, stubs };
  try {
    validateCodeLogicArtifact(behaviorModel, context);
    for (const scenario of scenarios) validateCodeLogicArtifact(scenario, context);
  } catch {
    throw new SnapshotRepositoryError('bundle-corrupt', 'snapshot bundle is invalid');
  }
  return { snapshotId, snapshot, behaviorModel, scenarios, stubs };
}
