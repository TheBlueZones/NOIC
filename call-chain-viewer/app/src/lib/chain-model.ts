import type { CallChainDoc, CallNode, EntryPoint } from '@/types/dsl';
import type {
  ChainEntryInstance,
  ChainInstance,
  ChainInstanceId,
  ChainNodeEvidence,
  ChainNodeInstance,
  ChainRouteContext,
  ChainSelectionResolution,
  EvidenceState,
  NormalizedChain,
} from '@/types/chain-workspace';

const DUBBO_RPC = /^rpc:dubbo(?:\[([^\]]+)])?$/;
const HTTP_RPC = /^rpc:http(?::(?:get|post|put|delete|patch))?$/;
const DATABASE = /^db:(select|insert|update|delete)(?:\s+(.*))?$/;

function deepFreeze<T>(value: T, seen = new WeakSet<object>()): T {
  if ((typeof value !== 'object' && typeof value !== 'function') || value === null) {
    return value;
  }

  const objectValue = value as object;
  if (seen.has(objectValue)) return value;
  seen.add(objectValue);
  for (const key of Reflect.ownKeys(objectValue)) {
    deepFreeze(Reflect.get(objectValue, key), seen);
  }
  return Object.freeze(value);
}

function readonlyMapView<K, V>(source: Map<K, V>): ReadonlyMap<K, V> {
  const view: ReadonlyMap<K, V> = {
    get size() {
      return source.size;
    },
    entries: () => source.entries(),
    forEach(callback, thisArg) {
      source.forEach((value, key) => callback.call(thisArg, value, key, view));
    },
    get: (key) => source.get(key),
    has: (key) => source.has(key),
    keys: () => source.keys(),
    values: () => source.values(),
    [Symbol.iterator]: () => source[Symbol.iterator](),
  };
  return Object.freeze(view);
}

function available<T>(
  value: T,
  source: 'response' | 'route_context' | 'type_parser' | 'summary',
): EvidenceState<T> {
  return { status: 'available', value, source };
}

function unavailable<T>(
  reason: string,
  expectedSource?: 'response' | 'route_context' | 'type_parser' | 'summary',
): EvidenceState<T> {
  return { status: 'unavailable', reason, expectedSource };
}

function notApplicable<T>(): EvidenceState<T> {
  return { status: 'not_applicable' };
}

function parseDubboTarget(rawType: string): string | undefined {
  return DUBBO_RPC.exec(rawType)?.[1]?.trim() || undefined;
}

function evidenceForCall(node: CallNode, sourceProject?: string): ChainNodeEvidence {
  const rawType = String(node.type || '');
  const isDubboRpc = DUBBO_RPC.test(rawType);
  const dubboTarget = parseDubboTarget(rawType);
  const database = DATABASE.exec(rawType);
  const tableName = database?.[2]?.trim();
  const isHttpRpc = HTTP_RPC.test(rawType);
  const rpc = isDubboRpc
    ? available(
        { protocol: 'dubbo' as const, source: sourceProject, target: dubboTarget },
        'type_parser',
      )
    : isHttpRpc
      ? available({ protocol: 'http' as const, source: sourceProject }, 'type_parser')
      : notApplicable<{
          protocol: 'dubbo' | 'http';
          source?: string;
          target?: string;
        }>();
  const table = database
    ? tableName
      ? available({ operation: database[1], name: tableName }, 'type_parser')
      : unavailable<{ operation: string; name: string }>(
          '数据库调用未提供表名',
          'type_parser',
        )
    : notApplicable<{ operation: string; name: string }>();

  return {
    method: node.call
      ? available(
          { call: node.call, fullMethod: node.fullMethod, methodHash: node.methodHash },
          'response',
        )
      : unavailable('当前响应未提供方法签名', 'response'),
    file: node.file
      ? available(node.file, 'response')
      : unavailable('当前响应未提供文件位置', 'response'),
    project:
      sourceProject || dubboTarget
        ? available(
            { source: sourceProject, target: dubboTarget },
            dubboTarget ? 'type_parser' : 'route_context',
          )
        : unavailable('当前路由和链路类型均未提供项目信息', 'route_context'),
    rpc,
    table,
    sql: database
      ? unavailable('当前数据未提供 SQL 文本', 'response')
      : notApplicable<string>(),
    termination: unavailable('当前数据未提供循环或截断原因', 'response'),
  };
}

function evidenceForEntry(entry: EntryPoint, sourceProject?: string): ChainNodeEvidence {
  return {
    method: available(
      { call: entry.handler, methodHash: entry.methodHash },
      'response',
    ),
    file: entry.file
      ? available(entry.file, 'response')
      : unavailable('当前响应未提供入口文件', 'response'),
    project: sourceProject
      ? available({ source: sourceProject }, 'route_context')
      : unavailable('URL 未提供入口项目', 'route_context'),
    rpc: notApplicable(),
    table: notApplicable(),
    sql: notApplicable(),
    termination: unavailable('当前数据未提供循环或截断原因', 'response'),
  };
}

export function normalizeCallChain(
  doc: CallChainDoc,
  routeContext: ChainRouteContext = {},
): NormalizedChain {
  const snapshot = deepFreeze(structuredClone(doc));
  const mutableInstances = new Map<ChainInstanceId, ChainInstance>();
  const mutableByHash = new Map<string, ChainInstanceId[]>();
  const preorderIds: ChainInstanceId[] = ['entry'];

  const registerHash = (methodHash: string | undefined, instanceId: ChainInstanceId) => {
    if (!methodHash) return;
    const ids = mutableByHash.get(methodHash) ?? [];
    mutableByHash.set(methodHash, ids.concat(instanceId));
  };

  const visit = (
    node: CallNode,
    instanceId: ChainInstanceId,
    parentInstanceId: ChainInstanceId,
    depth: number,
    sourceProject: string | undefined,
    via: ChainNodeInstance['via'],
  ): ChainNodeInstance => {
    const targetProject = parseDubboTarget(String(node.type || ''));
    const childInstanceIds: ChainInstanceId[] = [];
    const instance: ChainNodeInstance = {
      kind: 'call',
      instanceId,
      parentInstanceId,
      childInstanceIds,
      depth,
      methodHash: node.methodHash,
      sourceProject,
      targetProject,
      via,
      node,
      evidence: evidenceForCall(node, sourceProject),
    };
    mutableInstances.set(instanceId, instance);
    preorderIds.push(instanceId);
    registerHash(node.methodHash, instanceId);

    const nextProject = targetProject ?? sourceProject;
    node.condition?.branches.forEach((branch, branchIndex) => {
      branch.children.forEach((child, childIndex) => {
        const childId = `${instanceId}.b${branchIndex}.c${childIndex}`;
        childInstanceIds.push(childId);
        visit(child, childId, instanceId, depth + 1, nextProject, {
          kind: 'condition',
          branchIndex,
          label: branch.label,
        });
      });
    });
    node.children?.forEach((child, childIndex) => {
      const childId = `${instanceId}.c${childIndex}`;
      childInstanceIds.push(childId);
      visit(child, childId, instanceId, depth + 1, nextProject, { kind: 'child' });
    });
    return deepFreeze(instance);
  };

  const roots = deepFreeze(
    snapshot.chain.map((node, rootIndex) => {
      const rootId = `r${rootIndex}`;
      visit(node, rootId, 'entry', 1, routeContext.project, { kind: 'child' });
      return rootId;
    }),
  );
  const entry = deepFreeze<ChainEntryInstance>({
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: roots,
    depth: 0,
    methodHash: snapshot.entry.methodHash,
    sourceProject: routeContext.project,
    entry: snapshot.entry,
    evidence: evidenceForEntry(snapshot.entry, routeContext.project),
  });
  mutableInstances.set('entry', entry);
  registerHash(snapshot.entry.methodHash, 'entry');

  for (const ids of mutableByHash.values()) deepFreeze(ids);

  return Object.freeze({
    entry,
    roots,
    instancesById: readonlyMapView(mutableInstances),
    preorderIds: deepFreeze(preorderIds),
    instancesByMethodHash: readonlyMapView(mutableByHash),
  });
}

export function resolveChainSelection(
  model: NormalizedChain,
  requestedInstanceId?: string | null,
  requestedMethodHash?: string | null,
): ChainSelectionResolution {
  if (!requestedInstanceId && !requestedMethodHash) {
    return { instanceId: 'entry', reason: 'default' };
  }

  if (requestedInstanceId) {
    const exact = model.instancesById.get(requestedInstanceId);
    if (exact && (!requestedMethodHash || exact.methodHash === requestedMethodHash)) {
      return { instanceId: requestedInstanceId, reason: 'exact' };
    }
  }

  if (requestedMethodHash) {
    const matches = model.instancesByMethodHash.get(requestedMethodHash) ?? [];
    if (matches.length === 1) {
      return { instanceId: matches[0], reason: 'hash_fallback' };
    }
    if (matches.length > 1) {
      return { instanceId: null, reason: 'ambiguous' };
    }
  }

  return { instanceId: null, reason: 'missing' };
}

type NodePatch = Partial<Pick<CallNode, 'desc' | 'funcDesc' | 'type'>>;
type EntryPatch = Partial<Pick<EntryPoint, 'description' | 'funcDesc'>>;

interface PatchResult {
  nodes: CallNode[];
  changed: boolean;
}

function applyNodePatch(node: CallNode, patch: NodePatch): CallNode {
  const changed =
    (patch.desc !== undefined && patch.desc !== node.desc) ||
    (patch.funcDesc !== undefined && patch.funcDesc !== node.funcDesc) ||
    (patch.type !== undefined && patch.type !== node.type);
  if (!changed) return node;

  return {
    ...node,
    ...(patch.desc !== undefined ? { desc: patch.desc } : {}),
    ...(patch.funcDesc !== undefined ? { funcDesc: patch.funcDesc } : {}),
    ...(patch.type !== undefined ? { type: patch.type } : {}),
  };
}

function patchNodeArray(
  nodes: CallNode[],
  idForIndex: (index: number) => string,
  targetId: string,
  patch: NodePatch,
): PatchResult {
  let changed = false;
  const nextNodes = nodes.map((node, index) => {
    const instanceId = idForIndex(index);
    if (instanceId === targetId) {
      const patched = applyNodePatch(node, patch);
      if (patched !== node) changed = true;
      return patched;
    }

    let condition = node.condition;
    let conditionChanged = false;
    if (node.condition) {
      const branches = node.condition.branches.map((branch, branchIndex) => {
        const result = patchNodeArray(
          branch.children,
          (childIndex) => `${instanceId}.b${branchIndex}.c${childIndex}`,
          targetId,
          patch,
        );
        if (!result.changed) return branch;
        conditionChanged = true;
        return { ...branch, children: result.nodes };
      });
      if (conditionChanged) condition = { ...node.condition, branches };
    }

    let children = node.children;
    let childrenChanged = false;
    if (node.children) {
      const result = patchNodeArray(
        node.children,
        (childIndex) => `${instanceId}.c${childIndex}`,
        targetId,
        patch,
      );
      children = result.nodes;
      childrenChanged = result.changed;
    }

    if (!conditionChanged && !childrenChanged) return node;
    changed = true;
    return {
      ...node,
      ...(conditionChanged ? { condition } : {}),
      ...(childrenChanged ? { children } : {}),
    };
  });

  return { nodes: changed ? nextNodes : nodes, changed };
}

export function patchNodeByInstanceId(
  doc: CallChainDoc,
  instanceId: string,
  patch: NodePatch,
): CallChainDoc {
  if (instanceId === 'entry') return doc;
  const result = patchNodeArray(doc.chain, (index) => `r${index}`, instanceId, patch);
  return result.changed ? { ...doc, chain: result.nodes } : doc;
}

export function patchEntry(doc: CallChainDoc, patch: EntryPatch): CallChainDoc {
  const changed =
    (patch.description !== undefined && patch.description !== doc.entry.description) ||
    (patch.funcDesc !== undefined && patch.funcDesc !== doc.entry.funcDesc);
  if (!changed) return doc;

  return {
    ...doc,
    entry: {
      ...doc.entry,
      ...(patch.description !== undefined ? { description: patch.description } : {}),
      ...(patch.funcDesc !== undefined ? { funcDesc: patch.funcDesc } : {}),
    },
  };
}
