// 调用链构建器 - 基于 java-all-call-graph 多项目数据

import {
  findDubboImplAcrossProjects,
  getApiInfo,
  getCallees,
  getDubboInterfaces,
  getMethodLineNumber,
  getMethodSemantics,
  getMybatisTableBySimpleClass,
  type MethodCall,
  type SpringController,
} from './jacg-db';
import { CONFIG } from './config';
import type { CallChainDoc, CallNode, CallType, EntryPoint } from '@/types/dsl';
import { VALID_TAGS } from './tag-utils';

/** 调用链构建配置 */
interface BuildOptions {
  maxDepth?: number;
  filterJdk?: boolean;
}

/** visited key 使用 project:methodHash 复合键，避免跨项目误判 */
type VisitedSet = Set<string>;

function visitedKey(project: string, methodHash: string): string {
  return `${project}:${methodHash}`;
}

/**
 * 从 Controller 入口构建完整调用链
 */
export function buildCallChainFromController(
  controller: SpringController,
  options: BuildOptions = {}
): CallChainDoc {
  const { maxDepth = CONFIG.chain.defaultMaxDepth, filterJdk = true } = options;
  const project = controller.project;

  let entry: EntryPoint;
  try {
    entry = buildEntryPoint(controller);
  } catch (e) {
    throw new Error(`Failed to build entry point for ${controller.fullMethod}: ${e instanceof Error ? e.message : String(e)}`);
  }

  const lineInfo = getMethodLineNumber(controller.methodHash, project);
  if (lineInfo) {
    entry.file = `${controller.simpleClassName}.java:${lineInfo.minLineNumber}-${lineInfo.maxLineNumber}`;
  }

  const visited: VisitedSet = new Set();
  const dubboIfaces = getDubboInterfaces(project);
  const chain = buildCallChainRecursive(controller.methodHash, project, 0, maxDepth, filterJdk, visited, dubboIfaces);

  return { version: '1.0', entry, chain };
}

/**
 * 从方法 hash 构建调用链
 */
export function buildCallChainFromMethodHash(
  methodHash: string,
  project: string,
  options: BuildOptions = {}
): CallNode[] {
  const { maxDepth = CONFIG.chain.defaultMaxDepth, filterJdk = true } = options;
  const visited: VisitedSet = new Set();
  const dubboIfaces = getDubboInterfaces(project);
  return buildCallChainRecursive(methodHash, project, 0, maxDepth, filterJdk, visited, dubboIfaces);
}

/**
 * 构建入口点信息
 */
function buildEntryPoint(controller: SpringController): EntryPoint {
  const annotationLower = controller.annotationName.toLowerCase();
  let type = 'http:get';
  if (annotationLower.includes('post')) type = 'http:post';
  else if (annotationLower.includes('put')) type = 'http:put';
  else if (annotationLower.includes('delete')) type = 'http:delete';
  else if (annotationLower.includes('patch')) type = 'http:patch';

  const handler = parseHandler(controller.fullMethod);
  const apiInfo = getApiInfo(controller.methodHash);

  return {
    type,
    path: controller.showUri,
    handler,
    file: `${controller.simpleClassName}.java`,
    description: apiInfo?.description || undefined,
    funcDesc: apiInfo?.action || undefined,
    methodHash: controller.methodHash,
  };
}

/**
 * 递归构建调用链
 */
function buildCallChainRecursive(
  methodHash: string,
  project: string,
  depth: number,
  maxDepth: number,
  filterJdk: boolean,
  visited: VisitedSet,
  dubboIfaces: Set<string>
): CallNode[] {
  if (depth >= maxDepth) return [];
  // 使用 project:methodHash 复合键，避免跨项目同名方法误判
  const vKey = visitedKey(project, methodHash);
  if (visited.has(vKey)) return [];
  visited.add(vKey);

  const callees = getCallees(methodHash, project);
  if (callees.length === 0) return [];

  const nodes: CallNode[] = [];
  const seenHashes = new Set<string>();

  for (const call of callees) {
    // 同层级去重
    if (seenHashes.has(call.calleeMethodHash)) continue;
    seenHashes.add(call.calleeMethodHash);

    if (filterJdk && (isJdkClass(call.calleeSimpleClassName) || isJdkClass(call.calleeFullMethod))) {
      continue;
    }
    if (shouldSkipCall(call)) continue;

    const node = buildCallNode(call, project, depth, maxDepth, filterJdk, visited, dubboIfaces);
    if (node) {
      nodes.push(node);
    }
  }

  return nodes;
}

/**
 * 构建单个调用节点
 */
function buildCallNode(
  call: MethodCall,
  project: string,
  depth: number,
  maxDepth: number,
  filterJdk: boolean,
  visited: VisitedSet,
  dubboIfaces: Set<string>
): CallNode | null {
  const { type: callType, tableName, dubboProject, dubboImplMethodHash } = resolveCallType(call, project, dubboIfaces);

  // call 字段只用简单类名（去掉包名前缀）
  const simpleClass = extractSimpleClassName(call.calleeSimpleClassName);

  const lineInfo = getMethodLineNumber(call.calleeMethodHash, project);
  let file = `${simpleClass}.java`;
  if (lineInfo) {
    file = `${simpleClass}.java:${lineInfo.minLineNumber}-${lineInfo.maxLineNumber}`;
  }

  // 优先使用 semantics.db 中的 method_info 描述
  const semantics = getMethodSemantics(call.calleeMethodHash);
  const desc = semantics?.description || buildDescription(call, callType, tableName);

  // type 优先级：Dubbo跨项目 > db带表名 > semantics.tag > 规则推断
  let nodeType: CallType;
  if (dubboProject) {
    nodeType = `rpc:dubbo[${dubboProject}]` as CallType;
  } else if (tableName && callType.startsWith('db:')) {
    nodeType = `${callType} ${tableName}` as CallType;
  } else if (semantics?.tag && VALID_TAGS.has(semantics.tag)) {
    nodeType = semantics.tag as CallType;
  } else {
    nodeType = callType;
  }

  const node: CallNode = {
    call: `${simpleClass}#${call.calleeMethodName}`,
    type: nodeType,
    file,
    desc,
    fullMethod: call.calleeFullMethod,
    methodHash: call.calleeMethodHash,
    funcDesc: semantics?.funcDesc || undefined,
  };

  // Dubbo 跨项目展开：用目标项目的实现类继续递归
  const alreadyVisited = visited.has(visitedKey(project, call.calleeMethodHash));
  if (!alreadyVisited) {
    if (callType === 'rpc:dubbo' && dubboProject && dubboImplMethodHash) {
      const children = buildCallChainRecursive(
        dubboImplMethodHash,
        dubboProject,
        depth + 1,
        maxDepth,
        filterJdk,
        visited,
        dubboIfaces
      );
      if (children.length > 0) {
        node.children = children;
      }
    } else {
      const children = buildCallChainRecursive(
        call.calleeMethodHash,
        project,
        depth + 1,
        maxDepth,
        filterJdk,
        visited,
        dubboIfaces
      );
      if (children.length > 0) {
        node.children = children;
      }
    }
  }

  return node;
}

/**
 * 从可能带包名的类名中提取简单类名
 * "com.xxx.BaseResponse" -> "BaseResponse"
 * "BaseResponse" -> "BaseResponse"
 */
function extractSimpleClassName(className: string): string {
  if (!className) return 'Unknown';
  const dotIndex = className.lastIndexOf('.');
  return dotIndex >= 0 ? className.substring(dotIndex + 1) : className;
}

/** 数据类后缀集合（DTO/VO/Enum/Properties/Builder 等） */
const DATA_CLASS_SUFFIXES = new Set([
  'DTO', 'VO', 'DO', 'Entity', 'Enum', 'Properties', 'Builder', 'Config', 'Request', 'Response', 'Query', 'Message', 'Event',
]);

/**
 * 判断是否是数据类（DTO/VO/Enum/Properties/Builder 等）
 */
function isDataClassName(simpleClassName: string): boolean {
  if (simpleClassName.includes('$') || simpleClassName.endsWith('[]')) return true;
  for (const suffix of DATA_CLASS_SUFFIXES) {
    if (simpleClassName.endsWith(suffix)) return true;
  }
  return false;
}

/** resolveCallType 的返回结果 */
interface ResolveResult {
  type: CallType;
  tableName?: string;
  /** Dubbo 实现类所在项目 */
  dubboProject?: string;
  /** Dubbo 实现类的 methodHash */
  dubboImplMethodHash?: string;
}

/**
 * 解析调用类型
 */
function resolveCallType(call: MethodCall, project: string, dubboIfaces: Set<string>): ResolveResult {
  const { calleeSimpleClassName, calleeMethodName } = call;
  const classNameLower = calleeSimpleClassName.toLowerCase();
  const methodLower = calleeMethodName.toLowerCase();

  // 检查是否是 Dubbo 接口调用（call_type=INT 且被调用类在 Dubbo 接口列表中）
  if (call.callType === 'INT') {
    if (dubboIfaces.has(calleeSimpleClassName)) {
      // 从 full_method 中提取完整接口类名：com.xxx.TaskService:method(args) -> com.xxx.TaskService
      const fullClassName = call.calleeFullMethod.split(':')[0];
      const impl = findDubboImplAcrossProjects(fullClassName, calleeMethodName);
      return {
        type: 'rpc:dubbo',
        dubboProject: impl?.project,
        dubboImplMethodHash: impl?.implMethodHash,
      };
    }
  }

  // 检查是否是 MyBatis DAO / Mapper 调用
  if (classNameLower.includes('dao') || classNameLower.includes('mapper')) {
    const mybatisInfo = getMybatisTableBySimpleClass(calleeSimpleClassName, calleeMethodName, project);
    if (mybatisInfo) {
      const tableName = mybatisInfo.tableName;
      switch (mybatisInfo.sqlStatement.toLowerCase()) {
        case 'select': return { type: 'db:select', tableName };
        case 'insert': return { type: 'db:insert', tableName };
        case 'update': return { type: 'db:update', tableName };
        case 'delete': return { type: 'db:delete', tableName };
      }
    }
    // 兜底：从类名推断表名（去掉 Mapper/Dao 等后缀，驼峰转下划线）
    const guessedTable = guessTableNameFromClass(calleeSimpleClassName);
    const guessedType = guessDbTypeByMethodName(methodLower);
    return guessedTable ? { type: guessedType, tableName: guessedTable } : { type: guessedType };
  }

  // 检查 Redis/缓存操作（含业务封装类 BatRedis、BatCache，排除数据类）
  if (classNameLower.includes('redis') || classNameLower.includes('cache')
      || classNameLower.includes('jedis')) {
    if (isDataClassName(calleeSimpleClassName)) return { type: 'internal' };
    if (methodLower.includes('get') || methodLower.includes('read') || methodLower.includes('load')) return { type: 'cache:get' };
    if (methodLower.includes('set') || methodLower.includes('put') || methodLower.includes('write') || methodLower.includes('save')) return { type: 'cache:set' };
    if (methodLower.includes('del') || methodLower.includes('remove') || methodLower.includes('evict')) return { type: 'cache:delete' };
    return { type: 'internal' };
  }

  // 检查 HTTP 调用（含 HttpGet/HttpPost/CloseableHttpClient 等）
  if (classNameLower.includes('httpclient') || classNameLower.includes('resttemplate')
      || classNameLower.includes('webclient') || classNameLower.includes('feign')
      || classNameLower === 'httpget' || classNameLower === 'httppost'
      || classNameLower === 'httpput' || classNameLower === 'httpdelete') {
    if (methodLower.includes('post') || classNameLower === 'httppost') return { type: 'rpc:http:post' };
    return { type: 'rpc:http:get' };
  }

  // 检查消息队列（含 Tiger、Kafka、Rabbit，排除数据类）
  if (classNameLower.includes('kafka') || classNameLower.includes('rabbit')
      || classNameLower.includes('tiger') || classNameLower.includes('producer')
      || classNameLower.includes('mq')) {
    if (isDataClassName(calleeSimpleClassName)) return { type: 'internal' };
    if (methodLower.includes('send') || methodLower.includes('publish') || methodLower.includes('produce')) return { type: 'mq:send' };
    if (methodLower.includes('receive') || methodLower.includes('consume') || methodLower.includes('poll')) return { type: 'mq:receive' };
    return { type: 'internal' };
  }

  // 检查 ES（排除数据类）
  if (classNameLower.includes('elasticsearch') || classNameLower.includes('estemplate')
      || classNameLower.includes('esclient') || classNameLower.includes('searchrequest')) {
    if (isDataClassName(calleeSimpleClassName)) return { type: 'internal' };
    if (methodLower.includes('search') || methodLower.includes('query') || methodLower.includes('get')) return { type: 'es:query' };
    if (methodLower.includes('index') || methodLower.includes('save') || methodLower.includes('bulk')) return { type: 'es:index' };
    return { type: 'internal' };
  }

  // 检查文件/OSS 操作
  if (classNameLower.includes('file') || classNameLower.includes('inputstream')
      || classNameLower.includes('outputstream') || classNameLower.includes('oss')
      || classNameLower.includes('hdfs')) {
    if (methodLower.includes('read') || methodLower.includes('download') || methodLower.includes('get')) return { type: 'file:read' };
    if (methodLower.includes('write') || methodLower.includes('upload') || methodLower.includes('put')) return { type: 'file:write' };
  }

  // 检查异步
  if (classNameLower.includes('async') || classNameLower.includes('executor')
      || classNameLower.includes('threadpool') || classNameLower.includes('completablefuture')) {
    return { type: 'async' };
  }

  // 检查锁（含业务封装 BatLock）
  if (classNameLower.includes('lock')) {
    return { type: 'lock' };
  }

  // 默认为内部调用
  return { type: 'internal' };
}

/**
 * 根据方法名猜测 DB 操作类型
 */
/** 从 Mapper/Dao 类名推断表名：去后缀 → 驼峰转下划线 */
function guessTableNameFromClass(simpleClassName: string): string | undefined {
  // 按长度优先去掉后缀
  const suffixes = ['ExtendMapper', 'DOMapper', 'DtoMapper', 'Mapper', 'ExtendDao', 'Dao', 'DO'];
  let name = simpleClassName;
  for (const suffix of suffixes) {
    if (name.endsWith(suffix)) {
      name = name.slice(0, -suffix.length);
      break;
    }
  }
  if (!name) return undefined;
  // 驼峰转下划线并转小写
  const tableName = name
    .replace(/([A-Z])/g, '_$1')
    .toLowerCase()
    .replace(/^_/, '');
  return tableName || undefined;
}

function guessDbTypeByMethodName(methodLower: string): CallType {
  if (methodLower.startsWith('get') || methodLower.startsWith('find')
      || methodLower.startsWith('select') || methodLower.startsWith('query')
      || methodLower.startsWith('list') || methodLower.startsWith('count')
      || methodLower.startsWith('load') || methodLower.startsWith('fetch')) {
    return 'db:select';
  }
  if (methodLower.startsWith('insert') || methodLower.startsWith('add')
      || methodLower.startsWith('create') || methodLower.startsWith('save')
      || methodLower.startsWith('batch')) {
    return 'db:insert';
  }
  if (methodLower.startsWith('update') || methodLower.startsWith('modify')
      || methodLower.startsWith('set') || methodLower.startsWith('change')) {
    return 'db:update';
  }
  if (methodLower.startsWith('delete') || methodLower.startsWith('remove')
      || methodLower.startsWith('drop')) {
    return 'db:delete';
  }
  return 'db:select';
}

/**
 * 构建调用描述
 */
function buildDescription(call: MethodCall, callType: CallType, tableName?: string): string {
  const { calleeSimpleClassName, calleeMethodName } = call;
  const simpleClass = extractSimpleClassName(calleeSimpleClassName);

  switch (callType) {
    case 'db:select':
      return `查询 ${tableName || simpleClass.replace(/DAO|DaoService|Mapper|Service/gi, '')} 表`;
    case 'db:insert':
      return `插入 ${tableName || simpleClass.replace(/DAO|DaoService|Mapper|Service/gi, '')} 表`;
    case 'db:update':
      return `更新 ${tableName || simpleClass.replace(/DAO|DaoService|Mapper|Service/gi, '')} 表`;
    case 'db:delete':
      return `删除 ${tableName || simpleClass.replace(/DAO|DaoService|Mapper|Service/gi, '')} 表`;
    case 'cache:get':
      return `读取缓存 ${calleeMethodName}`;
    case 'cache:set':
      return `写入缓存 ${calleeMethodName}`;
    case 'cache:delete':
      return `删除缓存 ${calleeMethodName}`;
    case 'rpc:http:get':
      return `HTTP GET ${simpleClass}`;
    case 'rpc:http:post':
      return `HTTP POST ${simpleClass}`;
    case 'rpc:dubbo':
      return `Dubbo 调用 ${simpleClass}#${calleeMethodName}`;
    case 'mq:send':
      return `发送消息 ${simpleClass}#${calleeMethodName}`;
    case 'mq:receive':
      return `接收消息 ${simpleClass}#${calleeMethodName}`;
    case 'es:query':
      return `ES 查询 ${calleeMethodName}`;
    case 'es:index':
      return `ES 索引 ${calleeMethodName}`;
    case 'file:read':
      return `读取文件`;
    case 'file:write':
      return `写入文件`;
    case 'async':
      return `异步执行 ${calleeMethodName}`;
    case 'lock':
      return `获取锁 ${simpleClass}`;
    default:
      return '';
  }
}

/**
 * 解析处理方法签名为 类名#方法名 格式
 */
function parseHandler(fullMethod: string): string {
  const colonIndex = fullMethod.lastIndexOf(':');
  if (colonIndex === -1) return fullMethod;

  const className = fullMethod.substring(0, colonIndex);
  const methodPart = fullMethod.substring(colonIndex + 1);
  const methodName = methodPart.split('(')[0];

  const simpleClassName = className.split('.').pop() || className;
  return `${simpleClassName}#${methodName}`;
}

// ============ isJdkClass 模块级常量（避免每次调用重复创建） ============

const JDK_CLASSES = new Set([
  'Object', 'String', 'Integer', 'Long', 'Boolean', 'Double', 'Float', 'Number', 'Byte', 'Short', 'Character',
  'List', 'ArrayList', 'LinkedList', 'Map', 'HashMap', 'TreeMap', 'ConcurrentHashMap', 'LinkedHashMap',
  'Set', 'HashSet', 'TreeSet', 'LinkedHashSet', 'Collection', 'Collections', 'Arrays',
  'Optional', 'Stream', 'Collectors',
  'StringBuilder', 'StringBuffer', 'StringJoiner',
  'Thread', 'Runnable', 'Callable', 'Future', 'CompletableFuture',
  'Exception', 'RuntimeException', 'Error', 'Throwable', 'IllegalArgumentException', 'NullPointerException',
  'Logger', 'LoggerFactory', 'Log', 'Slf4j',
  'Assert', 'Objects', 'Math', 'Class', 'BigDecimal', 'BigInteger',
  'Date', 'LocalDate', 'LocalDateTime', 'Instant', 'Duration', 'Calendar',
  'Pattern', 'Matcher', 'UUID', 'Random', 'AtomicInteger', 'AtomicLong', 'AtomicBoolean',
  'Charset', 'StandardCharsets', 'Base64', 'MessageDigest',
  'Iterator', 'Iterable', 'Enumeration', 'Comparator',
  'System', 'Runtime', 'Process', 'ProcessBuilder',
  'Enum', 'Annotation', 'Proxy', 'Method', 'Field', 'Constructor',
]);

const MONITOR_CLASSES = new Set([
  'Cat', 'CatFilter', 'Transaction', 'MessageTree', 'MessageProducer',
  'Tracer', 'Span', 'SkyWalking',
]);

const FRAMEWORK_CLASSES = new Set([
  'JSONObject', 'JSONArray', 'JSON', 'TypeUtils', 'ParserConfig',
  'ObjectMapper', 'JsonParser', 'JsonGenerator', 'JsonNode',
  'BeanUtils', 'StringUtils', 'CollectionUtils', 'ObjectUtils', 'IOUtils', 'FileUtils',
  'Lists', 'Maps', 'Sets', 'Preconditions', 'Joiner', 'Splitter',
  'SqlSession', 'SqlSessionFactory',
  'ApplicationContext', 'BeanFactory', 'Environment',
  'BiConsumer', 'BiFunction', 'Supplier', 'Predicate', 'Function',
  'Consumer', 'BlockingQueue',
]);

const THIRD_PARTY_PREFIXES = [
  'com.alibaba.fastjson', 'com.fasterxml.jackson', 'com.google.gson',
  'org.springframework',
  'org.apache.commons',
  'com.google.common',
  'org.slf4j', 'ch.qos.logback',
  'org.apache.ibatis', 'org.mybatis',
  'org.apache.dubbo', 'com.alibaba.dubbo',
  'io.netty',
  'javax.', 'java.', 'sun.', 'com.sun.',
  'org.apache.http',
  'com.dianping.cat',
];

/**
 * 判断是否是 JDK 或第三方框架类（应该过滤的类）
 */
export function isJdkClass(simpleClassName: string): boolean {
  // 精确匹配或内部类匹配（ClassName$Inner）
  const dollarIdx = simpleClassName.indexOf('$');
  const baseName = dollarIdx >= 0 ? simpleClassName.substring(0, dollarIdx) : simpleClassName;

  if (JDK_CLASSES.has(baseName)) return true;
  if (MONITOR_CLASSES.has(baseName)) return true;

  // 第三方框架类 - 按包名前缀判断
  if (simpleClassName.includes('.')) {
    return THIRD_PARTY_PREFIXES.some(prefix => simpleClassName.startsWith(prefix));
  }

  // 检查简单类名的框架特征
  if (FRAMEWORK_CLASSES.has(baseName)) return true;

  return false;
}

// ============ shouldSkipCall 可配置跳过列表 ============

/** 通用 Object 方法，无业务语义 */
const SKIP_OBJECT_METHODS = new Set([
  'toString', 'hashCode', 'equals', 'compareTo', 'clone', 'finalize',
]);

/** MyBatis Example 类的条件构造方法 */
const SKIP_EXAMPLE_METHODS = new Set([
  'createCriteria', 'createCriteriaInternal', 'or', 'clear', 'setOrderByClause', 'setDistinct',
]);

/** 业务工具方法，无需展开 */
const SKIP_UTIL_METHODS = new Set([
  'redact', 'maskSensitiveData', 'sanitizeText', 'isAllowlisted',
]);

/** DTO/VO/DO 构造方法 */
const SKIP_DATA_BUILDER_METHODS = new Set([
  'builder', 'build', 'from', 'toBuilder',
]);

/** BaseResponse 的通用封装方法 */
const SKIP_BASE_RESPONSE_METHODS = new Set([
  'succResponse', 'failResponse',
]);

/** 整个类都应跳过的工具类 */
const SKIP_UTIL_CLASSES = new Set([
  'ConfigurationUtils', 'RedactionUtils',
]);

/**
 * 判断是否应该跳过此调用
 */
function shouldSkipCall(call: MethodCall): boolean {
  const { calleeMethodName, calleeSimpleClassName, callType } = call;

  // 跳过构造函数
  if (calleeMethodName === '<init>' || calleeMethodName === '<clinit>') return true;

  // 跳过 getter/setter（但保留 DAO/Service 的 get 方法）
  const classLower = calleeSimpleClassName.toLowerCase();
  const isDataClass = classLower.includes('dao') || classLower.includes('mapper')
    || classLower.includes('service') || classLower.includes('redis')
    || classLower.includes('cache');
  if (!isDataClass && /^(get|set|is)[A-Z]/.test(calleeMethodName) && calleeMethodName.length < 20) return true;

  // 跳过 toString/hashCode/equals 等
  if (SKIP_OBJECT_METHODS.has(calleeMethodName)) return true;

  // 跳过日志类
  if (calleeSimpleClassName.includes('Logger') || calleeSimpleClassName === 'Log') return true;

  // 跳过某些 call_type
  if (callType === '_LM') return true;

  // 跳过 MyBatis Example 类（Generator 生成的条件构造代码）
  const simpleClass = extractSimpleClassName(calleeSimpleClassName);
  if (simpleClass.endsWith('Example') && SKIP_EXAMPLE_METHODS.has(calleeMethodName)) return true;
  if (simpleClass.includes('Example$Criteria') || simpleClass.includes('Example$GeneratedCriteria')) return true;

  // 跳过 Lombok Builder 类
  if (simpleClass.includes('$') && simpleClass.includes('Builder')) return true;

  // 跳过通用响应封装/敏感词过滤等工具方法
  if (SKIP_UTIL_METHODS.has(calleeMethodName)) return true;

  // 跳过 BaseResponse 的通用封装方法
  if (simpleClass === 'BaseResponse' && SKIP_BASE_RESPONSE_METHODS.has(calleeMethodName)) return true;

  // 跳过 DTO/VO/DO 的 builder/from 等构造方法
  if (SKIP_DATA_BUILDER_METHODS.has(calleeMethodName)
    && (simpleClass.endsWith('DTO') || simpleClass.endsWith('VO') || simpleClass.endsWith('DO')
      || simpleClass.endsWith('Query') || simpleClass.endsWith('Request') || simpleClass.endsWith('Response'))) return true;

  // 跳过整个工具类
  if (SKIP_UTIL_CLASSES.has(simpleClass)) return true;

  return false;
}

/** 获取调用链的深度 */
export function getChainDepth(nodes: CallNode[]): number {
  if (nodes.length === 0) return 0;

  let maxDepth = 0;
  for (const node of nodes) {
    const childDepth = node.children ? getChainDepth(node.children) : 0;
    maxDepth = Math.max(maxDepth, 1 + childDepth);
  }
  return maxDepth;
}

/** 统计调用链中的节点数 */
export function countNodes(nodes: CallNode[]): number {
  let count = nodes.length;
  for (const node of nodes) {
    if (node.children) {
      count += countNodes(node.children);
    }
  }
  return count;
}
