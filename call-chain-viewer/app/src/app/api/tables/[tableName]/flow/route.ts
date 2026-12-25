// 表数据流向分析 API — 分析哪些接口对指定表进行了 CRUD 操作

import { NextRequest } from 'next/server';
import {
  getTableMapperOps, getProjectSourceDbs, getAllControllers, t, parseMethodName,
  isKnownProjectKey, normalizeProjectKey, getProjectKeys, getScheduledTaskAnnotationNamePattern,
  type EntryType, type SqlOpType, type MapperTableOp,
} from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';
import type { MethodAnnotationRow, CallerHashRow } from '@/types/db-rows';

const log = createLogger('table-flow');

interface FlowEntry {
  entryType: EntryType;
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  project: string;
  showUri?: string;
  jobName?: string;
}

interface MapperOpWithEntries {
  mapperClassName: string;
  mapperMethodName: string;
  methodHash: string | null;
  resolvedProject: string | null;
  entries: FlowEntry[];
}

interface FlowResult {
  table: string;
  project: string;
  operations: Record<SqlOpType, MapperOpWithEntries[]>;
  stats: {
    selectCount: number;
    insertCount: number;
    updateCount: number;
    deleteCount: number;
    totalEntries: number;
  };
}

const MAX_DEPTH = 15;
const MAX_ENTRIES_PER_MAPPER = 50;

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

    // 1. 查询所有操作该表的 Mapper 方法
    const mapperOps = getTableMapperOps(tableName, project);

    if (mapperOps.length === 0) {
      return ok({
        table: tableName,
        project,
        operations: { select: [], insert: [], update: [], delete: [] },
        stats: { selectCount: 0, insertCount: 0, updateCount: 0, deleteCount: 0, totalEntries: 0 },
      } satisfies FlowResult);
    }

    // 2. 按操作类型分组
    const grouped: Record<SqlOpType, MapperTableOp[]> = {
      select: [], insert: [], update: [], delete: [],
    };
    for (const op of mapperOps) {
      grouped[op.sqlOp].push(op);
    }

    // 3. 对每个有 methodHash 的 Mapper 方法做 BFS 反向追溯
    const operations: Record<SqlOpType, MapperOpWithEntries[]> = {
      select: [], insert: [], update: [], delete: [],
    };

    let totalEntries = 0;

    for (const opType of ['select', 'insert', 'update', 'delete'] as SqlOpType[]) {
      for (const mapper of grouped[opType]) {
        const item: MapperOpWithEntries = {
          mapperClassName: mapper.mapperSimpleClassName,
          mapperMethodName: mapper.mapperMethodName,
          methodHash: mapper.methodHash,
          resolvedProject: mapper.resolvedProject,
          entries: [],
        };

        if (mapper.methodHash) {
          const traceProject = mapper.resolvedProject || project;
          item.entries = traceToEntries(traceProject, mapper.methodHash);
          totalEntries += item.entries.length;
        }

        operations[opType].push(item);
      }
    }

    const result: FlowResult = {
      table: tableName,
      project,
      operations,
      stats: {
        selectCount: operations.select.reduce((s, m) => s + m.entries.length, 0),
        insertCount: operations.insert.reduce((s, m) => s + m.entries.length, 0),
        updateCount: operations.update.reduce((s, m) => s + m.entries.length, 0),
        deleteCount: operations.delete.reduce((s, m) => s + m.entries.length, 0),
        totalEntries,
      },
    };

    return ok(result);
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Table flow analysis error:', error);
    return fail(`Table flow analysis error: ${message}`);
  }
}

/** BFS 反向追溯：从 Mapper method_hash 向上找到入口接口 */
function traceToEntries(project: string, startHash: string): FlowEntry[] {
  const canonicalProject = normalizeProjectKey(project);
  const sourceDb = getProjectSourceDbs(canonicalProject).find(({ db, source }) => {
    const row = db.prepare(`
      SELECT method_hash
      FROM ${t('jacg_method_info', canonicalProject, source)}
      WHERE method_hash = ?
      LIMIT 1
    `).get(startHash) as { method_hash: string } | undefined;
    return Boolean(row);
  });
  if (!sourceDb) return [];
  const { db, source } = sourceDb;
  const results: FlowEntry[] = [];

  // HTTP 入口
  const controllers = getAllControllers(canonicalProject);
  const controllerHashes = new Set(controllers.map(c => c.methodHash));
  const controllerMap = new Map(controllers.map(c => [c.methodHash, c]));

  // 定时任务入口
  const jobHashes = new Set<string>();
  const jobMap = new Map<string, { jobName: string; simpleClassName: string; fullMethod: string }>();
  try {
    const annotationPattern = getScheduledTaskAnnotationNamePattern();
    if (annotationPattern) {
      const rows = db.prepare(`
        SELECT method_hash, attribute_value, full_method, simple_class_name
        FROM ${t('jacg_method_annotation', canonicalProject, source)}
        WHERE annotation_name LIKE ? AND attribute_name = 'value'
      `).all(annotationPattern) as MethodAnnotationRow[];
      for (const row of rows) {
        jobHashes.add(row.method_hash);
        jobMap.set(row.method_hash, {
          jobName: row.attribute_value,
          simpleClassName: row.simple_class_name,
          fullMethod: row.full_method,
        });
      }
    }
  } catch { /* ignore */ }

  // BFS
  const visited = new Set<string>();
  const queue: string[] = [startHash];
  let head = 0;
  let depth = 0;
  let levelSize = 1;

  const stmtCallers = db.prepare(`
    SELECT DISTINCT caller_method_hash
    FROM ${t('jacg_method_call', canonicalProject, source)}
    WHERE callee_method_hash = ?
  `);

  const entryDedup = new Set<string>();

  while (head < queue.length && depth <= MAX_DEPTH) {
    const nextLevelSize = { count: 0 };

    for (let i = 0; i < levelSize && head < queue.length; i++) {
      if (results.length >= MAX_ENTRIES_PER_MAPPER) break;

      const hash = queue[head++];
      if (visited.has(hash)) continue;
      visited.add(hash);

      // HTTP 入口
      if (controllerHashes.has(hash)) {
        const ctrl = controllerMap.get(hash)!;
        const key = `http:${hash}`;
        if (!entryDedup.has(key)) {
          entryDedup.add(key);
          results.push({
            entryType: 'http',
            methodHash: hash,
            simpleClassName: ctrl.simpleClassName,
            methodName: parseMethodName(ctrl.fullMethod),
            fullMethod: ctrl.fullMethod,
            project: canonicalProject,
            showUri: ctrl.showUri,
          });
        }
        continue;
      }

      // 定时任务入口
      if (jobHashes.has(hash)) {
        const job = jobMap.get(hash)!;
        const key = `job:${hash}`;
        if (!entryDedup.has(key)) {
          entryDedup.add(key);
          results.push({
            entryType: 'job',
            methodHash: hash,
            simpleClassName: job.simpleClassName,
            methodName: parseMethodName(job.fullMethod),
            fullMethod: job.fullMethod,
            project: canonicalProject,
            jobName: job.jobName,
          });
        }
        continue;
      }

      // 继续向上追溯
      const callers = stmtCallers.all(hash) as CallerHashRow[];
      for (const caller of callers) {
        if (!visited.has(caller.caller_method_hash)) {
          queue.push(caller.caller_method_hash);
          nextLevelSize.count++;
        }
      }
    }

    depth++;
    levelSize = nextLevelSize.count;
  }

  return results;
}
