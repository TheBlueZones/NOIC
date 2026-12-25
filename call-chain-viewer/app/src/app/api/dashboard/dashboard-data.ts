import {
  getStats,
  getProjectSourceDbs,
  t,
  countDubboProviderInterfaces,
  getDubboConsumerInterfaces,
  getAllControllers,
  getSemanticsDb,
  getProjectKeys,
  getSemanticsDbPath,
  normalizeProjectKey,
  countScheduledTasks,
} from '@/lib/jacg-db';
import { CacheManager } from '@/lib/cache-manager';
import { CONFIG } from '@/lib/config';
import { createLogger } from '@/lib/logger';
import type { CountRow, TableOpsRow, TableProjectRow, TableCountRow } from '@/types/db-rows';

const log = createLogger('dashboard');

let dashboardCache: CacheManager<Record<string, unknown>> | null = null;

function getDashboardCache(): CacheManager<Record<string, unknown>> {
  if (!dashboardCache) {
    dashboardCache = new CacheManager<Record<string, unknown>>({
      maxSize: 1,
      ttlMs: CONFIG.cache.ttlMs,
      watchFilePath: getSemanticsDbPath(),
    });
  }
  return dashboardCache;
}

const DASHBOARD_CACHE_KEY = 'dashboard';

function loadCallGraph(project: string): Map<string, string[]> {
  const graph = new Map<string, string[]>();
  for (const { db, source } of getProjectSourceDbs(project)) {
    const rows = db.prepare(`
      SELECT caller_method_hash, callee_method_hash
      FROM ${t('jacg_method_call', project, source)}
      WHERE enabled = 1
    `).all() as { caller_method_hash: string; callee_method_hash: string }[];

    for (const row of rows) {
      const list = graph.get(row.caller_method_hash);
      if (list) {
        list.push(row.callee_method_hash);
      } else {
        graph.set(row.caller_method_hash, [row.callee_method_hash]);
      }
    }
  }
  return graph;
}

function measureDepthInMemory(startHash: string, graph: Map<string, string[]>, maxDepth: number): number {
  const visited = new Set<string>();
  const stack: { hash: string; depth: number }[] = [{ hash: startHash, depth: 0 }];
  let maxFound = 0;

  while (stack.length > 0) {
    const { hash, depth } = stack.pop()!;
    if (visited.has(hash) || depth > maxDepth) continue;
    visited.add(hash);
    maxFound = Math.max(maxFound, depth);

    const callees = graph.get(hash);
    if (callees) {
      for (const callee of callees) {
        if (!visited.has(callee)) {
          stack.push({ hash: callee, depth: depth + 1 });
        }
      }
    }
  }

  return maxFound;
}

export function getDashboardData(): Record<string, unknown> {
  const dashboardCache = getDashboardCache();
  const cached = dashboardCache.get(DASHBOARD_CACHE_KEY);
  if (cached) return cached;

  const baseStats = getStats();
  const baseMap = new Map(baseStats.map(s => [s.project, s]));
  const warnings: string[] = [];

  const sdb = getSemanticsDb();
  let tableCountMap = new Map<string, number>();
  try {
    const tableRows = sdb.prepare('SELECT project, COUNT(*) as count FROM table_info GROUP BY project').all() as TableCountRow[];
    tableCountMap = new Map();
    for (const row of tableRows) {
      const project = normalizeProjectKey(row.project);
      tableCountMap.set(project, (tableCountMap.get(project) || 0) + row.count);
    }
  } catch (e) {
    warnings.push('table count query failed');
    log.warn('table count query failed:', e);
  }

  let totalMapperMethods = 0;
  try {
    totalMapperMethods = (sdb.prepare('SELECT COUNT(DISTINCT mapper_class || \'#\' || method_name) as count FROM mybatis_table_map').get() as CountRow).count;
  } catch (e) {
    warnings.push('mapper count query failed');
    log.warn('mapper count query failed:', e);
  }

  const projectStats: Record<string, unknown>[] = [];
  for (const key of getProjectKeys()) {
    const base = baseMap.get(key) || { controllers: 0, methods: 0, calls: 0 };

    let jobTasks = 0;
    let dubboProviders = 0;
    let dubboConsumers = 0;

    try {
      jobTasks = countScheduledTasks(key);
    } catch (e) {
      warnings.push(`job query failed for ${key}`);
      log.warn(`job query failed for ${key}:`, e);
    }

    try {
      dubboProviders = countDubboProviderInterfaces(key);
    } catch (e) {
      warnings.push(`dubbo provider query failed for ${key}`);
      log.warn(`dubbo provider query failed for ${key}:`, e);
    }

    try {
      dubboConsumers = getDubboConsumerInterfaces(key).size;
    } catch (e) {
      warnings.push(`dubbo consumer query failed for ${key}`);
      log.warn(`dubbo consumer query failed for ${key}:`, e);
    }

    projectStats.push({
      project: key,
      controllers: base.controllers,
      methods: base.methods,
      calls: base.calls,
      tables: tableCountMap.get(key) || 0,
      jobTasks,
      dubboProviders,
      dubboConsumers,
    });
  }

  const totals = {
    controllers: projectStats.reduce((s, p) => s + (p.controllers as number), 0),
    methods: projectStats.reduce((s, p) => s + (p.methods as number), 0),
    calls: projectStats.reduce((s, p) => s + (p.calls as number), 0),
    tables: projectStats.reduce((s, p) => s + (p.tables as number), 0),
    jobTasks: projectStats.reduce((s, p) => s + (p.jobTasks as number), 0),
    dubboProviders: projectStats.reduce((s, p) => s + (p.dubboProviders as number), 0),
    dubboConsumers: projectStats.reduce((s, p) => s + (p.dubboConsumers as number), 0),
    mapperMethods: totalMapperMethods,
  };

  const depMap = new Map<string, number>();
  const implIndex = new Map<string, string>();
  for (const targetKey of getProjectKeys()) {
    try {
      for (const { db, source } of getProjectSourceDbs(targetKey)) {
        const impls = db.prepare(`
          SELECT DISTINCT upward_class_name
          FROM ${t('jacg_extends_impl', targetKey, source)}
          WHERE type = 'i'
        `).all() as { upward_class_name: string }[];
        for (const impl of impls) {
          if (!implIndex.has(impl.upward_class_name)) {
            implIndex.set(impl.upward_class_name, targetKey);
          }
        }
      }
    } catch (e) {
      warnings.push(`impl index failed for ${targetKey}`);
      log.warn(`impl index failed for ${targetKey}:`, e);
    }
  }

  for (const key of getProjectKeys()) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        const refs = db.prepare(`
          SELECT DISTINCT fg.generics_type_nad AS full_interface
          FROM ${t('jacg_field_generics_type', key, source)} fg
          INNER JOIN ${t('jacg_field_annotation', key, source)} fa
            ON fg.simple_class_name = fa.simple_class_name AND fg.field_name = fa.field_name
          WHERE fa.annotation_name LIKE '%DubboReferenceGroup' AND fg.type = 'gt'
        `).all() as { full_interface: string }[];

        for (const ref of refs) {
          const targetKey = implIndex.get(ref.full_interface);
          if (targetKey && targetKey !== key) {
            const depKey = `${key}->${targetKey}`;
            depMap.set(depKey, (depMap.get(depKey) || 0) + 1);
          }
        }
      }
    } catch (e) {
      warnings.push(`dubbo refs failed for ${key}`);
      log.warn(`dubbo refs failed for ${key}:`, e);
    }
  }

  const dependencies = Array.from(depMap.entries()).map(([k, count]) => {
    const [from, to] = k.split('->');
    return { from, to, interfaceCount: count };
  }).sort((a, b) => b.interfaceCount - a.interfaceCount);

  const tableOps = new Map<string, number>();
  try {
    const rows = sdb.prepare(`
      SELECT table_name, COUNT(DISTINCT mapper_class || '#' || method_name) as op_count
      FROM mybatis_table_map
      GROUP BY table_name
      ORDER BY op_count DESC
      LIMIT 10
    `).all() as TableOpsRow[];

    for (const row of rows) {
      tableOps.set(row.table_name, row.op_count);
    }
  } catch (e) {
    warnings.push('table ops query failed');
    log.warn('table ops query failed:', e);
  }

  const tableHotspots: { tableName: string; operationCount: number; projects: string[] }[] = [];
  for (const [tableName, opCount] of tableOps) {
    let projects: string[] = [];
    try {
      const rows = sdb.prepare('SELECT DISTINCT project FROM table_info WHERE table_name = ?').all(tableName) as TableProjectRow[];
      projects = [...new Set(rows.map(r => normalizeProjectKey(r.project)))];
    } catch (e) {
      warnings.push('table project query failed');
      log.warn('table project query failed:', e);
    }
    tableHotspots.push({ tableName, operationCount: opCount, projects });
  }

  const chainDepths: { uri: string; project: string; methodHash: string; depth: number }[] = [];
  for (const key of getProjectKeys()) {
    try {
      const graph = loadCallGraph(key);
      const controllers = getAllControllers(key);
      const sampled = controllers.slice(0, CONFIG.dashboard.samplePerProject);
      for (const ctrl of sampled) {
        const depth = measureDepthInMemory(ctrl.methodHash, graph, CONFIG.dashboard.maxChainDepth);
        chainDepths.push({
          uri: ctrl.showUri,
          project: key,
          methodHash: ctrl.methodHash,
          depth,
        });
      }
    } catch (e) {
      warnings.push(`chain depth failed for ${key}`);
      log.warn(`chain depth failed for ${key}:`, e);
    }
  }

  const deepestChains = chainDepths
    .sort((a, b) => b.depth - a.depth)
    .slice(0, 10);

  const result: Record<string, unknown> = {
    success: true,
    projects: projectStats,
    totals,
    dependencies,
    tableHotspots,
    deepestChains,
    ...(warnings.length > 0 && { warnings }),
  };

  dashboardCache.set(DASHBOARD_CACHE_KEY, result);
  return result;
}
