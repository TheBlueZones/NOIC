import { NextRequest, NextResponse } from 'next/server';
import { loadSnapshotBundle, SnapshotRepositoryError } from '@/lib/code-logic/snapshot-repository';

export const dynamic = 'force-dynamic';

function errorResponse(status: number, code: string, message: string): NextResponse {
  return NextResponse.json({ error: { code, message } }, { status });
}

export async function GET(request: NextRequest): Promise<NextResponse> {
  const snapshotId = request.nextUrl.searchParams.get('snapshot');
  if (!snapshotId) return errorResponse(400, 'snapshot-id-required', 'snapshot query parameter is required');
  try {
    const bundle = loadSnapshotBundle(snapshotId);
    return NextResponse.json({
      snapshotId: bundle.snapshotId,
      snapshot: bundle.snapshot,
      behaviorModel: bundle.behaviorModel,
      scenarios: bundle.scenarios.map(({ kind, id, snapshotId: sid, behaviorModelId, name, limits }) => ({ kind, id, snapshotId: sid, behaviorModelId, name, limits })),
    });
  } catch (error) {
    if (error instanceof SnapshotRepositoryError) {
      const status = error.code === 'snapshot-not-found' ? 404 : 400;
      return errorResponse(status, error.code, error.message);
    }
    return errorResponse(500, 'snapshot-load-failed', 'snapshot could not be loaded');
  }
}
