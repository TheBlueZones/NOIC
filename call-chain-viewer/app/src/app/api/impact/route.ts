// 影响面分析 API — 输入类名或方法，找出所有受影响的入口接口（含跨项目 Dubbo 追溯）

import { NextRequest } from 'next/server';
import {
  clampInt,
  isKnownProjectKey,
  normalizeProjectKey,
} from '@/lib/jacg-db';
import { ok, fail, badRequest, notFound } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';
import { analyzeImpactTargets, collectImpactTargets } from './impact-service';

const log = createLogger('impact');

export async function GET(request: NextRequest) {
  try {
    const searchParams = request.nextUrl.searchParams;
    const className = searchParams.get('className');
    const methodHash = searchParams.get('methodHash');
    const project = searchParams.get('project');
    const query = searchParams.get('q');
    const maxDepth = clampInt(searchParams.get('maxDepth'), 15, 1, 30);
    if (project && !isKnownProjectKey(project)) {
      return badRequest(`Invalid project: ${project}`);
    }
    const canonicalProject = project ? normalizeProjectKey(project) : null;

    if (!((methodHash && project) || className || query)) {
      return badRequest('className, methodHash+project, or q is required');
    }

    const targets = collectImpactTargets({ className, methodHash, canonicalProject, query });
    if (targets.length === 0) {
      return notFound('No matching methods found');
    }

    return ok(analyzeImpactTargets(targets, maxDepth));
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Impact analysis error:', error);
    return fail(`Impact analysis error: ${message}`);
  }
}
