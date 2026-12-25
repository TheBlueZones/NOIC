import { NextRequest, NextResponse } from 'next/server';
import { loadSnapshotBundle, SnapshotRepositoryError } from '@/lib/code-logic/snapshot-repository';
import { runScenario } from '@/lib/code-logic/scenario-runner';
import { validateCodeLogicArtifact } from '@/lib/code-logic/validate-code-logic';
import type { ExecutionLimits } from '@/types/code-logic';

export const dynamic = 'force-dynamic';

const MAX_BODY_BYTES = 64 * 1024;
const LIMIT_KEYS: (keyof ExecutionLimits)[] = ['maxSteps', 'maxLoopIterations', 'maxCallDepth', 'maxEvents', 'maxOutputBytes'];

function errorResponse(status: number, code: string, message: string): NextResponse {
  return NextResponse.json({ error: { code, message } }, { status });
}

function sanitizeLimits(base: ExecutionLimits, override: unknown): ExecutionLimits {
  if (override === undefined || override === null) return base;
  if (typeof override !== 'object' || Array.isArray(override)) return base;
  const result = { ...base };
  for (const key of LIMIT_KEYS) {
    const value = (override as Record<string, unknown>)[key];
    if (typeof value === 'number' && Number.isInteger(value) && value >= 1 && value <= 100_000) result[key] = value;
  }
  return result;
}

export async function POST(request: NextRequest): Promise<NextResponse> {
  let body: unknown;
  const raw = await request.text();
  if (Buffer.byteLength(raw, 'utf8') > MAX_BODY_BYTES) return errorResponse(413, 'request-too-large', 'request body exceeds the size budget');
  try {
    body = JSON.parse(raw);
  } catch {
    return errorResponse(400, 'invalid-json', 'request body must be valid JSON');
  }
  if (body === null || typeof body !== 'object' || Array.isArray(body)) return errorResponse(400, 'invalid-body', 'request body must be an object');
  const { snapshot: snapshotId, scenarioId, limits } = body as Record<string, unknown>;
  if (typeof snapshotId !== 'string' || typeof scenarioId !== 'string') return errorResponse(400, 'invalid-body', 'snapshot and scenarioId are required strings');
  try {
    const bundle = loadSnapshotBundle(snapshotId);
    const scenario = bundle.scenarios.find(candidate => candidate.id === scenarioId);
    if (!scenario) return errorResponse(404, 'scenario-not-found', 'scenario not found in snapshot');
    const effective = { ...scenario, limits: sanitizeLimits(scenario.limits, limits) };
    validateCodeLogicArtifact(effective, { snapshot: bundle.snapshot, behaviorModel: bundle.behaviorModel, scenarios: [effective], stubs: bundle.stubs });
    const trace = runScenario({ snapshot: bundle.snapshot, behaviorModel: bundle.behaviorModel, scenario: effective, stubs: bundle.stubs });
    validateCodeLogicArtifact(trace, { snapshot: bundle.snapshot, behaviorModel: bundle.behaviorModel, scenarios: [effective], stubs: bundle.stubs });
    return NextResponse.json({ snapshotId: bundle.snapshotId, scenarioId, trace });
  } catch (error) {
    if (error instanceof SnapshotRepositoryError) {
      const status = error.code === 'snapshot-not-found' ? 404 : 400;
      return errorResponse(status, error.code, error.message);
    }
    return errorResponse(500, 'scenario-run-failed', 'scenario execution failed');
  }
}
