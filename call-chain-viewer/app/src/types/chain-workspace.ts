import type { CallNode, EntryPoint } from '@/types/dsl';

export type ChainInstanceId = string;
export type EvidenceSource = 'response' | 'route_context' | 'type_parser' | 'summary';

export type EvidenceState<T> =
  | { status: 'available'; value: T; source: EvidenceSource }
  | { status: 'unavailable'; reason: string; expectedSource?: EvidenceSource }
  | { status: 'not_applicable' };

export interface ChainNodeEvidence {
  method: EvidenceState<{ call: string; fullMethod?: string; methodHash?: string }>;
  file: EvidenceState<string>;
  project: EvidenceState<{ source?: string; target?: string }>;
  rpc: EvidenceState<{ protocol: 'dubbo' | 'http'; source?: string; target?: string }>;
  table: EvidenceState<{ operation: string; name: string }>;
  sql: EvidenceState<string>;
  termination: EvidenceState<'cycle' | 'truncated'>;
}

export interface ChainEntryInstance {
  kind: 'entry';
  instanceId: 'entry';
  parentInstanceId: null;
  childInstanceIds: readonly ChainInstanceId[];
  depth: 0;
  methodHash?: string;
  sourceProject?: string;
  entry: EntryPoint;
  evidence: ChainNodeEvidence;
}

export interface ChainNodeInstance {
  kind: 'call';
  instanceId: ChainInstanceId;
  parentInstanceId: ChainInstanceId;
  childInstanceIds: readonly ChainInstanceId[];
  depth: number;
  methodHash?: string;
  sourceProject?: string;
  targetProject?: string;
  via:
    | { kind: 'child' }
    | { kind: 'condition'; branchIndex: number; label: string };
  node: CallNode;
  evidence: ChainNodeEvidence;
}

export type ChainInstance = ChainEntryInstance | ChainNodeInstance;

export interface NormalizedChain {
  entry: ChainEntryInstance;
  roots: readonly ChainInstanceId[];
  instancesById: ReadonlyMap<ChainInstanceId, ChainInstance>;
  preorderIds: readonly ChainInstanceId[];
  instancesByMethodHash: ReadonlyMap<string, readonly ChainInstanceId[]>;
}

export interface ChainProjectionRow {
  instanceId: ChainInstanceId;
  displayDepth: number;
  displayParentInstanceId: ChainInstanceId | null;
  expanded: boolean;
  hasChildren: boolean;
  matched: boolean;
  dimmed: boolean;
  branchLabel?: string;
}

export interface ChainProjection {
  rows: ChainProjectionRow[];
  visibleIds: ReadonlySet<ChainInstanceId>;
  matchedIds: ReadonlySet<ChainInstanceId>;
  forcedExpandedIds: ReadonlySet<ChainInstanceId>;
  hiddenCount: number;
}

export interface ChainProjectionOptions {
  expandedIds: ReadonlySet<ChainInstanceId>;
  query: string;
  includeTags: ReadonlySet<string>;
  excludeTags: ReadonlySet<string>;
  keyNodeOnly: boolean;
  keyNodeTags: ReadonlySet<string>;
}

export interface ChainRouteContext {
  project?: string;
  uri?: string;
}

export type SelectionResolutionReason =
  | 'default'
  | 'exact'
  | 'hash_fallback'
  | 'missing'
  | 'ambiguous';

export interface ChainSelectionResolution {
  instanceId: ChainInstanceId | null;
  reason: SelectionResolutionReason;
}

export interface ChainLayoutNode {
  id: ChainInstanceId;
  parentId: ChainInstanceId | null;
  project: string;
  position: { x: number; y: number };
}

export interface ChainLayoutEdge {
  id: string;
  source: ChainInstanceId;
  target: ChainInstanceId;
  branchLabel?: string;
}

export interface ChainLaneSegment {
  id: string;
  project: string;
  segmentIndex: number;
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
}

export interface ChainLayoutResult {
  nodes: ChainLayoutNode[];
  edges: ChainLayoutEdge[];
  lanes: ChainLaneSegment[];
  omittedNodeCount: number;
  omittedEdgeCount: number;
  limited: boolean;
}
