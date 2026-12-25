// 调用链生成 API - 基于 java-all-call-graph 多项目数据

import { NextRequest, NextResponse } from 'next/server';
import {
  searchControllersByUri,
  getMethodByHash,
  getApiInfo,
  searchMethods,
  clampInt,
  parseMethodName,
  getSemanticsDbPath,
  isKnownProjectKey,
  normalizeProjectKey,
} from '@/lib/jacg-db';
import {
  buildCallChainFromController,
  buildCallChainFromMethodHash,
} from '@/lib/jacg-chain-builder';
import { toYaml } from '@/lib/dsl';
import { CacheManager } from '@/lib/cache-manager';
import { createLogger } from '@/lib/logger';
import { ok, fail, notFound, conflict } from '@/lib/api-response';
import type { CallChainDoc } from '@/types/dsl';

export const dynamic = 'force-dynamic';

const log = createLogger('chain');

let chainCache: CacheManager<CallChainDoc> | null = null;

function getChainCache(): CacheManager<CallChainDoc> {
  if (!chainCache) {
    chainCache = new CacheManager<CallChainDoc>({
      watchFilePath: getSemanticsDbPath(),
    });
  }
  return chainCache;
}

/** GET /api/chain - 获取调用链 */
export async function GET(request: NextRequest) {
  try {
    const searchParams = request.nextUrl.searchParams;

    const methodHash = searchParams.get('methodHash');
    const projectParam = searchParams.get('project');
    if (projectParam && !isKnownProjectKey(projectParam)) {
      return fail(`Invalid project: ${projectParam}`, 400);
    }
    const project = projectParam ? normalizeProjectKey(projectParam) : null;
    const uri = searchParams.get('uri');
    const query = searchParams.get('q') || searchParams.get('query');
    const maxDepth = clampInt(searchParams.get('maxDepth'), 15, 1, 30);
    const format = searchParams.get('format') || 'json';

    // 构建缓存 key
    const cacheKey = methodHash && project
      ? `hash:${methodHash}:${project}:${maxDepth}`
      : uri
        ? `uri:${uri}:${maxDepth}`
        : null;
    const cache = cacheKey ? getChainCache() : null;

    // 命中缓存直接返回
    if (cacheKey && cache) {
      const cached = cache.get(cacheKey);
      if (cached) {
        if (format === 'yaml') {
          return new NextResponse(toYaml(cached), {
            headers: { 'Content-Type': 'text/yaml' },
          });
        }
        return ok({ chain: cached });
      }
    }

    let doc: CallChainDoc;

    // 方式1: 通过 methodHash + project 直接查询
    if (methodHash && project) {
      const chain = buildCallChainFromMethodHash(methodHash, project, { maxDepth });
      const method = getMethodByHash(methodHash, project);
      const apiInfo = getApiInfo(methodHash);
      doc = {
        version: '1.0',
        entry: {
          type: 'internal',
          path: method?.fullMethod || methodHash,
          handler: method ? `${method.simpleClassName}#${method.methodName}` : methodHash,
          file: method ? `${method.simpleClassName}.java` : 'unknown',
          description: apiInfo?.description || undefined,
          funcDesc: apiInfo?.action || undefined,
          methodHash,
        },
        chain,
      };
    }
    // 方式2: 通过 URI 查询 Controller（跨项目）
    else if (uri) {
      const controllers = searchControllersByUri(uri, 10);

      if (controllers.length === 0) {
        return notFound(`No controller found for URI: ${uri}`);
      }

      if (controllers.length > 1) {
        const exactMatch = controllers.find(c => c.showUri === uri);
        if (exactMatch) {
          doc = buildCallChainFromController(exactMatch, { maxDepth });
        } else {
          return conflict(
            'Multiple controllers found, please specify exact URI or methodHash+project',
            controllers.map(c => ({
              project: c.project,
              methodHash: c.methodHash,
              simpleClassName: c.simpleClassName,
              methodName: parseMethodName(c.fullMethod),
              fullMethod: c.fullMethod,
              showUri: c.showUri,
            }))
          );
        }
      } else {
        doc = buildCallChainFromController(controllers[0], { maxDepth });
      }
    }
    // 方式3: 通过关键字搜索方法（跨项目）
    else if (query) {
      if (query.includes('/')) {
        const controllers = searchControllersByUri(query, 10);
        if (controllers.length === 1) {
          doc = buildCallChainFromController(controllers[0], { maxDepth });
        } else if (controllers.length > 1) {
          return conflict(
            'Multiple controllers found',
            controllers.map(c => ({
              project: c.project,
              methodHash: c.methodHash,
              simpleClassName: c.simpleClassName,
              methodName: parseMethodName(c.fullMethod),
              fullMethod: c.fullMethod,
              showUri: c.showUri,
            }))
          );
        } else {
          return notFound(`No method found for: ${query}`);
        }
      } else {
        const methods = searchMethods(query, 10);
        if (methods.length === 0) {
          return notFound(`No method found for: ${query}`);
        }
        if (methods.length > 1) {
          return conflict(
            'Multiple methods found',
            methods.map(m => ({
              project: m.project,
              methodHash: m.methodHash,
              simpleClassName: m.simpleClassName,
              methodName: m.methodName,
              fullMethod: m.fullMethod,
            }))
          );
        }

        const method = methods[0];
        const chain = buildCallChainFromMethodHash(method.methodHash, method.project, { maxDepth });
        doc = {
          version: '1.0',
          entry: {
            type: 'internal',
            path: method.fullMethod,
            handler: `${method.simpleClassName}#${method.methodName}`,
            file: `${method.simpleClassName}.java`,
          },
          chain,
        };
      }
    } else {
      return fail('Either methodHash+project, uri, or query is required', 400);
    }

    // 写入缓存
    if (cacheKey && cache) {
      cache.set(cacheKey, doc);
    }

    if (format === 'yaml') {
      const yamlStr = toYaml(doc);
      return new NextResponse(yamlStr, {
        headers: { 'Content-Type': 'text/yaml' },
      });
    }

    return ok({ chain: doc });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to generate chain:', error);
    return fail(`Failed to generate chain: ${message}`);
  }
}
