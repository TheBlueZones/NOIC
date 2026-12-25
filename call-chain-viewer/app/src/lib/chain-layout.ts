import type {
  ChainInstanceId,
  ChainLaneSegment,
  ChainLayoutEdge,
  ChainLayoutNode,
  ChainLayoutResult,
  ChainProjection,
  ChainProjectionRow,
  NormalizedChain,
} from '@/types/chain-workspace';

const HORIZONTAL_GAP = 260;
const LEAF_SLOT_GAP = 88;
const LANE_PADDING = 48;
const UNKNOWN_PROJECT = '未提供项目';

export const DEFAULT_TOPOLOGY_BUDGET = {
  maxNodes: 300,
  maxEdges: 600,
} as const;

interface CandidateEdge {
  source: ChainInstanceId;
  target: ChainInstanceId;
  branchLabel?: string;
}

interface LaneAccumulator {
  project: string;
  segmentIndex: number;
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
}

function normalizeBudget(value: number): number {
  return Number.isFinite(value) ? Math.max(0, Math.floor(value)) : 0;
}

function edgeId(source: ChainInstanceId, target: ChainInstanceId): string {
  return `edge:${source}->${target}`;
}

function projectFor(model: NormalizedChain, instanceId: ChainInstanceId): string {
  return model.instancesById.get(instanceId)?.sourceProject?.trim() || UNKNOWN_PROJECT;
}

function retainedParentId(
  row: ChainProjectionRow,
  retainedIds: ReadonlySet<ChainInstanceId>,
): ChainInstanceId | null {
  const parentId = row.displayParentInstanceId;
  return parentId && retainedIds.has(parentId) ? parentId : null;
}

function buildLanes(nodes: readonly ChainLayoutNode[]): ChainLaneSegment[] {
  if (nodes.length === 0) return [];

  const nextSegmentByProject = new Map<string, number>();
  const accumulators: LaneAccumulator[] = [];
  let current: LaneAccumulator | undefined;

  for (const node of nodes) {
    if (!current || current.project !== node.project) {
      const segmentIndex = nextSegmentByProject.get(node.project) ?? 0;
      nextSegmentByProject.set(node.project, segmentIndex + 1);
      current = {
        project: node.project,
        segmentIndex,
        minX: node.position.x,
        maxX: node.position.x,
        minY: node.position.y,
        maxY: node.position.y,
      };
      accumulators.push(current);
      continue;
    }

    current.minX = Math.min(current.minX, node.position.x);
    current.maxX = Math.max(current.maxX, node.position.x);
    current.minY = Math.min(current.minY, node.position.y);
    current.maxY = Math.max(current.maxY, node.position.y);
  }

  return accumulators.map((lane) => ({
    id: `${lane.project}:${lane.segmentIndex}`,
    project: lane.project,
    segmentIndex: lane.segmentIndex,
    minX: lane.minX - LANE_PADDING,
    maxX: lane.maxX + LANE_PADDING,
    minY: lane.minY - LANE_PADDING,
    maxY: lane.maxY + LANE_PADDING,
  }));
}

export function layoutChainGraph(
  model: NormalizedChain,
  projection: ChainProjection,
  budget: { maxNodes: number; maxEdges: number } = DEFAULT_TOPOLOGY_BUDGET,
): ChainLayoutResult {
  const maxNodes = normalizeBudget(budget.maxNodes);
  const maxEdges = normalizeBudget(budget.maxEdges);
  const candidateRows = projection.rows;
  const candidateIds: ChainInstanceId[] = [];
  const rowById = new Map<ChainInstanceId, ChainProjectionRow>();
  const candidateEdges: CandidateEdge[] = [];

  for (const row of candidateRows) {
    candidateIds.push(row.instanceId);
    rowById.set(row.instanceId, row);
    if (row.displayParentInstanceId) {
      candidateEdges.push({
        source: row.displayParentInstanceId,
        target: row.instanceId,
        branchLabel: row.branchLabel,
      });
    }
  }

  const retainedIdsInOrder = candidateIds.slice(0, maxNodes);
  const retainedRows: ChainProjectionRow[] = [];
  for (const instanceId of retainedIdsInOrder) {
    const row = rowById.get(instanceId);
    if (row) retainedRows.push(row);
  }
  const retainedIds = new Set(retainedIdsInOrder);
  const endpointRetainedEdges = candidateEdges.filter(
    (edge) => retainedIds.has(edge.source) && retainedIds.has(edge.target),
  );
  const retainedEdges = endpointRetainedEdges.slice(0, maxEdges);

  const childrenByParent = new Map<ChainInstanceId, ChainInstanceId[]>();
  for (const row of retainedRows) childrenByParent.set(row.instanceId, []);
  for (const edge of endpointRetainedEdges) {
    childrenByParent.get(edge.source)?.push(edge.target);
  }

  const yById = new Map<ChainInstanceId, number>();
  let nextLeafSlot = 0;
  for (const row of retainedRows) {
    if ((childrenByParent.get(row.instanceId)?.length ?? 0) === 0) {
      yById.set(row.instanceId, nextLeafSlot * LEAF_SLOT_GAP);
      nextLeafSlot += 1;
    }
  }

  for (let index = retainedRows.length - 1; index >= 0; index -= 1) {
    const row = retainedRows[index];
    if (yById.has(row.instanceId)) continue;

    const childIds = childrenByParent.get(row.instanceId) ?? [];
    let sum = 0;
    let positionedChildren = 0;
    for (const childId of childIds) {
      const childY = yById.get(childId);
      if (childY === undefined) continue;
      sum += childY;
      positionedChildren += 1;
    }

    if (positionedChildren > 0) {
      yById.set(row.instanceId, sum / positionedChildren);
    } else {
      yById.set(row.instanceId, nextLeafSlot * LEAF_SLOT_GAP);
      nextLeafSlot += 1;
    }
  }

  const nodes: ChainLayoutNode[] = retainedRows.map((row) => ({
    id: row.instanceId,
    parentId: retainedParentId(row, retainedIds),
    project: projectFor(model, row.instanceId),
    position: {
      x: row.displayDepth * HORIZONTAL_GAP,
      y: yById.get(row.instanceId) ?? 0,
    },
  }));
  const edges: ChainLayoutEdge[] = retainedEdges.map((edge) => ({
    id: edgeId(edge.source, edge.target),
    source: edge.source,
    target: edge.target,
    ...(edge.branchLabel !== undefined ? { branchLabel: edge.branchLabel } : {}),
  }));
  const omittedNodeCount = candidateRows.length - nodes.length;
  const omittedEdgeCount = candidateEdges.length - edges.length;

  return {
    nodes,
    edges,
    lanes: buildLanes(nodes),
    omittedNodeCount,
    omittedEdgeCount,
    limited: omittedNodeCount > 0 || omittedEdgeCount > 0,
  };
}
