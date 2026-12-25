// 集中管理所有配置常量，支持环境变量覆盖

function envInt(key: string, defaultVal: number): number {
  const val = process.env[key];
  if (!val) return defaultVal;
  const parsed = parseInt(val, 10);
  return isNaN(parsed) ? defaultVal : parsed;
}

export const CONFIG = {
  /** 数据库连接池 */
  db: {
    /** 连接空闲超时（毫秒），超时后自动关闭 */
    idleTimeoutMs: envInt('DB_IDLE_TIMEOUT_MS', 30 * 60 * 1000),
    /** 连接池扫描间隔（毫秒） */
    cleanupIntervalMs: envInt('DB_CLEANUP_INTERVAL_MS', 5 * 60 * 1000),
    /** SQLite cache_size pragma */
    cacheSize: envInt('DB_CACHE_SIZE', -2000),
  },

  /** 缓存 */
  cache: {
    /** LRU 缓存最大条目数 */
    maxSize: envInt('CACHE_MAX_SIZE', 200),
    /** 缓存 TTL（毫秒） */
    ttlMs: envInt('CACHE_TTL_MS', 10 * 60 * 1000),
  },

  /** PTY 终端 */
  pty: {
    /** 最大终端实例数 */
    maxInstances: envInt('PTY_MAX_INSTANCES', 20),
  },

  /** Dubbo */
  dubbo: {
    /** 接口实现查找最大递归深度 */
    maxLookupDepth: envInt('DUBBO_MAX_LOOKUP_DEPTH', 5),
  },

  /** Dashboard */
  dashboard: {
    /** 每个项目采样的 controller 数量 */
    samplePerProject: envInt('DASHBOARD_SAMPLE_PER_PROJECT', 20),
    /** 调用链深度测量上限 */
    maxChainDepth: envInt('DASHBOARD_MAX_CHAIN_DEPTH', 30),
  },

  /** 影响面分析 */
  impact: {
    /** 最大结果数 */
    maxResults: envInt('IMPACT_MAX_RESULTS', 500),
  },

  /** 调用链构建 */
  chain: {
    /** 默认最大深度 */
    defaultMaxDepth: 20,
  },
} as const;
