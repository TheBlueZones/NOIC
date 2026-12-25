// 反向查询算法 - 查找所有调用指定方法的入口
// 基于 java-all-call-graph 多项目数据 + semantics.db api_info 表

import {
  getProjectDb,
  getProjectSourceDbs,
  getSemanticsDb,
  t,
  parseMethodName,
  getProjectKeys,
  getDubboInterfaceSimpleNames,
  getScheduledTaskEntryTypes,
  normalizeEntryType,
  type EntryType,
  type ProjectSource,
} from './jacg-db';

/** method_info 部分字段查询结果 */
interface MethodInfoPartial {
  method_hash: string;
  simple_class_name: string;
  method_name: string;
  full_method: string;
}

interface ProjectSourceContext {
  db: ReturnType<typeof getProjectDb>;
  source: ProjectSource;
}

/** stmtMethodInfo 查询结果（仅 simple_class_name + method_name） */
interface MethodNameRow {
  simple_class_name: string;
  method_name: string;
}

/** findDirectCallers JOIN 查询结果 */
interface DirectCallerRow {
  caller_method_hash: string;
  caller_simple_class_name: string;
  method_name: string | null;
  caller_full_method: string;
  caller_line_number: number;
}

interface CallerInfo {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  lineNumber: number;
}

/** api_info 行 */
interface ApiInfoRow {
  method_hash: string;
  entry_type: string;
  path: string;
}

/** 统一的入口信息（从 api_info 构建） */
interface EntryPoint {
  methodHash: string;
  entryType: EntryType;
  /** HTTP: show_uri, job: job name, Dubbo: interface simple name */
  showUri: string;
  simpleClassName: string;
  fullMethod: string;
}

interface ReverseEntry {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  showUri: string;
  path: string[];
  /** 入口类型 */
  entryType: EntryType;
  /** 定时任务名（仅 job 类型） */
  jobName?: string;
}

interface PotentialRoot {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  path: string[];
}

interface ReverseResult {
  targetMethod: {
    methodHash: string;
    simpleClassName: string;
    methodName: string;
    fullMethod: string;
  };
  entries: ReverseEntry[];
  potentialRoots: PotentialRoot[];
}

/** Dubbo 实现类方法查询结果 */
interface DubboImplMethodRow {
  method_hash: string;
  simple_class_name: string;
  full_method: string;
  interface_simple_name: string;
}

function findMethodSource(
  project: string,
  methodHash: string,
): (ProjectSourceContext & { targetMethod: MethodInfoPartial }) | null {
  for (const { db, source } of getProjectSourceDbs(project)) {
    const targetMethod = db.prepare(`
      SELECT method_hash, simple_class_name, method_name, full_method
      FROM ${t('jacg_method_info', project, source)}
      WHERE method_hash = ?
    `).get(methodHash) as MethodInfoPartial | undefined;
    if (targetMethod) return { db, source, targetMethod };
  }
  return null;
}

/**
 * 从 api_info 表获取当前项目的所有入口点
 *
 * HTTP / job: method_hash 是真实的 jacg method_hash，直接和项目 method_info 交集过滤
 * Dubbo: method_hash 是 "dubbo:接口全名"，需要提取接口简名，再去 extends_impl 找实现类方法
 */
function getEntryPointsFromApiInfo(
  projectDb: ReturnType<typeof getProjectDb>,
  project: string,
  source: ProjectSource,
): Map<string, EntryPoint> {
  const semanticsDb = getSemanticsDb();
  const entryMap = new Map<string, EntryPoint>();

  // 1. HTTP + job: method_hash 是真实 hash，和当前项目的 method_info 做交集
  const directEntryTypes = ['http', ...getScheduledTaskEntryTypes()];
  const directPlaceholders = directEntryTypes.map(() => '?').join(',');
  const directRows = semanticsDb.prepare(`
    SELECT method_hash, entry_type, path FROM api_info
    WHERE entry_type IN (${directPlaceholders})
  `).all(...directEntryTypes) as ApiInfoRow[];

  // 批量收集 hash，一次查项目库确认归属
  const candidateHashes = directRows.map(r => r.method_hash);
  const projectMethodSet = new Set<string>();

  if (candidateHashes.length > 0) {
    // 分批查询（SQLite 变量上限 999）
    const BATCH = 500;
    for (let i = 0; i < candidateHashes.length; i += BATCH) {
      const batch = candidateHashes.slice(i, i + BATCH);
      const placeholders = batch.map(() => '?').join(',');
      const rows = projectDb.prepare(`
        SELECT method_hash FROM ${t('jacg_method_info', project, source)}
        WHERE method_hash IN (${placeholders})
      `).all(...batch) as { method_hash: string }[];
      for (const row of rows) {
        projectMethodSet.add(row.method_hash);
      }
    }
  }

  // 只保留属于当前项目的 HTTP/job 入口
  for (const row of directRows) {
    if (!projectMethodSet.has(row.method_hash)) continue;
    const entryType = normalizeEntryType(row.entry_type);
    if (!entryType || entryType === 'dubbo') continue;

    // 需要从项目库获取 simpleClassName / fullMethod
    const methodInfo = projectDb.prepare(`
      SELECT simple_class_name, full_method FROM ${t('jacg_method_info', project, source)}
      WHERE method_hash = ?
    `).get(row.method_hash) as { simple_class_name: string; full_method: string } | undefined;

    if (!methodInfo) continue;

    entryMap.set(row.method_hash, {
      methodHash: row.method_hash,
      entryType,
      showUri: row.path || '',
      simpleClassName: methodInfo.simple_class_name,
      fullMethod: methodInfo.full_method,
    });
  }

  // 2. Dubbo: 从 api_info 提取接口简名，用精确匹配找实现类方法
  const dubboRows = semanticsDb.prepare(`
    SELECT method_hash, path FROM api_info WHERE entry_type = 'dubbo'
  `).all() as ApiInfoRow[];

  // 收集所有 Dubbo 接口简名
  const dubboSimpleNames = new Set<string>();
  for (const row of dubboRows) {
    // method_hash 格式: "dubbo:com.xxx.SomeService"，path 是简名 "SomeService"
    dubboSimpleNames.add(row.path);
  }

  const dynamicDubboSimpleNames = getDubboInterfaceSimpleNames();
  for (const name of dynamicDubboSimpleNames) {
    dubboSimpleNames.add(name);
  }

  if (dubboSimpleNames.size > 0) {
    // 用接口简名精确匹配 extends_impl，找到实现类，再关联 method_info 获取 public 方法
    const nameList = Array.from(dubboSimpleNames);
    const BATCH = 500;
    for (let i = 0; i < nameList.length; i += BATCH) {
      const batch = nameList.slice(i, i + BATCH);
      const placeholders = batch.map(() => '?').join(',');
      const rows = projectDb.prepare(`
        SELECT mi.method_hash, mi.simple_class_name, mi.full_method,
               ei.upward_simple_class_name AS interface_simple_name
        FROM ${t('jacg_extends_impl', project, source)} ei
        JOIN ${t('jacg_method_info', project, source)} mi
          ON mi.simple_class_name = ei.simple_class_name
        WHERE ei.type = 'i'
          AND ei.upward_simple_class_name IN (${placeholders})
          AND (mi.access_flags & 1) != 0
      `).all(...batch) as DubboImplMethodRow[];

      for (const row of rows) {
        entryMap.set(row.method_hash, {
          methodHash: row.method_hash,
          entryType: 'dubbo',
          showUri: row.interface_simple_name,
          simpleClassName: row.simple_class_name,
          fullMethod: row.full_method,
        });
      }
    }
  }

  return entryMap;
}

/**
 * 反向查询：找到所有调用指定方法的入口（HTTP / Dubbo / job）
 */
export function findCallersToEntries(
  methodHash: string,
  project: string,
  options: { maxDepth?: number } = {}
): ReverseResult {
  const { maxDepth = 15 } = options;
  const methodSource = findMethodSource(project, methodHash);

  if (!methodSource) {
    return {
      targetMethod: {
        methodHash,
        simpleClassName: 'Unknown',
        methodName: 'Unknown',
        fullMethod: methodHash,
      },
      entries: [],
      potentialRoots: [],
    };
  }
  const { db, source, targetMethod } = methodSource;

  // 从 api_info 统一获取所有入口点
  const entryPointMap = getEntryPointsFromApiInfo(db, project, source);

  // BFS 反向查找（index-based 队列 + parent-index 路径重建）
  interface QueueItem {
    hash: string;
    parentIndex: number; // -1 for root
    desc: string;
  }

  const visited = new Set<string>();
  const queue: QueueItem[] = [{ hash: methodHash, parentIndex: -1, desc: '' }];
  const entries: ReverseResult['entries'] = [];
  const potentialRoots: PotentialRoot[] = [];

  // 提前 prepare，避免循环内重复解析
  const stmtMethodInfo = db.prepare(`
    SELECT simple_class_name, method_name
    FROM ${t('jacg_method_info', project, source)}
    WHERE method_hash = ?
  `);
  const stmtCallers = db.prepare(`
    SELECT DISTINCT caller_method_hash
    FROM ${t('jacg_method_call', project, source)}
    WHERE callee_method_hash = ?
  `);
  const stmtCallerCount = db.prepare(`
    SELECT COUNT(*) as count
    FROM ${t('jacg_method_call', project, source)}
    WHERE callee_method_hash = ?
  `);

  /** 从 parent-index 链重建完整路径 */
  function rebuildPath(index: number): string[] {
    const parts: string[] = [];
    let cur = index;
    while (cur >= 0) {
      if (queue[cur].desc) parts.push(queue[cur].desc);
      cur = queue[cur].parentIndex;
    }
    parts.reverse();
    return parts;
  }

  /** 获取当前节点的深度 */
  function getDepth(index: number): number {
    let depth = 0;
    let cur = queue[index].parentIndex;
    while (cur >= 0) {
      depth++;
      cur = queue[cur].parentIndex;
    }
    return depth;
  }

  let head = 0;
  while (head < queue.length) {
    const currentIndex = head;
    const item = queue[head++];
    const { hash } = item;

    if (visited.has(hash)) continue;

    const depth = getDepth(currentIndex);
    if (depth > maxDepth) continue;

    visited.add(hash);

    // 获取当前方法信息
    const methodInfo = stmtMethodInfo.get(hash) as MethodNameRow | undefined;
    const methodDesc = methodInfo
      ? `${methodInfo.simple_class_name}#${methodInfo.method_name}`
      : hash;

    // 填充当前节点的 desc
    item.desc = methodDesc;

    // 检查是否命中 api_info 中的入口
    const entryPoint = entryPointMap.get(hash);
    if (entryPoint) {
      if (entryPoint.entryType === 'dubbo') {
        // Dubbo 入口：没有项目内调用者 或 已经在链路中间时视为入口
        const callerCount = stmtCallerCount.get(hash) as { count: number };
        if (callerCount.count === 0 || depth > 0) {
          entries.push({
            methodHash: hash,
            simpleClassName: entryPoint.simpleClassName,
            methodName: parseMethodName(entryPoint.fullMethod),
            fullMethod: entryPoint.fullMethod,
            showUri: entryPoint.showUri,
            path: rebuildPath(currentIndex),
            entryType: 'dubbo',
          });
          continue;
        }
        // Dubbo 方法有项目内调用者且在起点，继续向上追溯
      } else {
        // HTTP / job 直接记录为入口
        entries.push({
          methodHash: hash,
          simpleClassName: entryPoint.simpleClassName,
          methodName: parseMethodName(entryPoint.fullMethod),
          fullMethod: entryPoint.fullMethod,
          showUri: entryPoint.showUri,
          path: rebuildPath(currentIndex),
          entryType: entryPoint.entryType,
          ...(entryPoint.entryType === 'job' ? { jobName: entryPoint.showUri } : {}),
        });
        continue; // 找到入口，不再向上
      }
    }

    // 查找所有调用当前方法的方法
    const callers = stmtCallers.all(hash) as { caller_method_hash: string }[];

    if (callers.length === 0) {
      potentialRoots.push({
        methodHash: hash,
        simpleClassName: methodInfo?.simple_class_name || 'Unknown',
        methodName: methodInfo?.method_name || 'Unknown',
        fullMethod: methodInfo ? `${methodInfo.simple_class_name}:${methodInfo.method_name}` : hash,
        path: rebuildPath(currentIndex),
      });
    }

    for (const caller of callers) {
      if (!visited.has(caller.caller_method_hash)) {
        queue.push({
          hash: caller.caller_method_hash,
          parentIndex: currentIndex,
          desc: '', // 进入循环时填充
        });
      }
    }
  }

  return {
    targetMethod: {
      methodHash: targetMethod.method_hash,
      simpleClassName: targetMethod.simple_class_name,
      methodName: targetMethod.method_name,
      fullMethod: targetMethod.full_method,
    },
    entries,
    potentialRoots,
  };
}

/**
 * 获取直接调用指定方法的方法列表
 */
export function findDirectCallers(methodHash: string, project: string): CallerInfo[] {
  const results: CallerInfo[] = [];
  for (const { db, source } of getProjectSourceDbs(project)) {
    const callers = db.prepare(`
      SELECT
        mc.caller_method_hash,
        mc.caller_simple_class_name,
        mi.method_name,
        mc.caller_full_method,
        mc.caller_line_number
      FROM ${t('jacg_method_call', project, source)} mc
      LEFT JOIN ${t('jacg_method_info', project, source)} mi ON mc.caller_method_hash = mi.method_hash
      WHERE mc.callee_method_hash = ?
      ORDER BY mc.caller_simple_class_name, mc.caller_line_number
    `).all(methodHash) as DirectCallerRow[];

    results.push(...callers.map(c => ({
      methodHash: c.caller_method_hash,
      simpleClassName: c.caller_simple_class_name,
      methodName: c.method_name || 'unknown',
      fullMethod: c.caller_full_method,
      lineNumber: c.caller_line_number,
    })));
  }
  return results.sort((a, b) => a.simpleClassName.localeCompare(b.simpleClassName) || a.lineNumber - b.lineNumber);
}

// ============ 跨项目 Dubbo 反向追溯 ============

/** Dubbo 接口检测结果 */
interface DubboInterfaceInfo {
  interfaceFullName: string;
  interfaceSimpleName: string;
  methodName: string;
}

/**
 * 检查目标方法是否属于 Dubbo 接口
 *
 * 策略：
 * 1. 查目标方法的 simple_class_name
 * 2. 检查 simple_class_name 是否在 api_info Dubbo 接口简名集合中
 * 3. 若直接匹配失败，通过 extends_impl 向上查接口再匹配
 */
export function checkDubboInterface(
  methodHash: string,
  project: string,
): DubboInterfaceInfo | null {
  const dubboSimpleNames = getDubboInterfaceSimpleNames();

  for (const { db, source } of getProjectSourceDbs(project)) {
    // 获取目标方法信息
    const methodRow = db.prepare(`
      SELECT simple_class_name, method_name, class_name
      FROM ${t('jacg_method_info', project, source)}
      WHERE method_hash = ?
    `).get(methodHash) as { simple_class_name: string; method_name: string; class_name: string } | undefined;

    if (!methodRow) continue;

    // 1. 直接匹配：simpleClassName 就是 Dubbo 接口
    if (dubboSimpleNames.has(methodRow.simple_class_name)) {
      return {
        interfaceFullName: methodRow.class_name,
        interfaceSimpleName: methodRow.simple_class_name,
        methodName: methodRow.method_name,
      };
    }

    // 2. 通过 extends_impl 向上查接口
    const implRows = db.prepare(`
      SELECT upward_simple_class_name, upward_class_name
      FROM ${t('jacg_extends_impl', project, source)}
      WHERE simple_class_name = ? AND type = 'i'
    `).all(methodRow.simple_class_name) as { upward_simple_class_name: string; upward_class_name: string }[];

    for (const row of implRows) {
      if (dubboSimpleNames.has(row.upward_simple_class_name)) {
        return {
          interfaceFullName: row.upward_class_name,
          interfaceSimpleName: row.upward_simple_class_name,
          methodName: methodRow.method_name,
        };
      }
    }
  }

  return null;
}

/** 消费方方法信息 */
interface DubboConsumerMethod {
  project: string;
  methodHash: string;
  proxyClassName: string;
}

/**
 * 在其他项目中查找 Dubbo 接口的消费方方法
 *
 * 策略：
 * 1. 遍历排除项目之外的所有项目
 * 2. 每个项目查 extends_impl WHERE upward_simple_class_name = interfaceSimpleName AND type='i'
 * 3. 找到代理类后，在 method_info 中查同名方法
 */
export function findDubboConsumerMethods(
  interfaceSimpleName: string,
  _interfaceFullName: string,
  methodName: string,
  excludeProject: string,
): DubboConsumerMethod[] {
  const results: DubboConsumerMethod[] = [];

  for (const key of getProjectKeys()) {
    if (key === excludeProject) continue;

    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        // 查找实现了该接口的类（消费方的 Dubbo 代理类）
        const implRows = db.prepare(`
          SELECT simple_class_name
          FROM ${t('jacg_extends_impl', key, source)}
          WHERE upward_simple_class_name = ? AND type = 'i'
        `).all(interfaceSimpleName) as { simple_class_name: string }[];

        for (const implRow of implRows) {
          // 在 method_info 中查找代理类的同名方法
          const methodRow = db.prepare(`
            SELECT method_hash
            FROM ${t('jacg_method_info', key, source)}
            WHERE simple_class_name = ? AND method_name = ?
            LIMIT 1
          `).get(implRow.simple_class_name, methodName) as { method_hash: string } | undefined;

          if (methodRow) {
            results.push({
              project: key,
              methodHash: methodRow.method_hash,
              proxyClassName: implRow.simple_class_name,
            });
          }
        }
      }
    } catch { /* skip project */ }
  }

  return results;
}

/** 跨项目入口 */
interface CrossProjectEntry extends ReverseEntry {
  /** 消费方所在项目 */
  project: string;
  /** 跨项目跳转信息（如 "via Dubbo: TaskService#deleteTask"） */
  crossProjectHop: string;
}

/** 跨项目反向查询结果 */
interface CrossProjectReverseResult {
  targetMethod: {
    methodHash: string;
    simpleClassName: string;
    methodName: string;
    fullMethod: string;
  };
  /** 本项目入口 */
  entries: ReverseEntry[];
  potentialRoots: PotentialRoot[];
  /** 跨项目 Dubbo 入口 */
  crossProjectEntries: CrossProjectEntry[];
  /** Dubbo 接口信息（若目标方法是 Dubbo 接口） */
  dubboInterface?: DubboInterfaceInfo;
}

/**
 * 跨项目反向查询：先查本项目入口，再检测 Dubbo 跨项目追溯
 */
export function findCallersToEntriesCrossProject(
  methodHash: string,
  project: string,
  options: { maxDepth?: number } = {},
): CrossProjectReverseResult {
  // 1. 查本项目入口
  const localResult = findCallersToEntries(methodHash, project, options);

  // 2. 检测是否 Dubbo 接口
  const dubboInfo = checkDubboInterface(methodHash, project);

  if (!dubboInfo) {
    return {
      targetMethod: localResult.targetMethod,
      entries: localResult.entries,
      potentialRoots: localResult.potentialRoots,
      crossProjectEntries: [],
    };
  }

  // 3. 查找消费方
  const consumers = findDubboConsumerMethods(
    dubboInfo.interfaceSimpleName,
    dubboInfo.interfaceFullName,
    dubboInfo.methodName,
    project,
  );

  // 4. 对每个消费方做本项目反向追溯
  const crossProjectEntries: CrossProjectEntry[] = [];
  const hopDesc = `via Dubbo: ${dubboInfo.interfaceSimpleName}#${dubboInfo.methodName}`;

  for (const consumer of consumers) {
    try {
      const consumerResult = findCallersToEntries(consumer.methodHash, consumer.project, options);
      for (const entry of consumerResult.entries) {
        crossProjectEntries.push({
          ...entry,
          project: consumer.project,
          crossProjectHop: hopDesc,
        });
      }
    } catch { /* skip failed consumer project */ }
  }

  return {
    targetMethod: localResult.targetMethod,
    entries: localResult.entries,
    potentialRoots: localResult.potentialRoots,
    crossProjectEntries,
    dubboInterface: dubboInfo,
  };
}
