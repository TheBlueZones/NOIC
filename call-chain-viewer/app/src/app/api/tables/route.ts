
import { NextRequest } from 'next/server';
import { getBusinessTables, parseProjectKeysParam } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('tables');

export async function GET(req: NextRequest) {
  try {
    const { searchParams } = new URL(req.url);
    const projectParam = searchParams.get('project') || searchParams.get('projects');

    const { projects: projectKeys, invalid } = parseProjectKeysParam(projectParam);
    if (invalid.length > 0) return badRequest(`Invalid project: ${invalid.join(',')}`);

    const tables = getBusinessTables(projectKeys);
    return ok({ tables });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get tables:', error);
    return fail(`Failed to get tables: ${message}`);
  }
}
