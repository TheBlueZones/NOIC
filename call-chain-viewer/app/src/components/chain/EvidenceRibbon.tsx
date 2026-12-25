'use client';

import type { EvidenceInspectorTab } from '@/components/workbench/EvidenceInspector';
import type {
  ChainNodeEvidence,
  NormalizedChain,
} from '@/types/chain-workspace';

export interface EvidenceRibbonProps {
  model: NormalizedChain;
  summary?: string;
  onOpenInspector: (tab: EvidenceInspectorTab) => void;
}

const EVIDENCE_KEYS = [
  'method',
  'file',
  'project',
  'rpc',
  'table',
  'sql',
  'termination',
] as const satisfies readonly (keyof ChainNodeEvidence)[];

function ribbonCounts(model: NormalizedChain) {
  let rpc = 0;
  let table = 0;
  const unavailableCategories = new Set<keyof ChainNodeEvidence>();

  for (const instanceId of model.preorderIds) {
    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;
    if (instance.evidence.rpc.status === 'available') rpc += 1;
    if (instance.evidence.table.status === 'available') table += 1;
    for (const key of EVIDENCE_KEYS) {
      if (instance.evidence[key].status === 'unavailable')
        unavailableCategories.add(key);
    }
  }

  return {
    methods: model.preorderIds.length,
    rpc,
    table,
    gaps: unavailableCategories.size,
  };
}

export function EvidenceRibbon({
  model,
  summary,
  onOpenInspector,
}: EvidenceRibbonProps) {
  const counts = ribbonCounts(model);
  const items: readonly {
    label: string;
    tab: EvidenceInspectorTab;
    tone: 'neutral' | 'evidence' | 'risk';
  }[] = [
    { label: `方法 ${counts.methods}`, tab: 'evidence', tone: 'neutral' },
    { label: `RPC ${counts.rpc}`, tab: 'evidence', tone: 'evidence' },
    { label: `表 ${counts.table}`, tab: 'evidence', tone: 'evidence' },
    { label: `缺口 ${counts.gaps}`, tab: 'evidence', tone: 'risk' },
    {
      label: `摘要 ${summary?.trim() ? '已生成' : '未生成'}`,
      tab: 'summary',
      tone: summary?.trim() ? 'evidence' : 'neutral',
    },
  ];

  return (
    <div role="group" aria-label="证据概览" className="evidence-ribbon">
      <span className="evidence-ribbon__label">链路概览</span>
      <div className="evidence-ribbon__metrics">
        {items.map((item) => (
          <button
            key={item.label}
            type="button"
            data-tone={item.tone}
            onClick={() => onOpenInspector(item.tab)}
            className="evidence-ribbon__metric"
          >
            {item.label}
          </button>
        ))}
      </div>
    </div>
  );
}
