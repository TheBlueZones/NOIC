// 方法语义信息 API — 支持手动修改 desc/tag

import { NextRequest } from 'next/server';
import { upsertMethodInfo, getMethodSemantics } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('method-info');

/** GET /api/method-info?methodHash=xxx — 获取方法语义信息 */
export async function GET(request: NextRequest) {
  try {
    const methodHash = request.nextUrl.searchParams.get('methodHash');
    if (!methodHash) {
      return badRequest('Missing methodHash');
    }

    const info = getMethodSemantics(methodHash);
    return ok({ info });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get method info:', error);
    return fail(`Failed to get method info: ${message}`);
  }
}

/** PUT /api/method-info — 更新方法语义信息 */
export async function PUT(request: NextRequest) {
  try {
    const body = await request.json();
    const { methodHash, tag, description, funcDesc } = body;

    if (!methodHash || typeof methodHash !== 'string') {
      return badRequest('methodHash is required and must be a string');
    }
    if (tag !== undefined && typeof tag !== 'string') {
      return badRequest('tag must be a string');
    }
    if (description !== undefined && typeof description !== 'string') {
      return badRequest('description must be a string');
    }
    if (funcDesc !== undefined && typeof funcDesc !== 'string') {
      return badRequest('funcDesc must be a string');
    }

    upsertMethodInfo(methodHash, tag || '', description || '', funcDesc);
    return ok({ updated: true });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to update method info:', error);
    return fail(`Failed to update method info: ${message}`);
  }
}
