// java-all-call-graph 多项目数据库查询封装

import Database from 'better-sqlite3';
import fs from 'fs';
import path from 'path';
import { CONFIG } from './config';
import { createLogger } from './logger';
import type {
  ControllerRow, MethodInfoRow, MethodCallRow, MethodLineNumberRow,
  ExtendsImplRow, MethodAnnotationRow, MybatisMsTableRow,
  SemanticsMethodInfoRow, SemanticsApiInfoRow, MybatisTableMapRow,
  CountRow,
} from '@/types/db-rows';

const log = createLogger('jacg-db');

// ============ 工具函数 ============

/** 转义 LIKE 查询中的特殊字符 % 和 _ */
export function escapeLike(str: string): string {
  return str.replace(/[%_\\]/g, '\\$&');
}

/** 限制数值在指定范围内 */
export function clampInt(value: string | null, defaultVal: number, min: number, max: number): number {
  const parsed = parseInt(value || String(defaultVal), 10);
  if (isNaN(parsed)) return defaultVal;
  return Math.min(Math.max(parsed, min), max);
}

// ============ 项目配置 ============

interface ProjectConfig {
  label: string;
  enabled?: boolean;
  sortOrder?: number;
  sources: ProjectSource[];
}

export interface ProjectSource {
  sourceKey: string;
  dbFile: string;
  suffix: string;
  sortOrder: number;
}

interface ProjectRow {
  name: string;
  display_name: string | null;
  enabled: number | null;
  sort_order: number | null;
  source_key: string;
  jacg_db_file: string;
  jacg_table_suffix: string;
  source_sort_order: number | null;
}

interface ProjectAliasRow {
  alias: string;
  project_name: string;
}

function getProjectAliasMap(): Map<string, string> {
  const aliases = new Map<string, string>();
  const db = getSemanticsDb();

  const addAlias = (alias: string | null | undefined, projectName: string | null | undefined) => {
    const rawAlias = alias?.trim();
    const rawProjectName = projectName?.trim();
    if (rawAlias && rawProjectName) {
      aliases.set(rawAlias, rawProjectName);
    }
  };

  try {
    const rows = db.prepare(`
      SELECT name, display_name
      FROM project
      WHERE enabled != 0
    `).all() as Array<{ name: string; display_name: string | null }>;
    for (const row of rows) {
      addAlias(row.name, row.name);
      addAlias(row.display_name, row.name);
    }
  } catch {
    // no-op: callers will fall back to the original key
  }

  try {
    const rows = db.prepare(`
      SELECT s.source_key AS alias, s.project_name
      FROM project_source s
      INNER JOIN project p ON p.name = s.project_name
      WHERE p.enabled != 0 AND s.enabled != 0
      UNION
      SELECT s.jacg_table_suffix AS alias, s.project_name
      FROM project_source s
      INNER JOIN project p ON p.name = s.project_name
      WHERE p.enabled != 0 AND s.enabled != 0
      UNION
      SELECT replace(s.jacg_db_file, '.db', '') AS alias, s.project_name
      FROM project_source s
      INNER JOIN project p ON p.name = s.project_name
      WHERE p.enabled != 0 AND s.enabled != 0
    `).all() as ProjectAliasRow[];
    for (const row of rows) {
      addAlias(row.alias, row.project_name);
    }
  } catch {
    // project_source is optional for older DB contracts
  }

  try {
    const rows = db.prepare(`
      SELECT a.alias, a.project_name
      FROM project_alias a
      INNER JOIN project p ON p.name = a.project_name
      WHERE p.enabled != 0
    `).all() as ProjectAliasRow[];
    for (const row of rows) {
      addAlias(row.alias, row.project_name);
    }
  } catch {
    // project_alias is optional; DBs without it still work
  }

  return aliases;
}

function getProjectConfigs(): Record<string, ProjectConfig> {
  const configs: Record<string, ProjectConfig> = {};

  try {
    const rows = getSemanticsDb().prepare(`
      SELECT
        p.name,
        p.display_name,
        p.enabled,
        p.sort_order,
        s.source_key,
        s.jacg_db_file,
        s.jacg_table_suffix,
        s.sort_order AS source_sort_order
      FROM project p
      INNER JOIN project_source s ON s.project_name = p.name
      WHERE p.enabled != 0 AND s.enabled != 0
      ORDER BY p.sort_order, p.name, s.sort_order, s.source_key
    `).all() as ProjectRow[];

    for (const row of rows) {
      const name = row.name?.trim();
      if (!name || !row.jacg_db_file || !row.jacg_table_suffix) continue;
      if (!configs[name]) {
        configs[name] = {
          label: row.display_name || name,
          enabled: row.enabled !== 0,
          sortOrder: row.sort_order ?? 0,
          sources: [],
        };
      }
      configs[name].sources.push({
        sourceKey: row.source_key,
        dbFile: row.jacg_db_file,
        suffix: row.jacg_table_suffix,
        sortOrder: row.source_sort_order ?? 0,
      });
    }
    return configs;
  } catch (e) {
    log.warn('project_source table is not configured; falling back to project table columns', e);
  }

  try {
    const rows = getSemanticsDb().prepare(`
      SELECT name, display_name, enabled, sort_order, name AS source_key, jacg_db_file, jacg_table_suffix, sort_order AS source_sort_order
      FROM project
      WHERE enabled != 0
      ORDER BY sort_order, name
    `).all() as ProjectRow[];

    for (const row of rows) {
      const name = row.name?.trim();
      if (!name || !row.jacg_db_file || !row.jacg_table_suffix) continue;
      configs[name] = {
        label: row.display_name || name,
        enabled: row.enabled !== 0,
        sortOrder: row.sort_order ?? 0,
        sources: [{
          sourceKey: row.source_key,
          dbFile: row.jacg_db_file,
          suffix: row.jacg_table_suffix,
          sortOrder: row.source_sort_order ?? 0,
        }],
      };
    }
  } catch (e) {
    log.warn('project table is not configured; no projects will be exposed', e);
  }

  return configs;
}

export function getProjectKeys(): string[] {
  return Object.keys(getProjectConfigs());
}

export function normalizeProjectKey(projectKey: string): string {
  const key = projectKey.trim();
  return getProjectAliasMap().get(key) || key;
}

export function isKnownProjectKey(projectKey: string | null | undefined): projectKey is string {
  if (!projectKey) return false;
  return Boolean(getProjectConfigs()[normalizeProjectKey(projectKey)]);
}

export function normalizeProjectKeys(projectKeys?: string[]): string[] | undefined {
  if (!projectKeys) return undefined;
  return [...new Set(projectKeys.map(normalizeProjectKey).filter(key => getProjectConfigs()[key]))];
}

export function parseProjectKeysParam(projectParam: string | null): { projects?: string[]; invalid: string[] } {
  if (!projectParam) return { invalid: [] };
  const rawKeys = projectParam.split(',').map(k => k.trim()).filter(Boolean);
  if (rawKeys.length === 0) return { invalid: [] };
  const invalid = rawKeys.filter(key => !isKnownProjectKey(key));
  if (invalid.length > 0) return { invalid };
  return { projects: normalizeProjectKeys(rawKeys), invalid: [] };
}

export type EntryType = 'http' | 'dubbo' | 'job';

function readStringListPreference(key: string, fallback: string[]): string[] {
  const raw = getPreference(key);
  if (!raw) return fallback;
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (Array.isArray(parsed)) {
      const values = parsed.map(String).map(v => v.trim()).filter(Boolean);
      return values.length > 0 ? values : fallback;
    }
    if (typeof parsed === 'string') {
      const values = parsed.split(',').map(v => v.trim()).filter(Boolean);
      return values.length > 0 ? values : fallback;
    }
  } catch {
    const values = raw.split(',').map(v => v.trim()).filter(Boolean);
    return values.length > 0 ? values : fallback;
  }
  return fallback;
}

export function getScheduledTaskEntryTypes(): string[] {
  return readStringListPreference('app.scheduledTaskEntryTypes', ['job', 'scheduled']);
}

export function getScheduledTaskAnnotationNamePattern(): string | null {
  const raw = getPreference('app.scheduledTaskAnnotationNamePattern');
  if (!raw) return '%Gavin%';
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (typeof parsed === 'string') return parsed.trim() || null;
  } catch {
    return raw.trim() || null;
  }
  return null;
}

export function normalizeEntryType(entryType: string | null | undefined): EntryType | null {
  if (entryType === 'http' || entryType === 'dubbo') return entryType;
  if (entryType && getScheduledTaskEntryTypes().includes(entryType)) return 'job';
  return null;
}

function getProjectConfig(projectKey: string): { key: string; config: ProjectConfig } {
  const normalized = normalizeProjectKey(projectKey);
  const config = getProjectConfigs()[normalized];
  if (!config) throw new Error(`Unknown project: ${projectKey}`);
  if (config.sources.length === 0) throw new Error(`Project has no source: ${projectKey}`);
  return { key: normalized, config };
}

export function getProjectSources(projectKey: string): ProjectSource[] {
  return getProjectConfig(projectKey).config.sources;
}

function expandProjectKeys(projectKeys?: string | string[]): string[] | undefined {
  if (!projectKeys) return undefined;
  return normalizeProjectKeys(Array.isArray(projectKeys) ? projectKeys : [projectKeys]) || [];
}

/** 获取所有项目列表 */
export function getAllProjects(): { key: string; label: string }[] {
  return Object.entries(getProjectConfigs()).map(([key, cfg]) => ({ key, label: cfg.label }));
}

// ============ 数据库连接池（带空闲超时） ============

interface PoolEntry {
  db: Database.Database;
  lastAccess: number;
}

const dbPool = new Map<string, PoolEntry>();

function pathExists(filePath: string): boolean {
  try {
    return fs.existsSync(filePath);
  } catch {
    return false;
  }
}

function resolveDbBasePath(envKeys: string[], requiredRelativePath: string): string {
  const candidates = [
    ...envKeys.map(key => process.env[key]).filter((value): value is string => Boolean(value)),
    process.env.DB_BASE_PATH,
    process.cwd(),
  ].filter((value): value is string => Boolean(value));

  for (const basePath of candidates) {
    if (pathExists(path.join(basePath, requiredRelativePath))) {
      return basePath;
    }
  }

  const envHint = [...envKeys, 'DB_BASE_PATH'].join(' or ');
  throw new Error(`Database path not found: ${requiredRelativePath}. Set ${envHint} to a directory containing db/.`);
}

/** 获取调用链数据库根目录 */
function getJacgDbBasePath(): string {
  return resolveDbBasePath(['JACG_DB_BASE_PATH'], path.join('db', 'jacg'));
}

/** 获取语义数据库根目录 */
function getSemanticsDbBasePath(): string {
  return resolveDbBasePath(['SEMANTICS_DB_BASE_PATH'], path.join('db', 'semantics.db'));
}

/** 获取 semantics.db 文件路径（供 CacheManager 使用） */
export function getSemanticsDbPath(): string {
  return path.join(getSemanticsDbBasePath(), 'db', 'semantics.db');
}

/** 获取指定项目的数据库实例 */
export function getProjectDb(projectKey: string): Database.Database {
  const { key, config } = getProjectConfig(projectKey);
  return getProjectSourceDb(key, config.sources[0]);
}

function getProjectSourceDb(projectKey: string, source: ProjectSource): Database.Database {
  const poolKey = `${projectKey}:${source.sourceKey}`;
  const existing = dbPool.get(poolKey);
  if (existing) {
    existing.lastAccess = Date.now();
    return existing.db;
  }

  const dbPath = path.join(getJacgDbBasePath(), 'db', 'jacg', source.dbFile);
  const db = new Database(dbPath, { readonly: true });
  db.pragma(`cache_size = ${CONFIG.db.cacheSize}`);
  dbPool.set(poolKey, { db, lastAccess: Date.now() });
  return db;
}

export interface ProjectSourceDb {
  projectKey: string;
  source: ProjectSource;
  db: Database.Database;
}

export function getProjectSourceDbs(projectKey: string): ProjectSourceDb[] {
  const { key, config } = getProjectConfig(projectKey);
  return config.sources.map(source => ({
    projectKey: key,
    source,
    db: getProjectSourceDb(key, source),
  }));
}

/** 定时清理空闲连接 */
let _cleanupTimer: ReturnType<typeof setInterval> | null = null;

function ensureCleanupTimer(): void {
  if (_cleanupTimer) return;
  _cleanupTimer = setInterval(() => {
    const now = Date.now();
    for (const [key, entry] of dbPool) {
      if (now - entry.lastAccess > CONFIG.db.idleTimeoutMs) {
        try { entry.db.close(); } catch (e) { log.warn('close idle db failed:', key, e); }
        dbPool.delete(key);
        log.info('closed idle db:', key);
      }
    }
    // 所有连接都关闭后停止定时器
    if (dbPool.size === 0 && _cleanupTimer) {
      clearInterval(_cleanupTimer);
      _cleanupTimer = null;
    }
  }, CONFIG.db.cleanupIntervalMs);
  // 不阻止进程退出
  if (_cleanupTimer && typeof _cleanupTimer === 'object' && 'unref' in _cleanupTimer) {
    _cleanupTimer.unref();
  }
}

// 首次加载时启动清理定时器
ensureCleanupTimer();

// ============ semantics.db 连接 ============

let _semanticsDbReadonly: Database.Database | null = null;
let _semanticsDbWritable: Database.Database | null = null;

/** 获取 semantics.db 只读实例（单例） */
export function getSemanticsDb(): Database.Database {
  if (_semanticsDbReadonly) return _semanticsDbReadonly;
  const dbPath = getSemanticsDbPath();
  _semanticsDbReadonly = new Database(dbPath, { readonly: true });
  return _semanticsDbReadonly;
}

/** 获取 semantics.db 可写实例（单例，WAL 模式） */
function getSemanticsDbWritable(): Database.Database {
  if (_semanticsDbWritable) return _semanticsDbWritable;
  const dbPath = getSemanticsDbPath();
  _semanticsDbWritable = new Database(dbPath);
  _semanticsDbWritable.pragma('journal_mode = WAL');
  return _semanticsDbWritable;
}

/** 安全管理 semantics.db 可写操作（使用单例连接） */
export function withSemanticsDb<T>(fn: (db: Database.Database) => T): T {
  const db = getSemanticsDbWritable();
  return fn(db);
}

/** 获取项目的表名 */
export function t(tableName: string, projectKey: string, source?: ProjectSource): string {
  const suffix = source?.suffix || getProjectConfig(projectKey).config.sources[0].suffix;
  return `${tableName}_${suffix}`;
}

export function upsertMethodInfo(methodHash: string, tag: string, description: string, funcDesc?: string): void {
  withSemanticsDb(db => {
    db.prepare(`
      INSERT INTO method_info (method_hash, tag, description, func_desc, source, generated_at, manual)
      VALUES (?, ?, ?, ?, 'manual', datetime('now'), 1)
      ON CONFLICT(method_hash) DO UPDATE SET
        tag = excluded.tag,
        description = excluded.description,
        func_desc = excluded.func_desc,
        source = 'manual',
        generated_at = excluded.generated_at,
        manual = 1
    `).run(methodHash, tag, description, funcDesc || null);
  });
}

/** 获取 method_info（语义信息） */
export function getMethodSemantics(methodHash: string): { tag: string; description: string; funcDesc: string | null } | null {
  const db = getSemanticsDb();
  const row = db.prepare(`
    SELECT tag, description, func_desc FROM method_info WHERE method_hash = ?
  `).get(methodHash) as SemanticsMethodInfoRow | undefined;
  if (!row) return null;
  return { tag: row.tag, description: row.description, funcDesc: row.func_desc || null };
}

/** 获取 api_info 的接口描述和功能名称 */
export function getApiInfo(methodHash: string): { action: string | null; description: string | null } | null {
  const db = getSemanticsDb();
  const row = db.prepare(`
    SELECT action, description FROM api_info WHERE method_hash = ?
  `).get(methodHash) as SemanticsApiInfoRow | undefined;
  if (!row) return null;
  return { action: row.action || null, description: row.description || null };
}

/** 更新 api_info 的功能名称和描述（手动修改） */
export function upsertApiInfo(methodHash: string, action: string, description: string): void {
  withSemanticsDb(db => {
    db.prepare(`
      UPDATE api_info SET
        action = ?,
        description = ?,
        source = 'manual',
        generated_at = datetime('now'),
        manual = 1
      WHERE method_hash = ?
    `).run(action, description, methodHash);
  });
}

// ============ 通用跨项目查询 ============

/** 跨项目查询通用函数 — 遍历项目列表执行查询，收集结果 */
export function crossProjectQuery<T>(
  queryFn: (projectKey: string) => T[],
  options?: { projectKey?: string; limit?: number }
): T[] {
  const keys = normalizeProjectKeys(options?.projectKey ? [options.projectKey] : undefined) || getProjectKeys();
  const limit = options?.limit ?? Infinity;
  const results: T[] = [];

  for (const key of keys) {
    if (results.length >= limit) break;
    try {
      const items = queryFn(key);
      for (const item of items) {
        if (results.length >= limit) break;
        results.push(item);
      }
    } catch (e) { log.warn(`crossProjectQuery skip project ${key}:`, e); }
  }

  return results;
}

/** 统一的方法目标解析 — 从 methodHash+project / query / uri 解析出目标方法 */
export interface ResolvedTarget {
  methodHash: string;
  project: string;
}

export type ResolveResult =
  | { type: 'resolved'; target: ResolvedTarget }
  | { type: 'not_found'; message: string }
  | { type: 'multiple'; candidates: MethodInfo[] }
  | { type: 'bad_request'; message: string };

export function resolveMethodTarget(params: { methodHash?: string | null; project?: string | null; query?: string | null }): ResolveResult {
  const { methodHash, project, query } = params;

  if (methodHash && project) {
    if (!isKnownProjectKey(project)) {
      return { type: 'bad_request', message: `Invalid project: ${project}` };
    }
    return { type: 'resolved', target: { methodHash, project: normalizeProjectKey(project) } };
  }

  if (query) {
    const methods = searchMethods(query, 10);
    if (methods.length === 0) {
      return { type: 'not_found', message: `No method found for: ${query}` };
    }
    if (methods.length > 1) {
      return { type: 'multiple', candidates: methods };
    }
    return { type: 'resolved', target: { methodHash: methods[0].methodHash, project: methods[0].project } };
  }

  return { type: 'bad_request', message: 'Either methodHash+project or query is required' };
}
// ============ 语义搜索 ============

/** 语义搜索结果（带语义字段的 Controller） */
export interface SemanticControllerResult extends SpringController {
  action: string | null;
  description: string | null;
}

/** 语义搜索结果（带语义字段的方法） */
export interface SemanticMethodResult extends MethodInfo {
  action: string | null;
  description: string | null;
}

/**
 * 通用语义关联查询 — 从 semantics.db 查出 method_hash 集合，
 * 再遍历项目库 IN 查询关联，收集结果。
 * 消除 searchApiBySemantics / searchMethodBySemantics / searchMethodsByTags 的重复模式。
 */
function joinSemanticsWithProjects<TSemRow extends { method_hash: string }, TResult>(
  semanticRows: TSemRow[],
  limit: number,
  projectKeys: string[] | undefined,
  queryProject: (projectDb: Database.Database, key: string, source: ProjectSource, hashes: string[], hashMap: Map<string, TSemRow>) => TResult[],
  callerName: string
): TResult[] {
  if (semanticRows.length === 0) return [];

  const results: TResult[] = [];
  const keys = normalizeProjectKeys(projectKeys) || getProjectKeys();
  const hashToSemantic = new Map(semanticRows.map(r => [r.method_hash, r]));

  for (const key of keys) {
    if (results.length >= limit) break;
    if (hashToSemantic.size === 0) break;
    try {
      for (const { db: projectDb, source } of getProjectSourceDbs(key)) {
        if (results.length >= limit) break;
        if (hashToSemantic.size === 0) break;
        const hashes = [...hashToSemantic.keys()];
        const items = queryProject(projectDb, key, source, hashes, hashToSemantic);
        for (const item of items) {
          if (results.length >= limit) break;
          results.push(item);
        }
      }
    } catch (e) { log.warn(`${callerName} skip project ${key}:`, e); }
  }

  return results.slice(0, limit);
}

/** 从 api_info 搜索 action/description，关联 jacg 项目库返回完整 controller 信息 */
export function searchApiBySemantics(query: string, limit = 50, projectKeys?: string[]): SemanticControllerResult[] {
  const db = getSemanticsDb();
  const escaped = escapeLike(query);
  const pattern = `%${escaped}%`;

  const rows = db.prepare(`
    SELECT method_hash, action, description FROM api_info
    WHERE (action LIKE ? ESCAPE '\\' OR description LIKE ? ESCAPE '\\')
      AND (action IS NOT NULL OR (description IS NOT NULL AND description <> ''))
    LIMIT ?
  `).all(pattern, pattern, limit * 2) as SemanticsApiInfoRow[];

  return joinSemanticsWithProjects(rows, limit, projectKeys, (projectDb, key, source, hashes, hashMap) => {
    const placeholders = hashes.map(() => '?').join(',');
    const ctrls = projectDb.prepare(`
      SELECT record_id, method_hash, seq, show_uri, class_path, method_path,
             annotation_name, simple_class_name, full_method, return_type
      FROM ${t('jacg_spring_controller', key, source)}
      WHERE method_hash IN (${placeholders})
    `).all(...hashes) as ControllerRow[];

    const results: SemanticControllerResult[] = [];
    for (const ctrl of ctrls) {
      const row = hashMap.get(ctrl.method_hash);
      if (!row) continue;
      results.push({
        project: normalizeProjectKey(key),
        recordId: ctrl.record_id,
        methodHash: ctrl.method_hash,
        seq: ctrl.seq,
        showUri: ctrl.show_uri,
        classPath: ctrl.class_path,
        methodPath: ctrl.method_path,
        annotationName: ctrl.annotation_name,
        simpleClassName: ctrl.simple_class_name,
        fullMethod: ctrl.full_method,
        returnType: ctrl.return_type,
        action: row.action,
        description: row.description,
      });
      hashMap.delete(ctrl.method_hash);
    }
    return results;
  }, 'searchApiBySemantics');
}

/** 将 jacg method_info 行 + 语义行合并为 SemanticMethodResult */
function mergeMethodWithSemantics(
  key: string,
  m: MethodInfoRow,
  semRow: { func_desc?: string | null; description?: string | null },
  hashMap: Map<string, unknown>
): SemanticMethodResult {
  hashMap.delete(m.method_hash);
  return {
    project: normalizeProjectKey(key),
    recordId: m.record_id,
    methodHash: m.method_hash,
    simpleClassName: m.simple_class_name,
    methodName: m.method_name,
    className: m.class_name,
    fullMethod: m.full_method,
    returnType: m.return_type,
    action: semRow.func_desc ?? null,
    description: semRow.description ?? null,
  };
}

/** 从 method_info 搜索 func_desc/description，关联 jacg 项目库返回完整方法信息 */
export function searchMethodBySemantics(query: string, limit = 50, projectKeys?: string[]): SemanticMethodResult[] {
  const db = getSemanticsDb();
  const escaped = escapeLike(query);
  const pattern = `%${escaped}%`;

  const rows = db.prepare(`
    SELECT method_hash, func_desc, description FROM method_info
    WHERE (func_desc LIKE ? ESCAPE '\\' OR description LIKE ? ESCAPE '\\')
      AND (func_desc IS NOT NULL OR (description IS NOT NULL AND description <> ''))
    LIMIT ?
  `).all(pattern, pattern, limit * 2) as SemanticsMethodInfoRow[];

  return joinSemanticsWithProjects(rows, limit, projectKeys, (projectDb, key, source, hashes, hashMap) => {
    const placeholders = hashes.map(() => '?').join(',');
    const methods = projectDb.prepare(`
      SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
      FROM ${t('jacg_method_info', key, source)}
      WHERE method_hash IN (${placeholders})
    `).all(...hashes) as MethodInfoRow[];

    const results: SemanticMethodResult[] = [];
    for (const m of methods) {
      const row = hashMap.get(m.method_hash);
      if (!row) continue;
      results.push(mergeMethodWithSemantics(key, m, row, hashMap));
    }
    return results;
  }, 'searchMethodBySemantics');
}

/** 按 tag 筛选方法（从 method_info 中查 tag 匹配的 method_hash，再关联 jacg 方法信息） */
export function searchMethodsByTags(tags: string[], query: string, limit = 50, projectKeys?: string[]): SemanticMethodResult[] {
  if (tags.length === 0) return [];
  const db = getSemanticsDb();
  // 构建 tag 的 LIKE 条件：tag LIKE 'db:select%' OR tag LIKE 'rpc:dubbo%' ...
  const tagConditions = tags.map(() => "tag LIKE ? ESCAPE '\\'").join(' OR ');
  const tagParams = tags.map(tag => `${escapeLike(tag)}%`);

  let sql = `SELECT method_hash, tag, func_desc, description FROM method_info WHERE (${tagConditions})`;
  const params: (string | number)[] = [...tagParams];

  // 如果有搜索关键词，额外过滤
  if (query.trim()) {
    const escaped = escapeLike(query);
    const pattern = `%${escaped}%`;
    sql += ` AND (func_desc LIKE ? ESCAPE '\\' OR description LIKE ? ESCAPE '\\')`;
    params.push(pattern, pattern);
  }

  sql += ` LIMIT ?`;
  params.push(limit * 3);

  const rows = db.prepare(sql).all(...params) as SemanticsMethodInfoRow[];

  // 如果有搜索关键词，需要在内存中额外过滤类名/方法名
  const queryTrimmed = query.trim();
  const queryLower = queryTrimmed.toLowerCase();

  return joinSemanticsWithProjects(rows, limit, projectKeys, (projectDb, key, source, hashes, hashMap) => {
    const placeholders = hashes.map(() => '?').join(',');
    const methods = projectDb.prepare(`
      SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
      FROM ${t('jacg_method_info', key, source)}
      WHERE method_hash IN (${placeholders})
    `).all(...hashes) as MethodInfoRow[];

    const results: SemanticMethodResult[] = [];
    for (const m of methods) {
      const row = hashMap.get(m.method_hash);
      if (!row) continue;

      if (queryTrimmed) {
        const matchesClassName = m.simple_class_name?.toLowerCase().includes(queryLower);
        const matchesMethodName = m.method_name?.toLowerCase().includes(queryLower);
        const matchesFullMethod = m.full_method?.toLowerCase().includes(queryLower);
        if (!matchesClassName && !matchesMethodName && !matchesFullMethod) continue;
      }

      results.push(mergeMethodWithSemantics(key, m, row, hashMap));
    }
    return results;
  }, 'searchMethodsByTags');
}

// ============ 类型定义 ============

/** Spring Controller 信息 */
export interface SpringController {
  project: string;
  recordId: number;
  methodHash: string;
  seq: number;
  showUri: string;
  classPath: string | null;
  methodPath: string | null;
  annotationName: string;
  simpleClassName: string;
  fullMethod: string;
  returnType: string | null;
}

/** 方法调用关系 */
export interface MethodCall {
  project: string;
  callId: number;
  callType: string;
  callerMethodHash: string;
  callerSimpleClassName: string;
  callerMethodName: string;
  callerFullMethod: string;
  callerLineNumber: number;
  calleeMethodHash: string;
  calleeSimpleClassName: string;
  calleeMethodName: string;
  calleeFullMethod: string;
  calleeObjType: string | null;
}

/** 方法信息 */
export interface MethodInfo {
  project: string;
  recordId: number;
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  className: string;
  fullMethod: string;
  returnType: string | null;
}

/** 方法行号信息 */
export interface MethodLineNumber {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  minLineNumber: number;
  maxLineNumber: number;
  fullMethod: string;
}

// ============ 用户偏好 ============

function ensurePreferencesTable(): void {
  withSemanticsDb(db => {
    db.prepare(`
      CREATE TABLE IF NOT EXISTS user_preferences (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
      )
    `).run();
  });
}

let _prefTableReady = false;

export function getPreference(key: string): string | null {
  if (!_prefTableReady) { ensurePreferencesTable(); _prefTableReady = true; }
  const row = getSemanticsDb().prepare('SELECT value FROM user_preferences WHERE key = ?').get(key) as { value: string } | undefined;
  return row?.value ?? null;
}

export function setPreference(key: string, value: string): void {
  if (!_prefTableReady) { ensurePreferencesTable(); _prefTableReady = true; }
  withSemanticsDb(db => {
    db.prepare('INSERT INTO user_preferences (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = ?').run(key, value, value);
  });
}

// ============ 多项目查询函数 ============

/** 获取所有项目的 HTTP 入口 */
export function getAllControllers(projectKey?: string): SpringController[] {
  const keys = normalizeProjectKeys(projectKey ? [projectKey] : undefined) || getProjectKeys();
  const results: SpringController[] = [];

  for (const key of keys) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        const rows = db.prepare(`
          SELECT record_id, method_hash, seq, show_uri, class_path, method_path,
                 annotation_name, simple_class_name, full_method, return_type
          FROM ${t('jacg_spring_controller', key, source)}
          ORDER BY show_uri
        `).all() as ControllerRow[];

        for (const row of rows) {
          results.push({
            project: normalizeProjectKey(key),
            recordId: row.record_id,
            methodHash: row.method_hash,
            seq: row.seq,
            showUri: row.show_uri,
            classPath: row.class_path,
            methodPath: row.method_path,
            annotationName: row.annotation_name,
            simpleClassName: row.simple_class_name,
            fullMethod: row.full_method,
            returnType: row.return_type,
          });
        }
      }
    } catch (e) { log.warn(`getAllControllers skip project ${key}:`, e); }
  }

  return results;
}

/** 根据 URI 搜索 Controller（跨项目） */
export function searchControllersByUri(query: string, limit = 50, projectKeys?: string[]): SpringController[] {
  const escaped = escapeLike(query);
  const pattern = `%${escaped}%`;
  const results: SpringController[] = [];
  const keys = normalizeProjectKeys(projectKeys) || getProjectKeys();

  for (const key of keys) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        const rows = db.prepare(`
          SELECT record_id, method_hash, seq, show_uri, class_path, method_path,
                 annotation_name, simple_class_name, full_method, return_type
          FROM ${t('jacg_spring_controller', key, source)}
          WHERE show_uri LIKE ? ESCAPE '\\'
          ORDER BY
            CASE WHEN show_uri LIKE ? ESCAPE '\\' THEN 0 ELSE 1 END,
            LENGTH(show_uri)
          LIMIT ?
        `).all(pattern, `${escaped}%`, limit) as ControllerRow[];

        for (const row of rows) {
          results.push({
            project: normalizeProjectKey(key),
            recordId: row.record_id,
            methodHash: row.method_hash,
            seq: row.seq,
            showUri: row.show_uri,
            classPath: row.class_path,
            methodPath: row.method_path,
            annotationName: row.annotation_name,
            simpleClassName: row.simple_class_name,
            fullMethod: row.full_method,
            returnType: row.return_type,
          });
        }
      }
    } catch (e) { log.warn(`searchControllersByUri skip project ${key}:`, e); }
  }

  return results.sort((a, b) => a.showUri.localeCompare(b.showUri)).slice(0, limit);
}

/** 根据类名或方法名搜索方法（跨项目） */
export function searchMethods(query: string, limit = 50, projectKeys?: string[]): MethodInfo[] {
  const results: MethodInfo[] = [];
  const keys = normalizeProjectKeys(projectKeys) || getProjectKeys();

  // 支持 ClassName#methodName 格式：拆分后分别匹配
  const hasHash = query.includes('#');
  const parts = hasHash ? query.split('#') : [query];
  const classPart = parts[0];
  const methodPart = parts.length > 1 ? parts[1] : null;

  for (const key of keys) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        let rows: MethodInfoRow[];

        if (hasHash && classPart && methodPart) {
          // ClassName#methodName → AND 匹配两个字段
          const classPattern = `%${escapeLike(classPart)}%`;
          const methodPattern = `%${escapeLike(methodPart)}%`;
          rows = db.prepare(`
            SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
            FROM ${t('jacg_method_info', key, source)}
            WHERE simple_class_name LIKE ? ESCAPE '\\' AND method_name LIKE ? ESCAPE '\\'
            LIMIT ?
          `).all(classPattern, methodPattern, limit * 2) as MethodInfoRow[];
        } else {
          const escaped = escapeLike(query);
          const pattern = `%${escaped}%`;
          rows = db.prepare(`
            SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
            FROM ${t('jacg_method_info', key, source)}
            WHERE simple_class_name LIKE ? ESCAPE '\\' OR method_name LIKE ? ESCAPE '\\' OR full_method LIKE ? ESCAPE '\\'
            LIMIT ?
          `).all(pattern, pattern, pattern, limit * 2) as MethodInfoRow[];
        }

        for (const row of rows) {
          results.push({
            project: normalizeProjectKey(key),
            recordId: row.record_id,
            methodHash: row.method_hash,
            simpleClassName: row.simple_class_name,
            methodName: row.method_name,
            className: row.class_name,
            fullMethod: row.full_method,
            returnType: row.return_type,
          });
        }
      }
    } catch (e) { log.warn(`searchMethods skip project ${key}:`, e); }
  }

  // 按相关度排序：精确匹配 > 前缀匹配 > 包含匹配；类名优先于方法名
  const queryLower = query.toLowerCase();
  const classQuery = (classPart || query).toLowerCase();
  const methodQuery = methodPart ? methodPart.toLowerCase() : null;

  results.sort((a, b) => {
    return relevanceScore(a, classQuery, methodQuery, queryLower)
      - relevanceScore(b, classQuery, methodQuery, queryLower);
  });

  return results.slice(0, limit);
}

/** 统计指定项目的方法数（支持 Dashboard 下钻搜索） */
export function countProjectMethods(projectKey: string, query = ''): number {
  const key = normalizeProjectKey(projectKey);
  const trimmedQuery = query.trim();
  const pattern = `%${escapeLike(trimmedQuery)}%`;
  let total = 0;

  for (const { db, source } of getProjectSourceDbs(key)) {
    if (trimmedQuery) {
      total += (db.prepare(`
        SELECT COUNT(*) as count
        FROM ${t('jacg_method_info', key, source)}
        WHERE simple_class_name LIKE ? ESCAPE '\\'
          OR method_name LIKE ? ESCAPE '\\'
          OR full_method LIKE ? ESCAPE '\\'
      `).get(pattern, pattern, pattern) as CountRow).count;
    } else {
      total += (db.prepare(`
        SELECT COUNT(*) as count
        FROM ${t('jacg_method_info', key, source)}
      `).get() as CountRow).count;
    }
  }

  return total;
}

/** 列出指定项目的方法（用于 Dashboard 下钻列表） */
export function listProjectMethods(projectKey: string, limit = 100, offset = 0, query = ''): MethodInfo[] {
  const key = normalizeProjectKey(projectKey);
  const results: MethodInfo[] = [];
  const fetchSize = limit + offset;
  const trimmedQuery = query.trim();
  const pattern = `%${escapeLike(trimmedQuery)}%`;

  for (const { db, source } of getProjectSourceDbs(key)) {
    const rows = trimmedQuery
      ? db.prepare(`
          SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
          FROM ${t('jacg_method_info', key, source)}
          WHERE simple_class_name LIKE ? ESCAPE '\\'
            OR method_name LIKE ? ESCAPE '\\'
            OR full_method LIKE ? ESCAPE '\\'
          ORDER BY simple_class_name, method_name, record_id
          LIMIT ?
        `).all(pattern, pattern, pattern, fetchSize) as MethodInfoRow[]
      : db.prepare(`
          SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
          FROM ${t('jacg_method_info', key, source)}
          ORDER BY simple_class_name, method_name, record_id
          LIMIT ?
        `).all(fetchSize) as MethodInfoRow[];

    for (const row of rows) {
      results.push({
        project: key,
        recordId: row.record_id,
        methodHash: row.method_hash,
        simpleClassName: row.simple_class_name,
        methodName: row.method_name,
        className: row.class_name,
        fullMethod: row.full_method,
        returnType: row.return_type,
      });
    }
  }

  return results
    .sort((a, b) => `${a.simpleClassName}#${a.methodName}`.localeCompare(`${b.simpleClassName}#${b.methodName}`))
    .slice(offset, offset + limit);
}

/** 计算搜索相关度分数（越小越靠前） */
function relevanceScore(
  m: MethodInfo,
  classQuery: string,
  methodQuery: string | null,
  queryLower: string
): number {
  const cls = m.simpleClassName.toLowerCase();
  const method = m.methodName.toLowerCase();
  let score = 100;

  // 类名#方法名 同时匹配（最高优先级）
  if (methodQuery) {
    if (cls === classQuery && method === methodQuery) return 0;
    if (cls === classQuery && method.startsWith(methodQuery)) return 5;
    if (cls.startsWith(classQuery) && method.startsWith(methodQuery)) return 10;
  }

  // 类名精确匹配
  if (cls === queryLower) score = Math.min(score, 15);
  else if (cls.startsWith(queryLower)) score = Math.min(score, 25);
  // 方法名精确匹配
  if (method === queryLower) score = Math.min(score, 20);
  else if (method.startsWith(queryLower)) score = Math.min(score, 30);
  // 包含匹配
  if (cls.includes(queryLower)) score = Math.min(score, 50);
  if (method.includes(queryLower)) score = Math.min(score, 60);

  return score;
}

/** 根据 method_hash 获取方法信息（指定项目） */
export function getMethodByHash(methodHash: string, projectKey: string): MethodInfo | null {
  const key = normalizeProjectKey(projectKey);
  for (const { db, source } of getProjectSourceDbs(key)) {
    const row = db.prepare(`
      SELECT record_id, method_hash, simple_class_name, method_name, class_name, full_method, return_type
      FROM ${t('jacg_method_info', key, source)}
      WHERE method_hash = ?
    `).get(methodHash) as MethodInfoRow | undefined;

    if (row) {
      return {
        project: key,
        recordId: row.record_id,
        methodHash: row.method_hash,
        simpleClassName: row.simple_class_name,
        methodName: row.method_name,
        className: row.class_name,
        fullMethod: row.full_method,
        returnType: row.return_type,
      };
    }
  }
  return null;
}

/** 获取方法行号信息 */
export function getMethodLineNumber(methodHash: string, projectKey: string): MethodLineNumber | null {
  const key = normalizeProjectKey(projectKey);
  for (const { db, source } of getProjectSourceDbs(key)) {
    const row = db.prepare(`
      SELECT method_hash, simple_class_name, method_name, min_line_number, max_line_number, full_method
      FROM ${t('jacg_method_line_number', key, source)}
      WHERE method_hash = ?
    `).get(methodHash) as MethodLineNumberRow | undefined;

    if (row) {
      return {
        methodHash: row.method_hash,
        simpleClassName: row.simple_class_name,
        methodName: row.method_name,
        minLineNumber: row.min_line_number,
        maxLineNumber: row.max_line_number,
        fullMethod: row.full_method,
      };
    }
  }
  return null;
}

/** 获取方法的所有直接调用（正向查询） */
export function getCallees(callerMethodHash: string, projectKey: string): MethodCall[] {
  const key = normalizeProjectKey(projectKey);
  const results: MethodCall[] = [];
  for (const { db, source } of getProjectSourceDbs(key)) {
    const rows = db.prepare(`
      SELECT call_id, call_type, caller_method_hash, caller_simple_class_name, caller_method_name,
             caller_full_method, caller_line_number, callee_method_hash, callee_simple_class_name,
             callee_method_name, callee_full_method, callee_obj_type
      FROM ${t('jacg_method_call', key, source)}
      WHERE caller_method_hash = ? AND enabled = 1
      ORDER BY caller_line_number
    `).all(callerMethodHash) as MethodCallRow[];

    results.push(...rows.map(row => ({
      project: key,
      callId: row.call_id,
      callType: row.call_type,
      callerMethodHash: row.caller_method_hash,
      callerSimpleClassName: row.caller_simple_class_name,
      callerMethodName: row.caller_method_name,
      callerFullMethod: row.caller_full_method,
      callerLineNumber: row.caller_line_number,
      calleeMethodHash: row.callee_method_hash,
      calleeSimpleClassName: row.callee_simple_class_name,
      calleeMethodName: row.callee_method_name,
      calleeFullMethod: row.callee_full_method,
      calleeObjType: row.callee_obj_type,
    })));
  }

  return results.sort((a, b) => a.callerLineNumber - b.callerLineNumber);
}

/** 统计指定项目的调用关系数（支持 Dashboard 下钻搜索） */
export function countProjectCalls(projectKey: string, query = ''): number {
  const key = normalizeProjectKey(projectKey);
  const trimmedQuery = query.trim();
  const pattern = `%${escapeLike(trimmedQuery)}%`;
  let total = 0;

  for (const { db, source } of getProjectSourceDbs(key)) {
    if (trimmedQuery) {
      total += (db.prepare(`
        SELECT COUNT(*) as count
        FROM ${t('jacg_method_call', key, source)}
        WHERE enabled = 1
          AND (
            caller_simple_class_name LIKE ? ESCAPE '\\'
            OR caller_method_name LIKE ? ESCAPE '\\'
            OR caller_full_method LIKE ? ESCAPE '\\'
            OR callee_simple_class_name LIKE ? ESCAPE '\\'
            OR callee_method_name LIKE ? ESCAPE '\\'
            OR callee_full_method LIKE ? ESCAPE '\\'
            OR call_type LIKE ? ESCAPE '\\'
            OR callee_obj_type LIKE ? ESCAPE '\\'
          )
      `).get(pattern, pattern, pattern, pattern, pattern, pattern, pattern, pattern) as CountRow).count;
    } else {
      total += (db.prepare(`
        SELECT COUNT(*) as count
        FROM ${t('jacg_method_call', key, source)}
        WHERE enabled = 1
      `).get() as CountRow).count;
    }
  }

  return total;
}

/** 列出指定项目的调用关系（用于 Dashboard 下钻列表） */
export function listProjectCalls(projectKey: string, limit = 100, offset = 0, query = ''): MethodCall[] {
  const key = normalizeProjectKey(projectKey);
  const results: MethodCall[] = [];
  const fetchSize = limit + offset;
  const trimmedQuery = query.trim();
  const pattern = `%${escapeLike(trimmedQuery)}%`;

  for (const { db, source } of getProjectSourceDbs(key)) {
    const rows = trimmedQuery
      ? db.prepare(`
          SELECT call_id, call_type, caller_method_hash, caller_simple_class_name, caller_method_name,
                 caller_full_method, caller_line_number, callee_method_hash, callee_simple_class_name,
                 callee_method_name, callee_full_method, callee_obj_type
          FROM ${t('jacg_method_call', key, source)}
          WHERE enabled = 1
            AND (
              caller_simple_class_name LIKE ? ESCAPE '\\'
              OR caller_method_name LIKE ? ESCAPE '\\'
              OR caller_full_method LIKE ? ESCAPE '\\'
              OR callee_simple_class_name LIKE ? ESCAPE '\\'
              OR callee_method_name LIKE ? ESCAPE '\\'
              OR callee_full_method LIKE ? ESCAPE '\\'
              OR call_type LIKE ? ESCAPE '\\'
              OR callee_obj_type LIKE ? ESCAPE '\\'
            )
          ORDER BY call_id
          LIMIT ?
        `).all(pattern, pattern, pattern, pattern, pattern, pattern, pattern, pattern, fetchSize) as MethodCallRow[]
      : db.prepare(`
          SELECT call_id, call_type, caller_method_hash, caller_simple_class_name, caller_method_name,
                 caller_full_method, caller_line_number, callee_method_hash, callee_simple_class_name,
                 callee_method_name, callee_full_method, callee_obj_type
          FROM ${t('jacg_method_call', key, source)}
          WHERE enabled = 1
          ORDER BY call_id
          LIMIT ?
        `).all(fetchSize) as MethodCallRow[];

    results.push(...rows.map(row => ({
      project: key,
      callId: row.call_id,
      callType: row.call_type,
      callerMethodHash: row.caller_method_hash,
      callerSimpleClassName: row.caller_simple_class_name,
      callerMethodName: row.caller_method_name,
      callerFullMethod: row.caller_full_method,
      callerLineNumber: row.caller_line_number,
      calleeMethodHash: row.callee_method_hash,
      calleeSimpleClassName: row.callee_simple_class_name,
      calleeMethodName: row.callee_method_name,
      calleeFullMethod: row.callee_full_method,
      calleeObjType: row.callee_obj_type,
    })));
  }

  return results.sort((a, b) => a.callId - b.callId).slice(offset, offset + limit);
}

/** 统计信息（跨项目） */
export function getStats(): { project: string; controllers: number; methods: number; calls: number }[] {
  const results: { project: string; controllers: number; methods: number; calls: number }[] = [];

  for (const key of getProjectKeys()) {
    try {
      let controllers = 0;
      let methods = 0;
      let calls = 0;
      for (const { db, source } of getProjectSourceDbs(key)) {
        controllers += (db.prepare(`SELECT COUNT(*) as count FROM ${t('jacg_spring_controller', key, source)}`).get() as CountRow).count;
        methods += (db.prepare(`SELECT COUNT(*) as count FROM ${t('jacg_method_info', key, source)}`).get() as CountRow).count;
        calls += (db.prepare(`SELECT COUNT(*) as count FROM ${t('jacg_method_call', key, source)}`).get() as CountRow).count;
      }
      results.push({ project: key, controllers, methods, calls });
    } catch (e) { log.warn(`getStats skip project ${key}:`, e); }
  }
  return results;
}

/** MyBatis 表操作信息 */
export interface MybatisTable {
  mapperSimpleClassName: string;
  mapperMethodName: string;
  sqlStatement: string;
  tableName: string;
}

/** 根据简单类名获取 MyBatis 表操作 */
export function getMybatisTableBySimpleClass(simpleClassName: string, methodName: string, projectKey: string): MybatisTable | null {
  // 1. 先查 jacg 数据库
  try {
    for (const { db, source } of getProjectSourceDbs(projectKey)) {
      const row = db.prepare(`
        SELECT mapper_simple_class_name, mapper_method_name, sql_statement, table_name
        FROM ${t('jacg_mybatis_ms_table', projectKey, source)}
        WHERE mapper_simple_class_name = ? AND mapper_method_name = ?
        LIMIT 1
      `).get(simpleClassName, methodName) as MybatisMsTableRow | undefined;

      if (row) {
        return {
          mapperSimpleClassName: row.mapper_simple_class_name,
          mapperMethodName: row.mapper_method_name,
          sqlStatement: row.sql_statement,
          tableName: row.table_name,
        };
      }
    }
  } catch (e) { log.warn(`getMybatisTableBySimpleClass skip project ${projectKey}:`, e); }

  // 2. 查 semantics.db 的 mybatis_table_map 表
  const sdb = getSemanticsDb();
  const row2 = sdb.prepare(`
    SELECT mapper_class, method_name, sql_type, table_name
    FROM mybatis_table_map
    WHERE mapper_class = ? AND method_name = ?
    LIMIT 1
  `).get(simpleClassName, methodName) as MybatisTableMapRow | undefined;

  if (row2) {
    return {
      mapperSimpleClassName: row2.mapper_class,
      mapperMethodName: row2.method_name,
      sqlStatement: row2.sql_type,
      tableName: row2.table_name,
    };
  }

  return null;
}

// ============ 表结构查询 ============

export interface TableSchema {
  cid: number;
  name: string;
  type: string;
  notnull: number;
  dflt_value: string | null;
  pk: number;
}

/** 获取指定项目下的所有表名 */
export function getDbTables(projectKey: string): string[] {
  const names = new Set<string>();
  for (const { db } of getProjectSourceDbs(projectKey)) {
    const rows = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name").all() as { name: string }[];
    for (const row of rows) names.add(row.name);
  }
  return [...names].sort();
}

/** 获取指定表的结构信息 */
export function getTableSchema(projectKey: string, tableName: string): TableSchema[] {
  if (!/^[a-zA-Z0-9_]+$/.test(tableName)) {
    throw new Error(`Invalid table name: ${tableName}`);
  }
  for (const { db } of getProjectSourceDbs(projectKey)) {
    const schema = db.pragma(`table_info(${tableName})`) as TableSchema[];
    if (schema.length > 0) return schema;
  }
  return [];
}

// ============ 业务表信息（from semantics.db table_info） ============

/** 需要过滤的通用字段名（小写匹配） */
const COMMON_FIELDS = new Set([
  'createtime', 'create_time', 'created_at', 'createdat', 'gmt_create', 'addtime', 'add_time',
  'updatetime', 'update_time', 'updated_at', 'updatedat', 'gmt_modified', 'modifytime', 'modify_time',
  'createuser', 'create_user', 'created_by', 'createdby', 'creator', 'adduser', 'add_user',
  'updateuser', 'update_user', 'updated_by', 'updatedby', 'modifier', 'modify_user',
  'isdeleted', 'is_deleted', 'deleted', 'is_delete',
]);

export interface BusinessTable {
  tableName: string;
  project: string;
  description: string | null;
  entityClass: string | null;
  mapperClass: string | null;
}

export interface BusinessColumn {
  name: string;
  comment: string;
}

/** 获取业务表列表（按项目筛选） */
export function getBusinessTables(projectKeys?: string | string[]): BusinessTable[] {
  const db = getSemanticsDb();
  let sql = 'SELECT table_name, project, description, entity_class, mapper_class FROM table_info';
  const params: string[] = [];

  if (projectKeys) {
    const keys = expandProjectKeys(projectKeys) || [];
    if (keys.length === 0) return [];
    const placeholders = keys.map(() => '?').join(',');
    sql += ` WHERE project IN (${placeholders})`;
    params.push(...keys);
  }

  sql += ' ORDER BY project, table_name';
  const rows = db.prepare(sql).all(...params) as {
    table_name: string; project: string; description: string | null;
    entity_class: string | null; mapper_class: string | null;
  }[];
  const seen = new Set<string>();
  const tables: BusinessTable[] = [];
  for (const r of rows) {
    const project = r.project;
    const key = `${project}:${r.table_name}`;
    if (seen.has(key)) continue;
    seen.add(key);
    tables.push({
      tableName: r.table_name,
      project,
      description: r.description,
      entityClass: r.entity_class,
      mapperClass: r.mapper_class,
    });
  }
  return tables;
}

/** 统一搜索：同时搜表名和字段名 */
export function searchTablesAndColumns(
  keyword: string,
  projectKeys?: string | string[],
): { tableMatches: BusinessTable[]; columnMatches: { tableName: string; project: string; description: string | null; columnName: string; columnComment: string }[] } {
  const db = getSemanticsDb();
  const kw = keyword.toLowerCase();
  const escapedKw = `%${escapeLike(kw)}%`;

  const keys = expandProjectKeys(projectKeys);
  if (projectKeys && keys?.length === 0) {
    return { tableMatches: [], columnMatches: [] };
  }

  // 1) 搜表名 + 描述
  let tableSql = `SELECT table_name, project, description, entity_class, mapper_class
    FROM table_info WHERE (LOWER(table_name) LIKE ? ESCAPE '\\' OR LOWER(description) LIKE ? ESCAPE '\\')`;
  const tableParams: string[] = [escapedKw, escapedKw];
  if (keys && keys.length > 0) {
    const placeholders = keys.map(() => '?').join(',');
    tableSql += ` AND project IN (${placeholders})`;
    tableParams.push(...keys);
  }
  tableSql += ' ORDER BY table_name LIMIT 50';
  const tableRows = db.prepare(tableSql).all(...tableParams) as {
    table_name: string; project: string; description: string | null;
    entity_class: string | null; mapper_class: string | null;
  }[];
  const tableSeen = new Set<string>();
  const tableMatches: BusinessTable[] = [];
  for (const r of tableRows) {
    const project = r.project;
    const key = `${project}:${r.table_name}`;
    if (tableSeen.has(key)) continue;
    tableSeen.add(key);
    tableMatches.push({
      tableName: r.table_name,
      project,
      description: r.description,
      entityClass: r.entity_class,
      mapperClass: r.mapper_class,
    });
  }

  // 2) 搜字段名：先用 LIKE 粗筛 columns JSON，再 JS 侧精确匹配
  let colSql = `SELECT table_name, project, description, columns
    FROM table_info WHERE LOWER(columns) LIKE ? ESCAPE '\\'`;
  const colParams: string[] = [escapedKw];
  if (keys && keys.length > 0) {
    const placeholders = keys.map(() => '?').join(',');
    colSql += ` AND project IN (${placeholders})`;
    colParams.push(...keys);
  }
  const colRows = db.prepare(colSql).all(...colParams) as {
    table_name: string; project: string; description: string | null; columns: string;
  }[];
  const columnMatches: { tableName: string; project: string; description: string | null; columnName: string; columnComment: string }[] = [];
  const columnSeen = new Set<string>();
  for (const row of colRows) {
    try {
      const cols = JSON.parse(row.columns) as BusinessColumn[];
      for (const c of cols) {
        if (c.name.toLowerCase().includes(kw)) {
          const project = row.project;
          const key = `${project}:${row.table_name}:${c.name}`;
          if (columnSeen.has(key)) continue;
          columnSeen.add(key);
          columnMatches.push({
            tableName: row.table_name,
            project,
            description: row.description,
            columnName: c.name,
            columnComment: c.comment || '',
          });
        }
      }
    } catch { /* ignore parse errors */ }
  }
  // 限制字段结果数量
  return { tableMatches, columnMatches: columnMatches.slice(0, 100) };
}

export interface MapperMethod {
  mapperClass: string;
  methodName: string;
  sqlTypes: string[];
  tableNames: string[];
  tableCount: number;
}

function mapperMethodSearchSql(query: string): { whereSql: string; params: string[] } {
  const trimmedQuery = query.trim();
  if (!trimmedQuery) return { whereSql: '', params: [] };
  const pattern = `%${escapeLike(trimmedQuery)}%`;
  return {
    whereSql: `
      WHERE mapper_class LIKE ? ESCAPE '\\'
        OR method_name LIKE ? ESCAPE '\\'
        OR sql_type LIKE ? ESCAPE '\\'
        OR table_name LIKE ? ESCAPE '\\'
    `,
    params: [pattern, pattern, pattern, pattern],
  };
}

export function countMapperMethods(query = ''): number {
  const { whereSql, params } = mapperMethodSearchSql(query);
  const row = getSemanticsDb().prepare(`
    SELECT COUNT(*) as count
    FROM (
      SELECT mapper_class, method_name
      FROM mybatis_table_map
      ${whereSql}
      GROUP BY mapper_class, method_name
    )
  `).get(...params) as CountRow;

  return row.count;
}

export function listMapperMethods(limit = 100, offset = 0, query = ''): MapperMethod[] {
  const { whereSql, params } = mapperMethodSearchSql(query);
  const rows = getSemanticsDb().prepare(`
    SELECT
      mapper_class,
      method_name,
      GROUP_CONCAT(DISTINCT sql_type) AS sql_types,
      GROUP_CONCAT(DISTINCT table_name) AS table_names,
      COUNT(DISTINCT table_name) AS table_count
    FROM mybatis_table_map
    ${whereSql}
    GROUP BY mapper_class, method_name
    ORDER BY mapper_class, method_name
    LIMIT ? OFFSET ?
  `).all(...params, limit, offset) as Array<{
    mapper_class: string;
    method_name: string;
    sql_types: string | null;
    table_names: string | null;
    table_count: number;
  }>;

  return rows.map(row => ({
    mapperClass: row.mapper_class,
    methodName: row.method_name,
    sqlTypes: (row.sql_types || '').split(',').filter(Boolean).sort(),
    tableNames: (row.table_names || '').split(',').filter(Boolean).sort(),
    tableCount: row.table_count,
  }));
}

/** 获取业务表字段（过滤通用字段） */
export function getBusinessTableColumns(tableName: string, projectKey: string): BusinessColumn[] {
  const db = getSemanticsDb();
  const keys = expandProjectKeys(projectKey) || [projectKey];
  if (keys.length === 0) return [];
  const placeholders = keys.map(() => '?').join(',');
  const row = db.prepare(
    `SELECT columns FROM table_info WHERE table_name = ? AND project IN (${placeholders}) LIMIT 1`
  ).get(tableName, ...keys) as { columns: string } | undefined;
  if (!row) return [];
  try {
    const cols = JSON.parse(row.columns) as BusinessColumn[];
    return cols.filter(c => !COMMON_FIELDS.has(c.name.toLowerCase()));
  } catch {
    return [];
  }
}

/** 更新表描述 */
export function updateTableDescription(tableName: string, projectKey: string, description: string): void {
  const keys = expandProjectKeys(projectKey) || [projectKey];
  if (keys.length === 0) return;
  const placeholders = keys.map(() => '?').join(',');
  withSemanticsDb(db => {
    db.prepare(
      `UPDATE table_info SET description = ?, manual = 1, updated_at = datetime('now') WHERE table_name = ? AND project IN (${placeholders})`
    ).run(description, tableName, ...keys);
  });
}

/** 更新表字段说明 */
export function updateTableColumnComment(tableName: string, projectKey: string, columnName: string, comment: string): void {
  const keys = expandProjectKeys(projectKey) || [projectKey];
  if (keys.length === 0) return;
  const placeholders = keys.map(() => '?').join(',');
  withSemanticsDb(db => {
    const rows = db.prepare(
      `SELECT project, columns FROM table_info WHERE table_name = ? AND project IN (${placeholders})`
    ).all(tableName, ...keys) as { project: string; columns: string }[];
    for (const row of rows) {
      try {
        const cols = JSON.parse(row.columns) as BusinessColumn[];
        const col = cols.find(c => c.name === columnName);
        if (col) {
          col.comment = comment;
          db.prepare(
            'UPDATE table_info SET columns = ?, manual = 1, updated_at = datetime(\'now\') WHERE table_name = ? AND project = ?'
          ).run(JSON.stringify(cols), tableName, row.project);
        }
      } catch { /* ignore parse error */ }
    }
  });
}

// ============ 表数据流向查询 ============

/** 表操作类型 */
export type SqlOpType = 'select' | 'insert' | 'update' | 'delete';

/** Mapper 方法对表的操作记录 */
export interface MapperTableOp {
  mapperSimpleClassName: string;
  mapperMethodName: string;
  sqlOp: SqlOpType;
  tableName: string;
  /** Mapper 方法对应的 method_hash（可能为 null，如果在 method_info 中找不到） */
  methodHash: string | null;
  /** method_hash 所在的项目（跨项目查找时可能与请求的 project 不同） */
  resolvedProject: string | null;
}

/** 归一化 sql_statement / sql_type 为标准操作类型 */
function normalizeSqlOp(raw: string): SqlOpType | null {
  const lower = raw.toLowerCase().trim();
  if (lower.startsWith('select') || lower === 'query') return 'select';
  if (lower.startsWith('insert') || lower === 'add' || lower === 'create') return 'insert';
  if (lower.startsWith('update') || lower === 'modify') return 'update';
  if (lower.startsWith('delete') || lower === 'remove') return 'delete';
  return null;
}

/** 查询指定表的所有 Mapper 操作（合并 JACG + semantics.db 两个数据源） */
export function getTableMapperOps(tableName: string, projectKey: string): MapperTableOp[] {
  const canonicalProject = normalizeProjectKey(projectKey);
  const dedup = new Map<string, MapperTableOp>(); // key: className#methodName

  // 1. 查 JACG 数据库 jacg_mybatis_ms_table
  try {
    for (const { db, source } of getProjectSourceDbs(canonicalProject)) {
      const rows = db.prepare(`
        SELECT mapper_simple_class_name, mapper_method_name, sql_statement, table_name
        FROM ${t('jacg_mybatis_ms_table', canonicalProject, source)}
        WHERE table_name = ?
      `).all(tableName) as MybatisMsTableRow[];

      for (const row of rows) {
        const op = normalizeSqlOp(row.sql_statement);
        if (!op) continue;
        const key = `${row.mapper_simple_class_name}#${row.mapper_method_name}`;
        dedup.set(key, {
          mapperSimpleClassName: row.mapper_simple_class_name,
          mapperMethodName: row.mapper_method_name,
          sqlOp: op,
          tableName: row.table_name,
          methodHash: null,
          resolvedProject: null,
        });
      }
    }
  } catch (e) { log.warn(`getTableMapperOps jacg skip project ${canonicalProject}:`, e); }

  // 2. 查 semantics.db mybatis_table_map 补充
  try {
    const sdb = getSemanticsDb();
    const rows = sdb.prepare(`
      SELECT mapper_class, method_name, sql_type, table_name
      FROM mybatis_table_map
      WHERE table_name = ?
    `).all(tableName) as MybatisTableMapRow[];

    for (const row of rows) {
      const op = normalizeSqlOp(row.sql_type);
      if (!op) continue;
      const key = `${row.mapper_class}#${row.method_name}`;
      if (!dedup.has(key)) {
        dedup.set(key, {
          mapperSimpleClassName: row.mapper_class,
          mapperMethodName: row.method_name,
          sqlOp: op,
          tableName: row.table_name,
          methodHash: null,
          resolvedProject: null,
        });
      }
    }
  } catch (e) { log.warn(`getTableMapperOps semantics skip:`, e); }

  // 3. 为每个 Mapper 方法跨项目查找 method_hash（优先指定项目，再遍历其他项目）
  const results = [...dedup.values()];
  const searchOrder = [canonicalProject, ...getProjectKeys().filter(k => k !== canonicalProject)];
  for (const item of results) {
    for (const key of searchOrder) {
      try {
        for (const { db, source } of getProjectSourceDbs(key)) {
          const row = db.prepare(`
            SELECT method_hash
            FROM ${t('jacg_method_info', key, source)}
            WHERE simple_class_name = ? AND method_name = ?
            LIMIT 1
          `).get(item.mapperSimpleClassName, item.mapperMethodName) as { method_hash: string } | undefined;
          if (row) {
            item.methodHash = row.method_hash;
            item.resolvedProject = normalizeProjectKey(key);
            break;
          }
        }
      } catch { /* skip project */ }
      if (item.methodHash) break;
    }
  }

  return results;
}

// ============ 表关联关系查询 ============

export type RelationSource = 'sql_join' | 'column_hint';

export interface TableRelation {
  relatedTable: string;
  relationType: RelationSource;
  /** column_hint: 来源字段名; sql_join: JOIN 类型 */
  detail: string;
  /** column_hint: 字段注释; sql_join: mapper_class#method_name */
  extra: string;
  /** 出现次数（sql_join 时有意义） */
  count: number;
}

/**
 * 获取指定表的所有关联表关系
 * 数据源 1: mybatis_table_join（SQL JOIN 解析）
 * 数据源 2: table_info.columns（列名推导）
 */
export function getTableRelations(tableName: string): TableRelation[] {
  const relations: TableRelation[] = [];
  const dedup = new Map<string, TableRelation>(); // key: relatedTable + relationType

  const sdb = getSemanticsDb();

  // ---- 数据源 1: SQL JOIN ----
  try {
    // 当前表作为主表
    const asMain = sdb.prepare(`
      SELECT joined_table, join_type, mapper_class, method_name, COUNT(*) as cnt
      FROM mybatis_table_join
      WHERE LOWER(main_table) = LOWER(?)
      GROUP BY joined_table, join_type
      ORDER BY cnt DESC
    `).all(tableName) as { joined_table: string; join_type: string; mapper_class: string; method_name: string; cnt: number }[];

    for (const row of asMain) {
      const key = `${row.joined_table.toLowerCase()}:sql_join`;
      const existing = dedup.get(key);
      if (existing) {
        existing.count += row.cnt;
      } else {
        dedup.set(key, {
          relatedTable: row.joined_table,
          relationType: 'sql_join',
          detail: row.join_type,
          extra: `${row.mapper_class}#${row.method_name}`,
          count: row.cnt,
        });
      }
    }

    // 当前表作为被 JOIN 的表
    const asJoined = sdb.prepare(`
      SELECT main_table, join_type, mapper_class, method_name, COUNT(*) as cnt
      FROM mybatis_table_join
      WHERE LOWER(joined_table) = LOWER(?)
      GROUP BY main_table, join_type
      ORDER BY cnt DESC
    `).all(tableName) as { main_table: string; join_type: string; mapper_class: string; method_name: string; cnt: number }[];

    for (const row of asJoined) {
      const key = `${row.main_table.toLowerCase()}:sql_join`;
      const existing = dedup.get(key);
      if (existing) {
        existing.count += row.cnt;
      } else {
        dedup.set(key, {
          relatedTable: row.main_table,
          relationType: 'sql_join',
          detail: row.join_type,
          extra: `${row.mapper_class}#${row.method_name}`,
          count: row.cnt,
        });
      }
    }
  } catch (e) { log.warn('getTableRelations sql_join error:', e); }

  // ---- 数据源 2: 列名推导 ----
  try {
    // 获取所有已知表名用于匹配
    const allTableNames = sdb.prepare(
      'SELECT DISTINCT table_name FROM table_info'
    ).all() as { table_name: string }[];
    // 建立表名索引：去掉常见前缀后的简短名 -> 完整表名
    const tableNameIndex = new Map<string, string>();
    for (const r of allTableNames) {
      tableNameIndex.set(r.table_name.toLowerCase(), r.table_name);
      // 去掉业务前缀
      const noPrefix = r.table_name.replace(/^[a-z]+_/, '');
      if (noPrefix.length >= 3) {
        tableNameIndex.set(noPrefix.toLowerCase(), r.table_name);
      }
    }

    // 获取当前表的字段
    const tableInfo = sdb.prepare(
      'SELECT columns FROM table_info WHERE LOWER(table_name) = LOWER(?) LIMIT 1'
    ).get(tableName) as { columns: string } | undefined;

    if (tableInfo) {
      const columns = JSON.parse(tableInfo.columns) as { name: string; comment: string }[];
      for (const col of columns) {
        // 匹配 xxxId / xxx_id 模式
        let refName: string | null = null;

        // camelCase: taskId -> task, alertConfigId -> alertConfig -> alert_config
        const camelMatch = col.name.match(/^(.+?)Id$/);
        if (camelMatch) {
          refName = camelMatch[1];
        }
        // snake_case: task_id -> task
        const snakeMatch = col.name.match(/^(.+?)_id$/i);
        if (!refName && snakeMatch) {
          refName = snakeMatch[1];
        }

        if (!refName) continue;

        // camelCase 转 snake_case: alertConfig -> alert_config
        const snaked = refName.replace(/([A-Z])/g, '_$1').toLowerCase().replace(/^_/, '');

        // 尝试匹配表名
        let matchedTable: string | null = null;

        // 直接匹配
        if (tableNameIndex.has(snaked)) {
          matchedTable = tableNameIndex.get(snaked)!;
        }
        // 使用当前表的命名空间前缀匹配同组关联表
        if (!matchedTable) {
          const prefix = tableName.match(/^([a-z]+_)/)?.[1] || '';
          if (prefix && tableNameIndex.has((prefix + snaked).toLowerCase())) {
            matchedTable = tableNameIndex.get((prefix + snaked).toLowerCase())!;
          }
        }
        // 遍历所有表名做后缀匹配
        if (!matchedTable) {
          for (const [, fullName] of tableNameIndex) {
            if (fullName.toLowerCase().endsWith('_' + snaked) || fullName.toLowerCase() === snaked) {
              matchedTable = fullName;
              break;
            }
          }
        }

        if (matchedTable && matchedTable.toLowerCase() !== tableName.toLowerCase()) {
          const key = `${matchedTable.toLowerCase()}:column_hint`;
          if (!dedup.has(key)) {
            dedup.set(key, {
              relatedTable: matchedTable,
              relationType: 'column_hint',
              detail: col.name,
              extra: col.comment || '',
              count: 1,
            });
          }
        }
      }
    }
  } catch (e) { log.warn('getTableRelations column_hint error:', e); }

  // 合并结果，sql_join 优先排序
  for (const rel of dedup.values()) {
    relations.push(rel);
  }
  relations.sort((a, b) => {
    if (a.relationType !== b.relationType) return a.relationType === 'sql_join' ? -1 : 1;
    return b.count - a.count;
  });

  return relations;
}

// ============ 入口类型批量标注 ============

/** api_info 行（用于批量查询） */
interface ApiInfoEntryRow {
  method_hash: string;
  entry_type: string;
  path: string;
}

/** 批量获取入口类型：从 api_info 匹配入口 method_hash */
export function batchGetEntryTypes(hashes: string[]): Map<string, EntryType> {
  if (hashes.length === 0) return new Map();

  const result = new Map<string, EntryType>();
  const db = getSemanticsDb();
  const BATCH = 500;

  for (let i = 0; i < hashes.length; i += BATCH) {
    const batch = hashes.slice(i, i + BATCH);
    const placeholders = batch.map(() => '?').join(',');
    const rows = db.prepare(`
      SELECT method_hash, entry_type FROM api_info
      WHERE method_hash IN (${placeholders})
    `).all(...batch) as ApiInfoEntryRow[];

    for (const row of rows) {
      const entryType = normalizeEntryType(row.entry_type);
      if (entryType) result.set(row.method_hash, entryType);
    }
  }

  return result;
}

/** 模块级缓存：Dubbo 接口简名集合 */
let _dubboSimpleNamesCache: Set<string> | null = null;

/** 从 api_info 获取所有 Dubbo 接口简名（path 字段） */
export function getDubboInterfaceSimpleNames(): Set<string> {
  if (_dubboSimpleNamesCache) return _dubboSimpleNamesCache;

  const names = new Set<string>();

  const db = getSemanticsDb();
  const rows = db.prepare(`
    SELECT DISTINCT path FROM api_info WHERE entry_type = 'dubbo'
  `).all() as { path: string }[];
  for (const row of rows) {
    const raw = (row.path || '').trim();
    if (!raw) continue;
    names.add(raw);
    if (raw.includes('.')) names.add(raw.split('.').pop() || raw);
  }

  for (const key of getProjectKeys()) {
    try {
      const projectNames = getDubboInterfaces(key);
      for (const name of projectNames) {
        const raw = (name || '').trim();
        if (!raw) continue;
        names.add(raw);
        if (raw.includes('.')) names.add(raw.split('.').pop() || raw);
      }
    } catch {}
  }

  _dubboSimpleNamesCache = names;
  return _dubboSimpleNamesCache;
}

// ============ Dubbo 接口识别 ============

/** Dubbo 接口缓存：project -> Set<简单类名> */
const dubboInterfaceCache = new Map<string, Set<string>>();

/** 获取指定项目的所有 Dubbo 接口简单类名 */
export function getDubboInterfaces(projectKey: string): Set<string> {
  const key = normalizeProjectKey(projectKey);
  const cached = dubboInterfaceCache.get(key);
  if (cached) return cached;

  const interfaces = new Set<string>();
  for (const { db, source } of getProjectSourceDbs(key)) {
    const rows = db.prepare(`
      SELECT DISTINCT fg.simple_generics_type_nad AS dubbo_interface
      FROM ${t('jacg_field_generics_type', key, source)} fg
      INNER JOIN ${t('jacg_field_annotation', key, source)} fa
        ON fg.simple_class_name = fa.simple_class_name
        AND fg.field_name = fa.field_name
      WHERE fa.annotation_name LIKE '%DubboReferenceGroup'
        AND fg.type = 'gt'
    `).all() as { dubbo_interface: string }[];

    for (const row of rows) {
      if (row.dubbo_interface) {
        interfaces.add(row.dubbo_interface);
      }
    }
  }

  dubboInterfaceCache.set(key, interfaces);
  return interfaces;
}

export function getDubboConsumerInterfaces(projectKey: string): Set<string> {
  return getDubboInterfaces(projectKey);
}

/** Dubbo 引用明细（用于 Dashboard 下钻列表） */
export interface DubboInterfaceUsage {
  project: string;
  interfaceName: string;
  fullInterfaceName: string;
  consumerClassName: string;
  fieldName: string;
}

function matchesDubboUsage(row: {
  interface_name: string;
  full_interface_name: string;
  consumer_class_name: string;
  field_name: string;
}, query: string): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return [
    row.interface_name,
    row.full_interface_name,
    row.consumer_class_name,
    row.field_name,
  ].some(value => value?.toLowerCase().includes(q));
}

/** 列出指定项目的 Dubbo 引用接口 */
export function listProjectDubboInterfaces(projectKey: string, limit = 100, offset = 0, query = ''): DubboInterfaceUsage[] {
  const key = normalizeProjectKey(projectKey);
  const results: DubboInterfaceUsage[] = [];
  const seen = new Set<string>();
  const trimmedQuery = query.trim();

  for (const { db, source } of getProjectSourceDbs(key)) {
    const rows = db.prepare(`
      SELECT DISTINCT
        fg.simple_generics_type_nad AS interface_name,
        fg.generics_type_nad AS full_interface_name,
        fa.simple_class_name AS consumer_class_name,
        fa.field_name AS field_name
      FROM ${t('jacg_field_generics_type', key, source)} fg
      INNER JOIN ${t('jacg_field_annotation', key, source)} fa
        ON fg.simple_class_name = fa.simple_class_name
        AND fg.field_name = fa.field_name
      WHERE fa.annotation_name LIKE '%DubboReferenceGroup'
        AND fg.type = 'gt'
      ORDER BY interface_name, consumer_class_name, field_name
    `).all() as {
      interface_name: string;
      full_interface_name: string;
      consumer_class_name: string;
      field_name: string;
    }[];

    for (const row of rows) {
      if (!matchesDubboUsage(row, trimmedQuery)) continue;
      const dedupKey = row.interface_name;
      if (seen.has(dedupKey)) continue;
      seen.add(dedupKey);
      results.push({
        project: key,
        interfaceName: row.interface_name,
        fullInterfaceName: row.full_interface_name,
        consumerClassName: row.consumer_class_name,
        fieldName: row.field_name,
      });
    }
  }

  return results.slice(offset, offset + limit);
}

export function listProjectDubboConsumerInterfaces(projectKey: string, limit = 100, offset = 0, query = ''): DubboInterfaceUsage[] {
  return listProjectDubboInterfaces(projectKey, limit, offset, query);
}

export function countDubboConsumerInterfaces(projectKey: string, query = ''): number {
  return listProjectDubboInterfaces(projectKey, Number.MAX_SAFE_INTEGER, 0, query).length;
}

export interface DubboProviderInterface {
  project: string;
  interfaceName: string;
  fullInterfaceName: string;
  implSimpleClassName: string;
  implClassName: string;
  methodHash: string;
  methodName: string;
  fullMethod: string;
  returnType: string | null;
}

function getDubboApiInterfaceNames(): Map<string, string> {
  const names = new Map<string, string>();
  const rows = getSemanticsDb().prepare(`
    SELECT DISTINCT method_hash, path
    FROM api_info
    WHERE entry_type = 'dubbo'
  `).all() as { method_hash: string; path: string | null }[];

  for (const row of rows) {
    const fullName = (row.method_hash || '').replace(/^dubbo:/, '').trim();
    const rawPath = (row.path || '').trim();
    const simpleName = rawPath.includes('.') ? rawPath.split('.').pop() || rawPath : rawPath;
    const resolvedSimpleName = simpleName || (fullName.includes('.') ? fullName.split('.').pop() || fullName : fullName);
    if (!resolvedSimpleName) continue;
    names.set(resolvedSimpleName, fullName || rawPath || resolvedSimpleName);
  }

  return names;
}

function collectDubboProviderInterfaces(projectKey: string): Map<string, DubboProviderInterface> {
  const key = normalizeProjectKey(projectKey);
  const interfaceNames = getDubboApiInterfaceNames();
  const results = new Map<string, DubboProviderInterface>();
  const simpleNames = [...interfaceNames.keys()];
  const BATCH = 500;

  if (simpleNames.length === 0) return results;

  for (const { db, source } of getProjectSourceDbs(key)) {
    for (let i = 0; i < simpleNames.length; i += BATCH) {
      const batch = simpleNames.slice(i, i + BATCH);
      const placeholders = batch.map(() => '?').join(',');
      const rows = db.prepare(`
        SELECT DISTINCT
          ei.upward_simple_class_name AS interface_name,
          ei.upward_class_name AS full_interface_name,
          mi.simple_class_name AS impl_simple_class_name,
          mi.class_name AS impl_class_name,
          mi.method_hash,
          mi.method_name,
          mi.full_method,
          mi.return_type
        FROM ${t('jacg_extends_impl', key, source)} ei
        JOIN ${t('jacg_method_info', key, source)} mi
          ON mi.simple_class_name = ei.simple_class_name
        WHERE ei.type = 'i'
          AND ei.upward_simple_class_name IN (${placeholders})
          AND (mi.access_flags & 1) != 0
        ORDER BY interface_name, impl_simple_class_name, mi.method_name
      `).all(...batch) as {
        interface_name: string;
        full_interface_name: string | null;
        impl_simple_class_name: string;
        impl_class_name: string;
        method_hash: string;
        method_name: string;
        full_method: string;
        return_type: string | null;
      }[];

      for (const row of rows) {
        if (!row.interface_name || results.has(row.interface_name)) continue;
        results.set(row.interface_name, {
          project: key,
          interfaceName: row.interface_name,
          fullInterfaceName: row.full_interface_name || interfaceNames.get(row.interface_name) || row.interface_name,
          implSimpleClassName: row.impl_simple_class_name,
          implClassName: row.impl_class_name,
          methodHash: row.method_hash,
          methodName: row.method_name,
          fullMethod: row.full_method,
          returnType: row.return_type,
        });
      }
    }
  }

  return results;
}

function matchesDubboProvider(item: DubboProviderInterface, query: string): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return [
    item.interfaceName,
    item.fullInterfaceName,
    item.implSimpleClassName,
    item.implClassName,
    item.methodName,
    item.fullMethod,
    item.returnType,
  ].some(value => value?.toLowerCase().includes(q));
}

export function countDubboProviderInterfaces(projectKey: string, query = ''): number {
  const trimmedQuery = query.trim();
  return [...collectDubboProviderInterfaces(projectKey).values()]
    .filter(item => matchesDubboProvider(item, trimmedQuery))
    .length;
}

export function listProjectDubboProviderInterfaces(projectKey: string, limit = 100, offset = 0, query = ''): DubboProviderInterface[] {
  const trimmedQuery = query.trim();
  return [...collectDubboProviderInterfaces(projectKey).values()]
    .filter(item => matchesDubboProvider(item, trimmedQuery))
    .sort((a, b) => a.interfaceName.localeCompare(b.interfaceName))
    .slice(offset, offset + limit);
}

/** Dubbo 接口实现查找结果 */
export interface DubboImplResult {
  /** 实现类所在项目 */
  project: string;
  /** 实现类的 method_hash */
  implMethodHash: string;
  /** 实现类简单类名 */
  implSimpleClassName: string;
}

/** 跨项目查找 Dubbo 接口的实现类（带循环检测和深度限制） */
export function findDubboImplAcrossProjects(
  interfaceClassName: string,
  methodName: string,
  _visited?: Set<string>,
  _depth?: number
): DubboImplResult | null {
  const visited = _visited || new Set<string>();
  const depth = _depth || 0;

  if (depth >= CONFIG.dubbo.maxLookupDepth || visited.has(interfaceClassName)) return null;
  visited.add(interfaceClassName);

  for (const key of getProjectKeys()) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        // 查找直接实现该接口的类（type='i'）
        const implRows = db.prepare(`
          SELECT simple_class_name, class_name
          FROM ${t('jacg_extends_impl', key, source)}
          WHERE upward_class_name = ? AND type = 'i'
        `).all(interfaceClassName) as ExtendsImplRow[];

        for (const implRow of implRows) {
          const implClassName = implRow.class_name;
          const implSimple = implRow.simple_class_name;

          // 如果找到的还是接口（类名中不含 Impl），递归查找其实现类
          if (!implSimple.includes('Impl') && !implSimple.includes('$')) {
            const deeper = findDubboImplAcrossProjects(implClassName, methodName, visited, depth + 1);
            if (deeper) return deeper;
            continue;
          }

          // 在该项目的 method_info 中查找对应方法
          const methodRow = db.prepare(`
            SELECT method_hash
            FROM ${t('jacg_method_info', key, source)}
            WHERE simple_class_name = ? AND method_name = ?
            LIMIT 1
          `).get(implSimple, methodName) as { method_hash: string } | undefined;

          if (methodRow) {
            return {
              project: normalizeProjectKey(key),
              implMethodHash: methodRow.method_hash,
              implSimpleClassName: implSimple,
            };
          }
        }
      }
    } catch (e) { log.warn(`findDubboImplAcrossProjects skip project ${key}:`, e); }
  }
  return null;
}

/** 定时任务信息 */
export interface ScheduledTask {
  project: string;
  methodHash: string;
  jobName: string;
  annotationName: string;
  simpleClassName: string;
  fullMethod: string;
  returnType: string;
}

/** 统计指定项目的定时任务方法数 */
export function countScheduledTasks(projectKey: string): number {
  const annotationPattern = getScheduledTaskAnnotationNamePattern();
  if (!annotationPattern) return 0;

  const key = normalizeProjectKey(projectKey);
  let total = 0;

  for (const { db, source } of getProjectSourceDbs(key)) {
    total += (db.prepare(`
      SELECT COUNT(DISTINCT method_hash) as count
      FROM ${t('jacg_method_annotation', key, source)}
      WHERE annotation_name LIKE ?
    `).get(annotationPattern) as CountRow).count;
  }

  return total;
}

/** 搜索定时任务（跨项目） */
export function searchScheduledTasks(query: string, limit = 50, projectKeys?: string[]): ScheduledTask[] {
  const annotationPattern = getScheduledTaskAnnotationNamePattern();
  if (!annotationPattern) return [];

  const trimmedQuery = query.trim();
  const pattern = `%${escapeLike(trimmedQuery)}%`;
  const results: ScheduledTask[] = [];
  const dedup = new Map<string, ScheduledTask & { _values: string[] }>();
  const keys = normalizeProjectKeys(projectKeys) || getProjectKeys();

  for (const key of keys) {
    try {
      for (const { db, source } of getProjectSourceDbs(key)) {
        const rows = db.prepare(`
          SELECT method_hash, annotation_name, attribute_name, attribute_value, full_method, return_type, simple_class_name
          FROM ${t('jacg_method_annotation', key, source)}
          WHERE annotation_name LIKE ?
            AND (
              ? = ''
              OR attribute_value LIKE ? ESCAPE '\\'
              OR simple_class_name LIKE ? ESCAPE '\\'
              OR full_method LIKE ? ESCAPE '\\'
            )
          ORDER BY simple_class_name, full_method, attribute_name
        `).all(annotationPattern, trimmedQuery, pattern, pattern, pattern) as MethodAnnotationRow[];

        for (const row of rows) {
          const dedupKey = `${normalizeProjectKey(key)}:${row.method_hash}`;
          const existing = dedup.get(dedupKey);
          if (existing) {
            if (row.attribute_value) existing._values.push(row.attribute_value);
            continue;
          }
          dedup.set(dedupKey, {
            project: normalizeProjectKey(key),
            methodHash: row.method_hash,
            jobName: row.attribute_value || row.annotation_name,
            annotationName: row.annotation_name,
            simpleClassName: row.simple_class_name,
            fullMethod: row.full_method,
            returnType: row.return_type || 'void',
            _values: row.attribute_value ? [row.attribute_value] : [],
          });
        }
      }
    } catch (e) { log.warn(`searchScheduledTasks skip project ${key}:`, e); }
  }

  for (const task of dedup.values()) {
    const values = [...new Set(task._values.filter(Boolean))];
    results.push({
      project: task.project,
      methodHash: task.methodHash,
      jobName: values.length > 0 ? values.join(', ') : task.annotationName,
      annotationName: task.annotationName,
      simpleClassName: task.simpleClassName,
      fullMethod: task.fullMethod,
      returnType: task.returnType,
    });
  }

  return results.sort((a, b) => a.jobName.localeCompare(b.jobName)).slice(0, limit);
}

// ============ 通用工具函数 ============

/** 从 fullMethod 中提取方法名（去掉包名和参数） */
export function parseMethodName(fullMethod: string): string {
  const colonIndex = fullMethod.lastIndexOf(':');
  if (colonIndex === -1) return fullMethod;
  return fullMethod.substring(colonIndex + 1).split('(')[0];
}

/** 从 fullMethod 中提取完整类名 */
export function parseClassName(fullMethod: string): string {
  const colonIndex = fullMethod.lastIndexOf(':');
  if (colonIndex === -1) return fullMethod;
  return fullMethod.substring(0, colonIndex);
}
