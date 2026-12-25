'use client';

import { useId, useMemo, useState, type ReactNode } from 'react';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import { EvidenceInspector, type EvidenceInspectorTab } from '@/components/workbench/EvidenceInspector';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { EmptyState } from '@/components/ui/EmptyState';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';
import { Panel } from '@/components/ui/Panel';
import { StatusBadge } from '@/components/ui/StatusBadge';
import type {
  CrossProjectEntryItem,
  EntryItem,
  ImpactData,
  SelectedImpactEvidence,
} from '@/types/impact-workspace';

type ImpactEntryType = 'http' | 'dubbo' | 'job';

const ENTRY_TYPES: readonly { key: ImpactEntryType; label: string }[] = [
  { key: 'http', label: 'HTTP' },
  { key: 'dubbo', label: 'Dubbo' },
  { key: 'job', label: 'Job' },
];

const DEFAULT_ACTIVE_TYPES = new Set<ImpactEntryType>(ENTRY_TYPES.map(({ key }) => key));
const DEPTH_OPTIONS = Array.from({ length: 30 }, (_, index) => index + 1);

export interface ImpactWorkspaceProps {
  data: ImpactData | null;
  loading: boolean;
  error: string | null;
  projectControls?: ReactNode;
  methodSearch?: ReactNode;
  activeTypes?: ReadonlySet<ImpactEntryType>;
  onToggleType?: (type: ImpactEntryType) => void;
  maxDepth: number;
  onMaxDepthChange: (depth: number) => void;
  onRetry: () => void;
}

export function impactEntryKey(
  entry: EntryItem,
  category: SelectedImpactEvidence['category'],
  index: number,
) {
  return `${category}:${entry.project ?? 'unknown'}:${entry.methodHash}:${index}`;
}

function confidenceLabel(entry: EntryItem, category: SelectedImpactEvidence['category']) {
  return category === 'potential' || entry.confidence === 'potential' ? '候选' : '已确认';
}

function crossProjectHop(entry: EntryItem | CrossProjectEntryItem) {
  return 'crossProjectHop' in entry ? entry.crossProjectHop : null;
}

function chainHref(entry: EntryItem) {
  const params = new URLSearchParams();
  if (entry.project) params.set('project', entry.project);
  if (entry.showUri) params.set('uri', entry.showUri);
  const query = params.toString();
  return `/chain/${encodeURIComponent(entry.methodHash)}${query ? `?${query}` : ''}`;
}

function EntryCard({
  entry,
  category,
  index,
  selectedKey,
  onSelect,
}: {
  entry: EntryItem | CrossProjectEntryItem;
  category: SelectedImpactEvidence['category'];
  index: number;
  selectedKey: string | null;
  onSelect: (evidence: SelectedImpactEvidence) => void;
}) {
  const key = impactEntryKey(entry, category, index);
  const selected = selectedKey === key;
  const canOpenChain = !entry.methodHash.startsWith('potential:');
  const status = confidenceLabel(entry, category);
  const hop = crossProjectHop(entry);

  return (
    <article className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)]">
      <button
        type="button"
        aria-label={`${entry.simpleClassName}#${entry.methodName}`}
        aria-current={selected ? 'true' : undefined}
        onClick={() => onSelect({ key, entry, category })}
        className={`block w-full rounded-md p-3 text-left transition-colors hover:bg-[var(--accent-light)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--accent)] ${selected ? 'bg-[var(--accent-light)] ring-1 ring-inset ring-[var(--accent)]' : ''}`}
      >
        <div className="flex flex-wrap items-center gap-2">
          <StatusBadge tone={status === '候选' ? 'warning' : 'success'}>{status}</StatusBadge>
          <span className="rounded border border-[var(--line)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--text-muted)]">
            {entry.entryType.toUpperCase()}
          </span>
          {entry.project ? <span className="font-mono text-xs text-[var(--text-muted)]">{entry.project}</span> : null}
        </div>
        <p className="mt-2 break-words font-mono text-sm font-semibold text-[var(--text)]">
          {entry.simpleClassName}#{entry.methodName}
        </p>
        <p className="mt-1 break-words text-xs text-[var(--text-muted)]">{entry.showUri || entry.jobName || '未标注入口'}</p>
        {entry.path.length > 0 ? (
          <p className="mt-3 break-words border-t border-[var(--line)] pt-2 font-mono text-xs leading-5 text-[var(--text-muted)]">
            {entry.path.join(' → ')}
          </p>
        ) : null}
        {hop ? <p className="mt-2 break-words text-xs text-[var(--text-muted)]">跨项目跳转：{hop}</p> : null}
      </button>
      {canOpenChain ? (
        <div className="border-t border-[var(--line)] px-3 py-2">
          <a
            href={chainHref(entry)}
            className="text-xs font-semibold text-[var(--accent-hover)] underline-offset-2 hover:underline"
          >
            查看调用链
          </a>
        </div>
      ) : null}
    </article>
  );
}

function EvidenceContent({
  selected,
  projectsAffected,
}: {
  selected: SelectedImpactEvidence | null;
  projectsAffected: string[];
}) {
  if (!selected) {
    return <p className="text-sm text-[var(--text-muted)]">选择一个入口以查看可追溯证据。</p>;
  }

  const { entry, category } = selected;
  const hop = crossProjectHop(entry);
  return (
    <div className="space-y-4 text-sm text-[var(--text)]">
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">入口</p>
        <p className="mt-1 break-words font-mono">{entry.showUri || entry.jobName || '未标注入口'}</p>
      </div>
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">项目</p>
        <p className="mt-1 font-mono">{entry.project ?? 'unknown'}</p>
      </div>
      {hop ? (
        <div>
          <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">跨项目跳转</p>
          <p className="mt-1 break-words font-mono text-xs">{hop}</p>
        </div>
      ) : null}
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">调用路径</p>
        <ol className="mt-1 space-y-1 break-words font-mono text-xs leading-5">
          {entry.path.map((node, index) => <li key={`${node}-${index}`}>{index + 1}. {node}</li>)}
        </ol>
      </div>
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">置信度</p>
        <p className="mt-1">{confidenceLabel(entry, category)}</p>
      </div>
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">原因</p>
        <p className="mt-1 break-words text-[var(--text-muted)]">{entry.reason ?? '调用路径已确认。'}</p>
      </div>
      <div>
        <p className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">受影响项目</p>
        <p className="mt-1 break-words font-mono text-xs">{projectsAffected.join(', ') || '未提供'}</p>
      </div>
    </div>
  );
}

export function ImpactWorkspace({
  data,
  loading,
  error,
  projectControls,
  methodSearch,
  activeTypes,
  onToggleType,
  maxDepth,
  onMaxDepthChange,
  onRetry,
}: ImpactWorkspaceProps) {
  const depthId = useId();
  const [localActiveTypes, setLocalActiveTypes] = useState<ReadonlySet<ImpactEntryType>>(DEFAULT_ACTIVE_TYPES);
  const [selectedEvidenceKey, setSelectedEvidenceKey] = useState<string | null>(null);
  const [inspectorTab, setInspectorTab] = useState<EvidenceInspectorTab>('evidence');
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const effectiveActiveTypes = activeTypes ?? localActiveTypes;

  const toggleEntryType = (type: ImpactEntryType) => {
    if (onToggleType) {
      onToggleType(type);
      return;
    }
    setLocalActiveTypes((current) => {
      const next = new Set(current);
      if (next.has(type)) next.delete(type); else next.add(type);
      return next;
    });
  };

  const entries = useMemo(() => {
    const includesType = (entry: EntryItem) => effectiveActiveTypes.has(entry.entryType);
    return {
      local: (data?.entries ?? []).filter(includesType),
      crossProject: (data?.crossProjectEntries ?? []).filter(includesType),
      potential: (data?.potentialEntries ?? []).filter(includesType),
    };
  }, [data, effectiveActiveTypes]);

  const availableEvidence = useMemo<SelectedImpactEvidence[]>(() => [
    ...entries.local.map((entry, index) => ({
      key: impactEntryKey(entry, 'confirmed', index),
      entry,
      category: 'confirmed' as const,
    })),
    ...entries.crossProject.map((entry, index) => ({
      key: impactEntryKey(entry, 'cross_project', index),
      entry,
      category: 'cross_project' as const,
    })),
    ...entries.potential.map((entry, index) => ({
      key: impactEntryKey(entry, 'potential', index),
      entry,
      category: 'potential' as const,
    })),
  ], [entries]);
  const currentSelectedEvidence = useMemo<SelectedImpactEvidence | null>(
    () => selectedEvidenceKey
      ? availableEvidence.find((candidate) => candidate.key === selectedEvidenceKey) ?? null
      : null,
    [availableEvidence, selectedEvidenceKey],
  );
  const selectEvidence = (evidence: SelectedImpactEvidence) => setSelectedEvidenceKey(evidence.key);
  const selectedKey = currentSelectedEvidence?.key ?? null;
  const totalVisible = entries.local.length + entries.crossProject.length + entries.potential.length;
  const projectsAffected = data?.stats.projectsAffected ?? [];
  const targetTitle = data?.targets[0]
    ? `${data.targets[0].simpleClassName}#${data.targets[0].methodName}`
    : '影响面证据';

  const context = (
    <ContextSidebar title="调查上下文" description="限定项目、入口类型与反向分析深度。">
      <div className="space-y-5">
        {projectControls ? <section aria-label="项目范围">{projectControls}</section> : null}
        {methodSearch ? <section aria-label="目标方法搜索">{methodSearch}</section> : null}
        <fieldset className="space-y-2">
          <legend className="text-xs font-semibold text-[var(--text-muted)]">入口类型</legend>
          <div className="flex flex-wrap gap-2">
            {ENTRY_TYPES.map(({ key, label }) => (
              <button
                key={key}
                type="button"
                aria-pressed={effectiveActiveTypes.has(key)}
                onClick={() => toggleEntryType(key)}
                className={`rounded-md border px-2 py-1 text-xs font-semibold ${effectiveActiveTypes.has(key) ? 'border-[var(--accent)] bg-[var(--accent-light)] text-[var(--accent-hover)]' : 'border-[var(--line)] bg-[var(--panel-raised)] text-[var(--text-muted)]'}`}
              >
                {label}
              </button>
            ))}
          </div>
        </fieldset>
        <div className="space-y-2">
          <label htmlFor={depthId} className="block text-xs font-semibold text-[var(--text-muted)]">分析深度</label>
          <select
            id={depthId}
            value={maxDepth}
            onChange={(event) => onMaxDepthChange(Number(event.target.value))}
            className="w-full rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1.5 text-sm text-[var(--text)]"
          >
            {DEPTH_OPTIONS.map((depth) => <option key={depth} value={depth}>{depth}</option>)}
          </select>
          <p className="text-xs leading-5 text-[var(--text-muted)]">最大反向追溯层级，范围为 1–30。</p>
        </div>
      </div>
    </ContextSidebar>
  );

  const inspector = (
    <EvidenceInspector
      title={currentSelectedEvidence ? `${currentSelectedEvidence.entry.simpleClassName}#${currentSelectedEvidence.entry.methodName}` : targetTitle}
      subtitle={currentSelectedEvidence ? confidenceLabel(currentSelectedEvidence.entry, currentSelectedEvidence.category) : '从列表选择入口查看证据'}
      activeTab={inspectorTab}
      collapsed={inspectorCollapsed}
      onTabChange={setInspectorTab}
      onCollapsedChange={setInspectorCollapsed}
      evidence={<EvidenceContent selected={currentSelectedEvidence} projectsAffected={projectsAffected} />}
      details={currentSelectedEvidence ? (
        <dl className="space-y-3 text-sm">
          <div><dt className="text-xs text-[var(--text-muted)]">完整方法</dt><dd className="mt-1 break-words font-mono">{currentSelectedEvidence.entry.fullMethod}</dd></div>
          <div><dt className="text-xs text-[var(--text-muted)]">方法哈希</dt><dd className="mt-1 break-all font-mono">{currentSelectedEvidence.entry.methodHash}</dd></div>
          <div><dt className="text-xs text-[var(--text-muted)]">入口类型</dt><dd className="mt-1">{currentSelectedEvidence.entry.entryType.toUpperCase()}</dd></div>
          {crossProjectHop(currentSelectedEvidence.entry) ? <div><dt className="text-xs text-[var(--text-muted)]">跨项目跳转</dt><dd className="mt-1 break-words font-mono">{crossProjectHop(currentSelectedEvidence.entry)}</dd></div> : null}
        </dl>
      ) : <p className="text-sm text-[var(--text-muted)]">尚未选择入口。</p>}
      summary={<p className="text-sm text-[var(--text-muted)]">影响面页面不提供 AI 摘要；请根据可追溯证据判断影响范围。</p>}
    />
  );

  let mainContent: ReactNode;
  if (loading) {
    mainContent = <LoadingState label="正在分析影响面" rows={6} />;
  } else if (error) {
    mainContent = <ErrorState title="影响面分析失败" description={error} onRetry={onRetry} retryLabel="重试影响面分析" />;
  } else if (!data) {
    mainContent = <EmptyState title="选择目标方法" description="从左侧搜索一个方法，开始分析可能受影响的入口。" />;
  } else if (totalVisible === 0) {
    mainContent = <EmptyState title="未找到受影响入口" description="当前项目范围和入口类型下没有可展示的结果。" />;
  } else {
    mainContent = (
      <div className="space-y-5 p-5">
        <Panel className="flex flex-wrap items-center gap-3 p-3" tone="raised">
          <span className="text-sm font-semibold text-[var(--text)]">{totalVisible} 个可见入口</span>
          <span className="text-xs text-[var(--text-muted)]">受影响项目：{projectsAffected.join(', ') || '未提供'}</span>
          {data.dubboInterface ? (
            <span className="text-xs text-[var(--text-muted)]">
              Dubbo 接口：{data.dubboInterface.interfaceSimpleName}#{data.dubboInterface.methodName}
            </span>
          ) : null}
        </Panel>

        {(entries.local.length > 0 || entries.crossProject.length > 0) ? (
          <section aria-labelledby="confirmed-impact-heading" className="space-y-4">
            <div>
              <h2 id="confirmed-impact-heading" className="text-base font-semibold text-[var(--text)]">已确认入口</h2>
              <p className="mt-1 text-sm text-[var(--text-muted)]">可沿静态调用路径稳定追溯到目标方法的入口。</p>
            </div>
            {entries.local.length > 0 ? (
              <Panel className="space-y-3 p-4" tone="raised">
                <h3 className="text-sm font-semibold text-[var(--text)]">本项目入口</h3>
                {entries.local.map((entry, index) => (
                  <EntryCard key={impactEntryKey(entry, 'confirmed', index)} entry={entry} category="confirmed" index={index} selectedKey={selectedKey} onSelect={selectEvidence} />
                ))}
              </Panel>
            ) : null}
            {entries.crossProject.length > 0 ? (
              <Panel className="space-y-3 p-4" tone="raised">
                <h3 className="text-sm font-semibold text-[var(--text)]">跨项目入口</h3>
                {entries.crossProject.map((entry, index) => (
                  <EntryCard key={impactEntryKey(entry, 'cross_project', index)} entry={entry} category="cross_project" index={index} selectedKey={selectedKey} onSelect={selectEvidence} />
                ))}
              </Panel>
            ) : null}
          </section>
        ) : null}

        {entries.potential.length > 0 ? (
          <section aria-labelledby="potential-impact-heading" className="space-y-4">
            <div>
              <h2 id="potential-impact-heading" className="text-base font-semibold text-[var(--text)]">候选入口</h2>
              <p className="mt-1 text-sm text-[var(--text-muted)]">这些路径存在候选关联，需要结合业务上下文进一步确认。</p>
            </div>
            <Panel className="space-y-3 p-4" tone="raised">
              {entries.potential.map((entry, index) => (
                <EntryCard key={impactEntryKey(entry, 'potential', index)} entry={entry} category="potential" index={index} selectedKey={selectedKey} onSelect={selectEvidence} />
              ))}
            </Panel>
          </section>
        ) : null}
      </div>
    );
  }

  return (
    <WorkbenchShell
      mainLabel="影响面主工作区"
      context={context}
      header={(
        <WorkspaceHeader
          eyebrow="Impact investigation"
          title="影响面分析"
          description="从目标方法反向定位 HTTP、Dubbo 与任务入口。"
          metadata={data ? <span>{data.stats.targetCount} 个目标方法 · 最大深度 {maxDepth}</span> : <span>等待目标方法</span>}
        />
      )}
      inspector={inspector}
      inspectorCollapsed={inspectorCollapsed}
      onInspectorCollapsedChange={setInspectorCollapsed}
    >
      {mainContent}
    </WorkbenchShell>
  );
}
