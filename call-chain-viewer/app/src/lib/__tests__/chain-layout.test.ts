import { describe, expect, it } from 'vitest';
import { layoutChainGraph } from '@/lib/chain-layout';
import type {
  ChainEntryInstance,
  ChainInstance,
  ChainInstanceId,
  ChainNodeEvidence,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';

interface ModelRow {
  id: ChainInstanceId;
  parentId: ChainInstanceId | null;
  depth: number;
  project?: string;
  methodHash?: string;
}

const evidence: ChainNodeEvidence = {
  method: { status: 'unavailable', reason: 'fixture' },
  file: { status: 'unavailable', reason: 'fixture' },
  project: { status: 'unavailable', reason: 'fixture' },
  rpc: { status: 'not_applicable' },
  table: { status: 'not_applicable' },
  sql: { status: 'not_applicable' },
  termination: { status: 'unavailable', reason: 'fixture' },
};

function modelFromRows(rows: readonly ModelRow[]): NormalizedChain {
  const childrenByParent = new Map<ChainInstanceId, ChainInstanceId[]>();
  for (const row of rows) childrenByParent.set(row.id, []);
  for (const row of rows) {
    if (row.parentId) childrenByParent.get(row.parentId)?.push(row.id);
  }

  const instancesById = new Map<ChainInstanceId, ChainInstance>();
  const instancesByMethodHash = new Map<string, ChainInstanceId[]>();
  const entryRow = rows.find((row) => row.id === 'entry');
  if (!entryRow) throw new Error('fixture requires an entry row');

  const entry: ChainEntryInstance = {
    kind: 'entry',
    instanceId: 'entry',
    parentInstanceId: null,
    childInstanceIds: childrenByParent.get('entry') ?? [],
    depth: 0,
    sourceProject: entryRow.project,
    entry: {
      type: 'http:get',
      path: '/fixture',
      handler: 'FixtureController#run',
      file: 'FixtureController.java:10',
    },
    evidence,
  };
  instancesById.set('entry', entry);

  for (const row of rows) {
    if (row.id === 'entry' || !row.parentId) continue;
    const methodHash = row.methodHash ?? `hash-${row.id}`;
    const ids = instancesByMethodHash.get(methodHash) ?? [];
    ids.push(row.id);
    instancesByMethodHash.set(methodHash, ids);
    instancesById.set(row.id, {
      kind: 'call',
      instanceId: row.id,
      parentInstanceId: row.parentId,
      childInstanceIds: childrenByParent.get(row.id) ?? [],
      depth: row.depth,
      methodHash,
      sourceProject: row.project,
      via: { kind: 'child' },
      node: {
        call: `FixtureService#${row.id}`,
        type: 'internal',
        file: 'FixtureService.java:10',
        desc: row.id,
        methodHash,
      },
      evidence,
    });
  }

  return {
    entry,
    roots: entry.childInstanceIds,
    instancesById,
    preorderIds: rows.map((row) => row.id),
    instancesByMethodHash,
  };
}

function projectionFromRows(rows: readonly ModelRow[]): ChainProjection {
  const parentIds = new Set(
    rows.flatMap((row) => (row.parentId ? [row.parentId] : [])),
  );
  return {
    rows: rows.map((row) => ({
      instanceId: row.id,
      displayDepth: row.depth,
      displayParentInstanceId: row.parentId,
      expanded: true,
      hasChildren: parentIds.has(row.id),
      matched: false,
      dimmed: false,
    })),
    visibleIds: new Set(rows.map((row) => row.id)),
    matchedIds: new Set(),
    forcedExpandedIds: new Set(),
    hiddenCount: 0,
  };
}

const branchedRows: readonly ModelRow[] = [
  { id: 'entry', parentId: null, depth: 0, project: 'gateway' },
  { id: 'r0', parentId: 'entry', depth: 1, project: 'gateway' },
  { id: 'r0.a', parentId: 'r0', depth: 2, project: 'gateway' },
  { id: 'r0.a.0', parentId: 'r0.a', depth: 3, project: 'gateway' },
  { id: 'r0.a.1', parentId: 'r0.a', depth: 3, project: 'gateway' },
  { id: 'r0.a.2', parentId: 'r0.a', depth: 3, project: 'gateway' },
  { id: 'r0.b', parentId: 'r0', depth: 2, project: 'gateway' },
  { id: 'r0.c', parentId: 'r0', depth: 2, project: 'gateway' },
  { id: 'r0.c.0', parentId: 'r0.c', depth: 3, project: 'gateway' },
  { id: 'r0.c.1', parentId: 'r0.c', depth: 3, project: 'gateway' },
];

function branchedModel(): NormalizedChain {
  return modelFromRows(branchedRows);
}

function fullyExpandedProjection(): ChainProjection {
  return projectionFromRows(branchedRows);
}

function linearRows(callCount: number): ModelRow[] {
  const rows: ModelRow[] = [
    { id: 'entry', parentId: null, depth: 0, project: 'gateway' },
  ];
  for (let index = 0; index < callCount; index += 1) {
    rows.push({
      id: `r${index}`,
      parentId: index === 0 ? 'entry' : `r${index - 1}`,
      depth: index + 1,
      project: 'gateway',
    });
  }
  return rows;
}

function linearModel(callCount: number): NormalizedChain {
  return modelFromRows(linearRows(callCount));
}

function allRowsProjection(model: NormalizedChain): ChainProjection {
  return projectionFromRows(
    model.preorderIds.map((instanceId) => {
      const instance = model.instancesById.get(instanceId);
      if (!instance) throw new Error(`missing fixture instance ${instanceId}`);
      return {
        id: instanceId,
        parentId: instance.parentInstanceId,
        depth: instance.depth,
        project: instance.sourceProject,
      };
    }),
  );
}

const crossProjectRows: readonly ModelRow[] = [
  { id: 'entry', parentId: null, depth: 0, project: 'gateway' },
  { id: 'r0', parentId: 'entry', depth: 1, project: 'payment' },
  { id: 'r0.c0', parentId: 'r0', depth: 2, project: 'gateway' },
];

function crossProjectModel(): NormalizedChain {
  return modelFromRows(crossProjectRows);
}

function crossProjectProjection(): ChainProjection {
  return projectionFromRows(crossProjectRows);
}

function countMapLookups(
  model: NormalizedChain,
): { model: NormalizedChain; getLookupCount: () => number } {
  let lookupCount = 0;
  const instancesById = new Proxy(model.instancesById, {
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

  return {
    model: { ...model, instancesById },
    getLookupCount: () => lookupCount,
  };
}

describe('layoutChainGraph', () => {
  it('is deterministic and centers a parent over the arithmetic mean of its visible children', () => {
    const first = layoutChainGraph(branchedModel(), fullyExpandedProjection(), {
      maxNodes: 300,
      maxEdges: 600,
    });
    const second = layoutChainGraph(branchedModel(), fullyExpandedProjection(), {
      maxNodes: 300,
      maxEdges: 600,
    });

    expect(second).toEqual(first);
    expect(first.nodes.find((node) => node.id === 'entry')?.position.x).toBe(0);
    expect(first.nodes.find((node) => node.id === 'r0')?.position.x).toBe(260);
    const leafY = first.nodes
      .filter((node) => !first.nodes.some((candidate) => candidate.parentId === node.id))
      .map((node) => node.position.y);
    expect(leafY).toEqual([0, 88, 176, 264, 352, 440]);

    const childY = first.nodes
      .filter((node) => node.parentId === 'r0')
      .map((node) => node.position.y);
    const rootY = first.nodes.find((node) => node.id === 'r0')?.position.y;
    expect(rootY).toBe(childY.reduce((sum, value) => sum + value, 0) / childY.length);
    expect(rootY).not.toBe((Math.min(...childY) + Math.max(...childY)) / 2);
  });

  it('applies node and edge budgets before coordinates and reports omissions', () => {
    const model = linearModel(700);
    const result = layoutChainGraph(model, allRowsProjection(model), {
      maxNodes: 300,
      maxEdges: 600,
    });

    expect(result.nodes).toHaveLength(300);
    expect(result.edges.length).toBeLessThanOrEqual(600);
    expect(result.omittedNodeCount).toBe(401);
    expect(result.omittedEdgeCount).toBe(401);
    expect(result.nodes.at(-1)?.id).toBe(model.preorderIds[299]);
  });

  it('counts the edge budget in omissions when all nodes are retained', () => {
    const model = linearModel(3);
    const result = layoutChainGraph(model, allRowsProjection(model), {
      maxNodes: 4,
      maxEdges: 1,
    });

    expect(result.nodes).toHaveLength(4);
    expect(result.edges).toHaveLength(1);
    expect(result.omittedNodeCount).toBe(0);
    expect(result.omittedEdgeCount).toBe(2);
    expect(result.limited).toBe(true);
  });

  it('uses lifted display parents and never emits an edge to an omitted normalized parent', () => {
    const rows: readonly ModelRow[] = [
      { id: 'entry', parentId: null, depth: 0, project: 'gateway' },
      { id: 'r0', parentId: 'entry', depth: 1, project: 'gateway' },
      { id: 'r0.b0.c0', parentId: 'r0', depth: 2, project: 'gateway' },
      {
        id: 'r0.b0.c0.c0',
        parentId: 'r0.b0.c0',
        depth: 3,
        project: 'payment',
      },
    ];
    const model = modelFromRows(rows);
    const projection = projectionFromRows([
      rows[0],
      rows[1],
      { ...rows[3], parentId: 'r0', depth: 2 },
    ]);
    const result = layoutChainGraph(model, projection);

    expect(result.edges).toContainEqual(
      expect.objectContaining({ source: 'r0', target: 'r0.b0.c0.c0' }),
    );
    expect(
      result.edges.some(
        (edge) => edge.source === 'r0.b0.c0' || edge.target === 'r0.b0.c0',
      ),
    ).toBe(false);
    expect(result.nodes.find((node) => node.id === 'r0.b0.c0.c0')).toMatchObject({
      parentId: 'r0',
      position: { x: 520 },
    });
  });

  it('keeps node positions independent from the edge budget', () => {
    const withoutEdges = layoutChainGraph(
      branchedModel(),
      fullyExpandedProjection(),
      { maxNodes: 300, maxEdges: 0 },
    );
    const withEdges = layoutChainGraph(
      branchedModel(),
      fullyExpandedProjection(),
      { maxNodes: 300, maxEdges: 600 },
    );

    expect(withoutEdges.edges).toEqual([]);
    expect(withoutEdges.nodes).toEqual(withEdges.nodes);
  });

  it('creates separate stable lane segments for non-contiguous project runs', () => {
    const result = layoutChainGraph(crossProjectModel(), crossProjectProjection(), {
      maxNodes: 300,
      maxEdges: 600,
    });

    expect(result.lanes.map((lane) => [lane.project, lane.segmentIndex])).toEqual([
      ['gateway', 0],
      ['payment', 0],
      ['gateway', 1],
    ]);
    for (const lane of result.lanes) {
      const laneNodes = result.nodes.filter(
        (node) => node.project === lane.project && node.position.x >= lane.minX,
      );
      expect(laneNodes.length).toBeGreaterThan(0);
      expect(lane.maxX - lane.minX).toBe(96);
      expect(lane.maxY - lane.minY).toBe(96);
    }
  });

  it('trims project names, falls back for blank values, and keeps fallback runs contiguous', () => {
    const rows: readonly ModelRow[] = [
      { id: 'entry', parentId: null, depth: 0, project: ' gateway ' },
      { id: 'r0', parentId: 'entry', depth: 1, project: '   ' },
      { id: 'r1', parentId: 'r0', depth: 2 },
    ];
    const result = layoutChainGraph(modelFromRows(rows), projectionFromRows(rows));

    expect(result.nodes.map((node) => node.project)).toEqual([
      'gateway',
      '未提供项目',
      '未提供项目',
    ]);
    expect(result.lanes.map((lane) => [lane.id, lane.project, lane.segmentIndex])).toEqual([
      ['gateway:0', 'gateway', 0],
      ['未提供项目:0', '未提供项目', 0],
    ]);
  });

  it('builds stable collision-free edge IDs from occurrence endpoints', () => {
    const rows: readonly ModelRow[] = [
      { id: 'entry', parentId: null, depth: 0, project: 'gateway' },
      {
        id: 'r0',
        parentId: 'entry',
        depth: 1,
        project: 'gateway',
        methodHash: 'same-hash',
      },
      {
        id: 'r1',
        parentId: 'entry',
        depth: 1,
        project: 'gateway',
        methodHash: 'same-hash',
      },
    ];
    const first = layoutChainGraph(modelFromRows(rows), projectionFromRows(rows));
    const second = layoutChainGraph(modelFromRows(rows), projectionFromRows(rows));

    expect(new Set(first.edges.map((edge) => edge.id)).size).toBe(2);
    expect(first.edges.map((edge) => edge.id)).toEqual(
      second.edges.map((edge) => edge.id),
    );
    expect(first.edges.map((edge) => edge.id)).toEqual([
      'edge:entry->r0',
      'edge:entry->r1',
    ]);
    expect(first.edges.map((edge) => [edge.source, edge.target])).toEqual([
      ['entry', 'r0'],
      ['entry', 'r1'],
    ]);
  });

  it('lays out a 10k-deep chain iteratively with linear model lookups', () => {
    const baseModel = linearModel(10_000);
    const { model, getLookupCount } = countMapLookups(baseModel);
    const result = layoutChainGraph(model, allRowsProjection(baseModel), {
      maxNodes: 10_001,
      maxEdges: 10_000,
    });

    expect(result.nodes).toHaveLength(10_001);
    expect(result.edges).toHaveLength(10_000);
    expect(result.nodes.at(-1)?.position).toEqual({ x: 2_600_000, y: 0 });
    expect(getLookupCount()).toBeLessThanOrEqual(10_001);
  });

  it('handles zero, negative, and non-finite budgets without retaining candidates', () => {
    const model = linearModel(2);
    const projection = allRowsProjection(model);
    const zero = layoutChainGraph(model, projection, { maxNodes: 0, maxEdges: 0 });
    const invalid = layoutChainGraph(model, projection, {
      maxNodes: Number.NaN,
      maxEdges: Number.POSITIVE_INFINITY,
    });
    const negative = layoutChainGraph(model, projection, {
      maxNodes: -10,
      maxEdges: -20,
    });

    for (const result of [zero, invalid, negative]) {
      expect(result.nodes).toEqual([]);
      expect(result.edges).toEqual([]);
      expect(result.lanes).toEqual([]);
      expect(result.omittedNodeCount).toBe(3);
      expect(result.omittedEdgeCount).toBe(2);
      expect(result.limited).toBe(true);
    }
  });
});
