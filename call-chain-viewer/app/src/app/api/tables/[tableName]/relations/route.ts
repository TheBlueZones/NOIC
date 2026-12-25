// 表关联关系 API — 分析指定表与哪些表有关联（SQL JOIN + 列名推导）

import { NextRequest } from 'next/server';
import { getProjectKeys, getTableRelations, isKnownProjectKey, normalizeProjectKey } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('table-relations');

export async function GET(
  req: NextRequest,
  { params }: { params: Promise<{ tableName: string }> }
) {
  try {
    const { tableName } = await params;
    const { searchParams } = new URL(req.url);
    const projectParam = searchParams.get('project') || getProjectKeys()[0];

    if (!projectParam) {
      return badRequest('No project configured');
    }

    if (!isKnownProjectKey(projectParam)) {
      return badRequest(`Invalid project: ${projectParam}`);
    }
    const project = normalizeProjectKey(projectParam);

    const relations = getTableRelations(tableName);

    return ok({
      table: tableName,
      project,
      relations,
      stats: {
        total: relations.length,
        sqlJoinCount: relations.filter(r => r.relationType === 'sql_join').length,
        columnHintCount: relations.filter(r => r.relationType === 'column_hint').length,
      },
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Table relations analysis error:', error);
    return fail(`Table relations analysis error: ${message}`);
  }
}
