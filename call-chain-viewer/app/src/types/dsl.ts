// T018: DSL 类型定义 - 对应 spec.md 中的数据结构

/** 调用链文档 - .chain.yaml 文件的顶层结构 */
export interface CallChainDoc {
  version: string;
  entry: EntryPoint;
  chain: CallNode[];
  summary?: string;
}

/** 入口点信息 */
export interface EntryPoint {
  /** 入口类型: http:get / http:post / dubbo 等 */
  type: string;
  /** HTTP 路径或 Dubbo 接口全限定名 */
  path: string;
  /** 处理方法: 类名#方法名 */
  handler: string;
  /** 源码位置: 相对路径:行号范围 */
  file: string;
  /** 接口功能描述 */
  description?: string;
  /** 功能名称（几个字概括） */
  funcDesc?: string;
  /** 方法 hash（用于编辑保存） */
  methodHash?: string;
}

/** 调用节点 */
export interface CallNode {
  /** 方法签名: 类名#方法名 */
  call: string;
  /** 调用类型 */
  type: CallType;
  /** 源码位置: 模块/路径/文件.java:起始行-结束行 */
  file: string;
  /** 一句话描述该调用做了什么 */
  desc: string;
  /** 完整方法签名（用于复制） */
  fullMethod?: string;
  /** 方法 hash（用于编辑保存） */
  methodHash?: string;
  /** 功能名称（人工填写，几个字概括） */
  funcDesc?: string;
  /** 入参列表 */
  params?: Param[];
  /** 返回值类型 */
  returns?: string;
  /** 副作用: none / read / write / send（预留，暂未填充） */
  sideEffect?: SideEffect;
  /** 上下文: loop / try-catch / transaction / async（预留，暂未填充） */
  context?: ContextType[];
  /** 子调用 */
  children?: CallNode[];
  /** 条件分支 */
  condition?: Condition;
}

/** 参数定义 */
export interface Param {
  name: string;
  type: string;
}

/** 条件分支 */
export interface Condition {
  type: 'if' | 'switch' | 'ternary';
  expression: string;
  branches: ConditionBranch[];
}

/** 条件分支项 */
export interface ConditionBranch {
  label: string;
  children: CallNode[];
}

/** 调用类型枚举 */
export type CallType =
  | 'internal'
  | 'impl'
  | 'db:select'
  | 'db:insert'
  | 'db:update'
  | 'db:delete'
  | 'rpc:dubbo'
  | 'rpc:http:get'
  | 'rpc:http:post'
  | 'cache:get'
  | 'cache:set'
  | 'cache:delete'
  | 'mq:send'
  | 'mq:receive'
  | 'es:query'
  | 'es:index'
  | 'file:read'
  | 'file:write'
  | 'lock'
  | 'async'
  | 'schedule';

/** 副作用类型 */
export type SideEffect = 'none' | 'read' | 'write' | 'send';

/** 上下文类型 */
export type ContextType = 'loop' | 'try-catch' | 'transaction' | 'async';
