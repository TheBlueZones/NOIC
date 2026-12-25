// 方法搜索 API - 基于 java-all-call-graph 多项目数据

import { NextRequest } from 'next/server';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';
import { buildMethodsSearchResponse, parseMethodsSearchParams } from './methods-search';

const log = createLogger('methods');

/** GET /api/methods - 搜索方法（跨项目） */
export async function GET(request: NextRequest) {
  try {
    const parsed = parseMethodsSearchParams(request.nextUrl.searchParams);
    if (parsed.invalid.length > 0) return badRequest(`Invalid project(s): ${parsed.invalid.join(',')}`);
    return ok(buildMethodsSearchResponse(parsed));
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to search methods:', error);
    return fail(`Failed to search methods: ${message}`);
  }
}
