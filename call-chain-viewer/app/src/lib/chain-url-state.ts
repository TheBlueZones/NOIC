export type ChainView = 'tree' | 'topology' | 'pseudocode';
export type ChainSplitView = 'pseudocode-tree' | 'pseudocode-topology';
export type ChainPanel = 'yaml';
export type ChainEvidenceMode = 'pinned';

export interface ChainUrlState {
  view?: ChainView;
  split?: ChainSplitView;
  query: string;
  node?: string;
  nodeHash?: string;
  panel?: ChainPanel;
  evidence?: ChainEvidenceMode;
}

export type ChainUrlPatch = Partial<
  Record<'view' | 'split' | 'q' | 'node' | 'nodeHash' | 'panel' | 'evidence', string | null>
>;

const VIEWS = new Set<ChainView>(['tree', 'topology', 'pseudocode']);
const SPLITS = new Set<ChainSplitView>(['pseudocode-tree', 'pseudocode-topology']);
const PANELS = new Set<ChainPanel>(['yaml']);
const EVIDENCE_MODES = new Set<ChainEvidenceMode>(['pinned']);

function optionalValue(params: URLSearchParams, key: string): string | undefined {
  const value = params.get(key)?.trim();
  return value ? value : undefined;
}

export function parseChainUrlState(params: URLSearchParams): ChainUrlState {
  const view = optionalValue(params, 'view');
  const split = optionalValue(params, 'split');
  const panel = optionalValue(params, 'panel');
  const evidence = optionalValue(params, 'evidence');
  return {
    view: view && VIEWS.has(view as ChainView) ? view as ChainView : undefined,
    split: split && SPLITS.has(split as ChainSplitView) ? split as ChainSplitView : undefined,
    query: params.get('q')?.trim() ?? '',
    node: optionalValue(params, 'node'),
    nodeHash: optionalValue(params, 'nodeHash'),
    panel: panel && PANELS.has(panel as ChainPanel) ? panel as ChainPanel : undefined,
    evidence: evidence && EVIDENCE_MODES.has(evidence as ChainEvidenceMode)
      ? evidence as ChainEvidenceMode
      : undefined,
  };
}

type ChainSearchParam = 'view' | 'split' | 'q' | 'node' | 'nodeHash' | 'panel' | 'evidence';

export function updateChainSearchParams(
  current: URLSearchParams,
  patch: ChainUrlPatch,
): URLSearchParams {
  const next = new URLSearchParams(current.toString());
  for (const key of Object.keys(patch) as ChainSearchParam[]) {
    const value = patch[key];
    const normalized = typeof value === 'string' ? value.trim() : '';
    if (!normalized) next.delete(key);
    else next.set(key, normalized);
  }
  return next;
}
