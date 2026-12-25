// 接口描述 API — 支持手动修改 api_info 的 action 和 description

import { NextRequest } from 'next/server';
import { upsertApiInfo, getApiInfo } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('api-info');

/** GET /api/api-info?methodHash=xxx — 获取接口信息 */
export async function GET(request: NextRequest) {
  try {
    const methodHash = request.nextUrl.searchParams.get('methodHash');
    if (!methodHash) {
      return badRequest('Missing methodHash');
    }

    const info = getApiInfo(methodHash);
    return ok({ info });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get api info:', error);
    return fail(`Failed to get api info: ${message}`);
  }
}

/** PUT /api/api-info — 更新接口功能名称和描述 */
export async function PUT(request: NextRequest) {
  try {
    const body = await request.json();
    const { methodHash, action, description } = body;

    if (!methodHash || typeof methodHash !== 'string') {
      return badRequest('methodHash is required and must be a string');
    }
    if (action !== undefined && typeof action !== 'string') {
      return badRequest('action must be a string');
    }
    if (description !== undefined && typeof description !== 'string') {
      return badRequest('description must be a string');
    }

    upsertApiInfo(methodHash, action || '', description || '');
    return ok({ updated: true });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to update api info:', error);
    return fail(`Failed to update api info: ${message}`);
  }
}
