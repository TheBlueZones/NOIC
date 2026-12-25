import { describe, expect, it } from 'vitest';
import { deriveChainProjection, searchChainInstances } from '@/lib/chain-projection';
import { normalizeCallChain } from '@/lib/chain-model';
import type { CallChainDoc, CallNode } from '@/types/dsl';
import type {
  ChainEntryInstance,
  ChainInstance,
  ChainInstanceId,
  ChainNodeEvidence,
  NormalizedChain,
} from '@/types/chain-workspace';

const node = (call: string, type: CallNode['type'], methodHash: string): CallNode => ({
  call,
  type,
  methodHash,
  file: `${call.split('#')[0]}.java:10`,
  desc: call,
});

function fixtureEvidence(): ChainNodeEvidence {
  return {
    method: {
      status: 'available',
      value: { call: 'MatchService#run' },
      source: 'response',
    },
    file: { status: 'available', value: 'MatchService.java:10', source: 'response' },
    project: {
      status: 'available',
      value: { source: 'gateway' },
      source: 'route_context',
    },
    rpc: { status: 'not_applicable' },
    table: { status: 'not_applicable' },
    sql: { status: 'not_applicable' },
    termination: { status: 'unavailable', reason: 'fixture' },
  };
}

function countMapLookups(
  instances: Map<ChainInstanceId, ChainInstance>,
): {
  instancesById: ReadonlyMap<ChainInstanceId, ChainInstance>;
  getLookupCount: () => number;
} {
  let lookupCount = 0;
  const instancesById = new Proxy(instances, {
    get(target, property) {
      if (property === 'get') {
        return (instanceId: ChainInstanceId) => {
          lookupCount += 1;
          return target.get(instanceId);
        };
      }
      const value: unknown = Reflect.get(target, property, target);
      return typeof value === 'function' ? value.bind(target) : value;
    },
  }) as ReadonlyMap<ChainInstanceId, ChainInstance>;

  return { instancesById, getLookupCount: () => lookupCount };
}

function fixture() {
  const root = node('OrderService#create', 'internal', 'root');
  const rpc = node(
    'PaymentFacade#pay',
    'rpc:dubbo[payment]' as CallNode['type'],
    'rpc',
  );
  rpc.children = [
    node(
      'PaymentMapper#insert',
      'db:insert t_payment' as CallNode['type'],
      'db',
    ),
  ];
  root.condition = {
    type: 'if',
    expression: 'paid',
    branches: [{ label: '已支付', children: [rpc] }],
  };
  root.children = [node('AuditService#record', 'internal', 'audit')];
  const doc: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/orders',
      handler: 'OrderController#create',
      file: 'OrderController.java',
    },
    chain: [root],
  };
  return normalizeCallChain(doc, { project: 'gateway' });
}

function linearCountingFixture(callCount: number): {
  model: NormalizedChain;
  getLookupCount: () => number;
} {
  const instances = new Map<ChainInstanceId, ChainInstance>();
  const preorderIds: ChainInstanceId[] = ['entry'];
  const evidence = fixtureEvidence();
  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: callCount > 0 ? ['r0'] : [],
    depth: 0,
    sourceProject: 'gateway',
    entry: {
      type: 'http:get',
      path: '/linear',
      handler: 'LinearController#run',
      file: 'LinearController.java:10',
    },
    evidence,
  };
  instances.set('entry', entry);

  for (let index = 0; index < callCount; index += 1) {
    const instanceId = `r${index}`;
    const nextInstanceId = index + 1 < callCount ? `r${index + 1}` : undefined;
    preorderIds.push(instanceId);
    instances.set(instanceId, {
      kind: 'call',
      instanceId,
      parentInstanceId: index === 0 ? 'entry' : `r${index - 1}`,
      childInstanceIds: nextInstanceId ? [nextInstanceId] : [],
      depth: index + 1,
      methodHash: `hash-${index}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `MatchService#run${index}`,
        type: 'internal',
        file: `MatchService.java:${index + 1}`,
        desc: `match ${index}`,
        methodHash: `hash-${index}`,
      },
      evidence,
    });
  }

  const { instancesById, getLookupCount } = countMapLookups(instances);

  return {
    model: {
      entry,
      roots: callCount > 0 ? ['r0'] : [],
      instancesById,
      preorderIds,
      instancesByMethodHash: new Map(),
    },
    getLookupCount,
  };
}

function combCountingFixture(spineCount: number): {
  model: NormalizedChain;
  getLookupCount: () => number;
} {
  const instances = new Map<ChainInstanceId, ChainInstance>();
  const preorderIds: ChainInstanceId[] = ['entry'];
  const evidence = fixtureEvidence();
  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: spineCount > 0 ? ['s0'] : [],
    depth: 0,
    sourceProject: 'gateway',
    entry: {
      type: 'http:get',
      path: '/comb',
      handler: 'CombController#run',
      file: 'CombController.java:10',
    },
    evidence,
  };
  instances.set('entry', entry);

  for (let index = 0; index < spineCount; index += 1) {
    const spineId = `s${index}`;
    const leafId = `${spineId}.db`;
    const nextSpineId = index + 1 < spineCount ? `s${index + 1}` : undefined;
    preorderIds.push(spineId, leafId);
    instances.set(spineId, {
      kind: 'call',
      instanceId: spineId,
      parentInstanceId: index === 0 ? 'entry' : `s${index - 1}`,
      childInstanceIds: nextSpineId ? [leafId, nextSpineId] : [leafId],
      depth: index + 1,
      methodHash: `spine-${index}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `InternalService#step${index}`,
        type: 'internal',
        file: `InternalService.java:${index + 1}`,
        desc: `internal ${index}`,
        methodHash: `spine-${index}`,
      },
      evidence,
    });
    instances.set(leafId, {
      kind: 'call',
      instanceId: leafId,
      parentInstanceId: spineId,
      childInstanceIds: [],
      depth: index + 2,
      methodHash: `db-${index}`,
      sourceProject: 'gateway',
      via: { kind: 'child' },
      node: {
        call: `OrderMapper#insert${index}`,
        type: 'db:insert',
        file: `OrderMapper.java:${index + 1}`,
        desc: `insert ${index}`,
        methodHash: `db-${index}`,
      },
      evidence,
    });
  }

  const { instancesById, getLookupCount } = countMapLookups(instances);
  return {
    model: {
      entry,
      roots: spineCount > 0 ? ['s0'] : [],
      instancesById,
      preorderIds,
      instancesByMethodHash: new Map(),
    },
    getLookupCount,
  };
}

describe('chain projection', () => {
  it('searches condition branches and returns stable instance IDs', () => {
    expect(searchChainInstances(fixture(), 'paymentmapper')).toEqual([
      'r0.b0.c0.c0',
    ]);
  });

  it('forces matching ancestors open but keeps unrelated collapsed branches hidden', () => {
    const result = deriveChainProjection(fixture(), {
      expandedIds: new Set(['entry']),
      query: 'paymentmapper',
      includeTags: new Set(),
      excludeTags: new Set(),
      keyNodeOnly: false,
      keyNodeTags: new Set(),
    });

    expect(result.rows.map((row) => row.instanceId)).toEqual([
      'entry',
      'r0',
      'r0.b0.c0',
      'r0.b0.c0.c0',
    ]);
    expect(result.forcedExpandedIds).toEqual(
      new Set(['entry', 'r0', 'r0.b0.c0']),
    );
    expect(result.matchedIds).toEqual(new Set(['r0.b0.c0.c0']));
  });

  it('keeps ancestors dimmed and removes an explicitly excluded subtree', () => {
    const included = deriveChainProjection(fixture(), {
      expandedIds: new Set(['entry', 'r0', 'r0.b0.c0']),
      query: '',
      includeTags: new Set(['db:insert']),
      excludeTags: new Set(),
      keyNodeOnly: false,
      keyNodeTags: new Set(),
    });

    expect(
      included.rows.map((row) => [row.instanceId, row.dimmed]),
    ).toEqual([
      ['entry', true],
      ['r0', true],
      ['r0.b0.c0', true],
      ['r0.b0.c0.c0', false],
    ]);

    const excluded = deriveChainProjection(fixture(), {
      expandedIds: new Set(['entry', 'r0', 'r0.b0.c0']),
      query: '',
      includeTags: new Set(['db:insert']),
      excludeTags: new Set(['rpc:dubbo']),
      keyNodeOnly: false,
      keyNodeTags: new Set(),
    });

    expect(excluded.rows.map((row) => row.instanceId)).toEqual(['entry']);
    expect(excluded.hiddenCount).toBe(4);
  });

  it('lifts key nodes without cloning or changing occurrence identity', () => {
    const model = fixture();
    const databaseInstance = model.instancesById.get('r0.b0.c0.c0');
    const result = deriveChainProjection(model, {
      expandedIds: new Set(['entry', 'r0', 'r0.b0.c0']),
      query: '',
      includeTags: new Set(),
      excludeTags: new Set(),
      keyNodeOnly: true,
      keyNodeTags: new Set(['db:insert']),
    });

    expect(
      result.rows.map((row) => [
        row.instanceId,
        row.displayDepth,
        row.displayParentInstanceId,
      ]),
    ).toEqual([
      ['entry', 0, null],
      ['r0', 1, 'entry'],
      ['r0.b0.c0.c0', 2, 'r0'],
    ]);
    expect(model.instancesById.get('r0.b0.c0.c0')).toBe(databaseInstance);
  });

  it('retains an included descendant in key-node mode even when its tag is not key', () => {
    const result = deriveChainProjection(fixture(), {
      expandedIds: new Set(['entry', 'r0']),
      query: '',
      includeTags: new Set(['rpc:dubbo']),
      excludeTags: new Set(),
      keyNodeOnly: true,
      keyNodeTags: new Set(['db:insert']),
    });

    expect(
      result.rows.map((row) => [
        row.instanceId,
        row.displayDepth,
        row.displayParentInstanceId,
      ]),
    ).toEqual([
      ['entry', 0, null],
      ['r0', 1, 'entry'],
      ['r0.b0.c0', 2, 'r0'],
    ]);
    expect(result.matchedIds).toEqual(new Set());
  });

  it('keeps all-match deep-chain projection within a linear lookup budget', () => {
    const callCount = 8_000;
    const { model, getLookupCount } = linearCountingFixture(callCount);

    const result = deriveChainProjection(model, {
      expandedIds: new Set(),
      query: 'match',
      includeTags: new Set(),
      excludeTags: new Set(),
      keyNodeOnly: false,
      keyNodeTags: new Set(),
    });

    expect(result.rows).toHaveLength(callCount + 1);
    expect(result.matchedIds.size).toBe(callCount);
    expect(result.forcedExpandedIds.size).toBe(callCount);
    expect(getLookupCount()).toBeLessThanOrEqual((callCount + 1) * 12);
  }, 30_000);

  it('lifts comb-shaped key nodes within a linear lookup budget', () => {
    const spineCount = 4_000;
    const totalInstanceCount = spineCount * 2 + 1;
    const { model, getLookupCount } = combCountingFixture(spineCount);

    const result = deriveChainProjection(model, {
      expandedIds: new Set(['entry', 's0']),
      query: '',
      includeTags: new Set(),
      excludeTags: new Set(),
      keyNodeOnly: true,
      keyNodeTags: new Set(['db:insert']),
    });

    expect(result.rows).toHaveLength(spineCount + 2);
    expect(result.rows.at(-1)).toMatchObject({
      instanceId: `s${spineCount - 1}.db`,
      displayDepth: 2,
      displayParentInstanceId: 's0',
    });
    expect(result.hiddenCount).toBe(spineCount - 1);
    expect(getLookupCount()).toBeLessThanOrEqual(totalInstanceCount * 10);
  }, 30_000);
});
