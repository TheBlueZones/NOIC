// 反向查询 API - 基于 java-all-call-graph 多项目数据

import { NextRequest } from 'next/server';
import { getMethodByHash, clampInt, resolveMethodTarget, isKnownProjectKey } from '@/lib/jacg-db';
import { findCallersToEntriesCrossProject, findDirectCallers } from '@/lib/reverse-query';
import { ok, fail, badRequest, notFound, conflict } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('reverse');

export async function GET(request: NextRequest) {
  try {
    const searchParams = request.nextUrl.searchParams;

    const methodHash = searchParams.get('methodHash');
    const project = searchParams.get('project');
    const query = searchParams.get('q') || searchParams.get('query');
    const maxDepth = clampInt(searchParams.get('maxDepth'), 15, 1, 30);
    const mode = searchParams.get('mode') || 'entries'; // entries | direct

    if (project && !isKnownProjectKey(project)) {
      return badRequest(`Invalid project: ${project}`);
    }

    const resolved = resolveMethodTarget({ methodHash, project, query });

    switch (resolved.type) {
      case 'bad_request':
        return badRequest(resolved.message);
      case 'not_found':
        return notFound(resolved.message);
      case 'multiple':
        return conflict(
          'Multiple methods found, please specify methodHash + project',
          resolved.candidates.map(m => ({
            project: m.project,
            methodHash: m.methodHash,
            simpleClassName: m.simpleClassName,
            methodName: m.methodName,
            fullMethod: m.fullMethod,
          }))
        );
      case 'resolved': {
        const { methodHash: targetHash, project: targetProject } = resolved.target;

        // 直接调用者模式
        if (mode === 'direct') {
          const directCallers = findDirectCallers(targetHash, targetProject);
          const method = getMethodByHash(targetHash, targetProject);

          return ok({
            targetMethod: method ? {
              methodHash: method.methodHash,
              simpleClassName: method.simpleClassName,
              methodName: method.methodName,
              fullMethod: method.fullMethod,
            } : undefined,
            directCallers,
          });
        }

        // 入口查找模式（含跨项目 Dubbo 追溯）
        const result = findCallersToEntriesCrossProject(targetHash, targetProject, { maxDepth });

        return ok({
          targetMethod: result.targetMethod,
          entries: result.entries,
          crossProjectEntries: result.crossProjectEntries,
          dubboInterface: result.dubboInterface || null,
        });
      }
    }
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to reverse query:', error);
    return fail(`Failed to reverse query: ${message}`);
  }
}
