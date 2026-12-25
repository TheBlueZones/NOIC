// 标签解析与颜色映射工具

import type { CallNode } from '@/types/dsl';

/** 所有合法标签（CallType 枚举 + 业务别名），非标准标签直接丢弃 */
export const VALID_TAGS: ReadonlySet<string> = new Set([
  // CallType 枚举
  'internal', 'impl', 'db:select', 'db:insert', 'db:update', 'db:delete',
  'rpc:dubbo', 'rpc:http', 'rpc:http:get', 'rpc:http:post',
  'cache:get', 'cache:set', 'cache:delete',
  'mq:send', 'mq:receive', 'es:query', 'es:index',
  'file:read', 'file:write', 'lock', 'async', 'schedule',
  // 业务别名
  'core', 'validate', 'transform', 'getter', 'setter',
  'util', 'log', 'notify', 'factory', 'callback',
  // biz:xxx 标准形式
  'biz:core', 'biz:validate', 'biz:transform', 'biz:getter', 'biz:setter',
  'biz:util', 'biz:log', 'biz:notify', 'biz:factory', 'biz:callback',
]);

/** 默认关键节点标签（I/O 和外部交互类型） */
export const DEFAULT_KEY_NODE_TAGS: ReadonlySet<string> = new Set([
  'db:select', 'db:insert', 'db:update', 'db:delete',
  'rpc:dubbo', 'rpc:http', 'rpc:http:get', 'rpc:http:post',
  'cache:get', 'cache:set', 'cache:delete',
  'mq:send', 'mq:receive',
  'es:query', 'es:index',
  'file:read', 'file:write',
  'lock', 'async', 'schedule',
]);

/** preference key for key node tags config */
export const KEY_NODE_TAGS_PREF_KEY = 'call-chain.keyNodeTags';

/** 判断节点是否为关键节点 */
export function isKeyNode(node: CallNode, keyTags: ReadonlySet<string>): boolean {
  const tags = parseNodeTags(node.type || '');
  return tags.some(tag => keyTags.has(tag));
}

/**
 * 解析节点的 rawType 为标准化标签数组
 * 处理：逗号分隔、"db:select table_name" 格式、"rpc:dubbo[project]" 格式
 * 非标准标签直接丢弃
 */
export function parseNodeTags(rawType: string): string[] {
  if (!rawType) return [];
  return rawType
    .split(',')
    .map(t => t.trim())
    .filter(Boolean)
    .map(t => {
      // "db:select table_name" → "db:select"
      if (t.includes(' ')) return t.split(' ')[0];
      // "rpc:dubbo[project]" → "rpc:dubbo"
      if (t.startsWith('rpc:dubbo[')) return 'rpc:dubbo';
      return t;
    })
    .filter(t => VALID_TAGS.has(t));
}

/** 去重后的标签列表 */
export function parseUniqueNodeTags(rawType: string): string[] {
  return Array.from(new Set(parseNodeTags(rawType)));
}

// ============ 颜色映射（配置化，替代 if-else 链） ============

const BASE = 'border shadow-sm';

/** 业务标签别名 → 标准 biz:xxx 格式 */
const BIZ_ALIAS: Record<string, string> = {
  core: 'biz:core',
  validate: 'biz:validate',
  transform: 'biz:transform',
  getter: 'biz:getter',
  setter: 'biz:setter',
  util: 'biz:util',
  log: 'biz:log',
  notify: 'biz:notify',
  factory: 'biz:factory',
  callback: 'biz:callback',
};

/** 精确匹配的颜色映射 */
const EXACT_COLOR_MAP: Record<string, string> = {
  // db
  'db:select':    `${BASE} bg-emerald-200 text-emerald-950 border-emerald-300 dark:bg-emerald-900/70 dark:text-emerald-100 dark:border-emerald-700/70`,
  'db:insert':    `${BASE} bg-green-200 text-green-950 border-green-300 dark:bg-green-900/70 dark:text-green-100 dark:border-green-700/70`,
  'db:update':    `${BASE} bg-lime-200 text-lime-950 border-lime-300 dark:bg-lime-900/70 dark:text-lime-100 dark:border-lime-700/70`,
  'db:delete':    `${BASE} bg-rose-200 text-rose-950 border-rose-300 dark:bg-rose-900/70 dark:text-rose-100 dark:border-rose-700/70`,
  // cache
  'cache:get':    `${BASE} bg-amber-200 text-amber-950 border-amber-300 dark:bg-amber-900/70 dark:text-amber-100 dark:border-amber-700/70`,
  'cache:set':    `${BASE} bg-orange-200 text-orange-950 border-orange-300 dark:bg-orange-900/70 dark:text-orange-100 dark:border-orange-700/70`,
  'cache:delete': `${BASE} bg-red-200 text-red-950 border-red-300 dark:bg-red-900/70 dark:text-red-100 dark:border-red-700/70`,
  // rpc
  'rpc:dubbo':    `${BASE} bg-fuchsia-200 text-fuchsia-950 border-fuchsia-300 dark:bg-fuchsia-900/70 dark:text-fuchsia-100 dark:border-fuchsia-700/70`,
  'rpc:http':     `${BASE} bg-sky-200 text-sky-950 border-sky-300 dark:bg-sky-900/70 dark:text-sky-100 dark:border-sky-700/70`,
  // mq
  'mq:send':      `${BASE} bg-orange-200 text-orange-950 border-orange-300 dark:bg-orange-900/70 dark:text-orange-100 dark:border-orange-700/70`,
  'mq:receive':   `${BASE} bg-cyan-200 text-cyan-950 border-cyan-300 dark:bg-cyan-900/70 dark:text-cyan-100 dark:border-cyan-700/70`,
  // es
  'es:query':     `${BASE} bg-cyan-200 text-cyan-950 border-cyan-300 dark:bg-cyan-900/70 dark:text-cyan-100 dark:border-cyan-700/70`,
  'es:index':     `${BASE} bg-teal-200 text-teal-950 border-teal-300 dark:bg-teal-900/70 dark:text-teal-100 dark:border-teal-700/70`,
  // file
  'file:read':    `${BASE} bg-pink-200 text-pink-950 border-pink-300 dark:bg-pink-900/70 dark:text-pink-100 dark:border-pink-700/70`,
  'file:write':   `${BASE} bg-rose-200 text-rose-950 border-rose-300 dark:bg-rose-900/70 dark:text-rose-100 dark:border-rose-700/70`,
  // misc technical
  'lock':         `${BASE} bg-red-200 text-red-950 border-red-300 dark:bg-red-900/75 dark:text-red-100 dark:border-red-700/75`,
  'async':        `${BASE} bg-indigo-200 text-indigo-950 border-indigo-300 dark:bg-indigo-900/70 dark:text-indigo-100 dark:border-indigo-700/70`,
  // biz
  'biz:core':      `${BASE} bg-blue-200 text-blue-950 border-blue-300 dark:bg-blue-900/70 dark:text-blue-100 dark:border-blue-700/70`,
  'biz:validate':  `${BASE} bg-amber-200 text-amber-950 border-amber-300 dark:bg-amber-900/70 dark:text-amber-100 dark:border-amber-700/70`,
  'biz:transform': `${BASE} bg-teal-200 text-teal-950 border-teal-300 dark:bg-teal-900/70 dark:text-teal-100 dark:border-teal-700/70`,
  'biz:getter':    `${BASE} bg-sky-200 text-sky-950 border-sky-300 dark:bg-sky-900/70 dark:text-sky-100 dark:border-sky-700/70`,
  'biz:setter':    `${BASE} bg-cyan-200 text-cyan-950 border-cyan-300 dark:bg-cyan-900/70 dark:text-cyan-100 dark:border-cyan-700/70`,
  'biz:util':      `${BASE} bg-slate-200 text-slate-950 border-slate-300 dark:bg-slate-800/80 dark:text-slate-100 dark:border-slate-700/70`,
  'biz:log':       `${BASE} bg-stone-200 text-stone-950 border-stone-300 dark:bg-stone-800/80 dark:text-stone-100 dark:border-stone-700/70`,
  'biz:notify':    `${BASE} bg-fuchsia-200 text-fuchsia-950 border-fuchsia-300 dark:bg-fuchsia-900/70 dark:text-fuchsia-100 dark:border-fuchsia-700/70`,
  'biz:factory':   `${BASE} bg-violet-200 text-violet-950 border-violet-300 dark:bg-violet-900/70 dark:text-violet-100 dark:border-violet-700/70`,
  'biz:callback':  `${BASE} bg-rose-200 text-rose-950 border-rose-300 dark:bg-rose-900/70 dark:text-rose-100 dark:border-rose-700/70`,
  // other
  'impl':          `${BASE} bg-slate-200 text-slate-950 border-slate-300 dark:bg-slate-800/80 dark:text-slate-100 dark:border-slate-700/70`,
  'internal':      `${BASE} bg-gray-100 text-gray-600 border-gray-200 dark:bg-gray-700/50 dark:text-gray-400 dark:border-gray-600`,
};

/** 前缀匹配的颜色映射（按优先级排序） */
const PREFIX_COLOR_MAP: [string, string][] = [
  ['db:',    `${BASE} bg-emerald-200 text-emerald-950 border-emerald-300 dark:bg-emerald-900/70 dark:text-emerald-100 dark:border-emerald-700/70`],
  ['cache:', `${BASE} bg-amber-200 text-amber-950 border-amber-300 dark:bg-amber-900/70 dark:text-amber-100 dark:border-amber-700/70`],
  ['rpc:',   `${BASE} bg-violet-200 text-violet-950 border-violet-300 dark:bg-violet-900/70 dark:text-violet-100 dark:border-violet-700/70`],
  ['http:',  `${BASE} bg-sky-200 text-sky-950 border-sky-300 dark:bg-sky-900/70 dark:text-sky-100 dark:border-sky-700/70`],
  ['mq:',    `${BASE} bg-orange-200 text-orange-950 border-orange-300 dark:bg-orange-900/70 dark:text-orange-100 dark:border-orange-700/70`],
  ['es:',    `${BASE} bg-cyan-200 text-cyan-950 border-cyan-300 dark:bg-cyan-900/70 dark:text-cyan-100 dark:border-cyan-700/70`],
  ['file:',  `${BASE} bg-pink-200 text-pink-950 border-pink-300 dark:bg-pink-900/70 dark:text-pink-100 dark:border-pink-700/70`],
];

const DEFAULT_COLOR = `${BASE} bg-gray-200 text-gray-950 border-gray-300 dark:bg-gray-800/80 dark:text-gray-100 dark:border-gray-700/70`;

/** 获取标签的颜色样式 */
export function getTypeColor(rawType: string): string {
  let type = rawType.trim();

  // 业务标签别名
  if (!type.includes(':') && BIZ_ALIAS[type]) type = BIZ_ALIAS[type];
  if (type.startsWith('rpc:dubbo[')) type = 'rpc:dubbo';

  // 精确匹配
  const exact = EXACT_COLOR_MAP[type];
  if (exact) return exact;

  // 前缀匹配
  for (const [prefix, color] of PREFIX_COLOR_MAP) {
    if (type.startsWith(prefix)) return color;
  }

  return DEFAULT_COLOR;
}
