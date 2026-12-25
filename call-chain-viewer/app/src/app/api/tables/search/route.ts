import { NextRequest } from 'next/server';
import { searchTablesAndColumns, parseProjectKeysParam } from '@/lib/jacg-db';
import { ok, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('tables-search');

export async function GET(req: NextRequest) {
  try {
    const { searchParams } = new URL(req.url);
    const q = (searchParams.get('q') || '').trim();
    const projectParam = searchParams.get('project') || searchParams.get('projects');

    if (!q) {
      return ok({ tableMatches: [], columnMatches: [] });
    }
    if (q.length < 2) {
      return ok({ tableMatches: [], columnMatches: [] });
    }

    const { projects: projectKeys, invalid } = parseProjectKeysParam(projectParam);
    if (invalid.length > 0) return badRequest(`Invalid project: ${invalid.join(',')}`);

    const result = searchTablesAndColumns(q, projectKeys);
    return ok(result);
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Search failed:', error);
    return ok({ tableMatches: [], columnMatches: [], error: message });
  }
}
