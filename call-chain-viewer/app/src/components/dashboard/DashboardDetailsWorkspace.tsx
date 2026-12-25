'use client';

import { FormEvent, useEffect, useMemo, useState } from 'react';
import Link from 'next/link';
import { useRouter } from 'next/navigation';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import { EvidenceInspector } from '@/components/workbench/EvidenceInspector';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { EmptyState } from '@/components/ui/EmptyState';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';

interface DetailItem { id: string; title: string; subtitle?: string | null; detail?: string | null; project?: string; badge?: string; value?: number; href?: string; }
interface DetailResponse { success: boolean; type: string; project?: string | null; total: number; items: DetailItem[]; limit: number; offset: number; error?: string; }
const LABELS: Record<string, string> = { all: '项目明细', controllers: 'HTTP 接口', methods: '方法', calls: '调用关系', tables: '数据表', jobs: 'Job', dubbo: 'Dubbo 生产者', 'dubbo-providers': 'Dubbo 生产者', 'dubbo-consumers': 'Dubbo 消费者', 'mapper-methods': 'Mapper 方法（全局）' };
function href(params: URLSearchParams, patch: Record<string, string>) { const next = new URLSearchParams(params); Object.entries(patch).forEach(([key, value]) => value ? next.set(key, value) : next.delete(key)); return `/dashboard/details?${next}`; }
function integerParam(value: string | null, fallback: number, minimum: number) { const parsed = Number(value); return Number.isInteger(parsed) && parsed >= minimum ? parsed : fallback; }

interface DetailSearchFormProps {
  initialQuery: string;
  onSubmit: (query: string) => void;
}

function DetailSearchForm({ initialQuery, onSubmit }: DetailSearchFormProps) {
  const [draft, setDraft] = useState(initialQuery);
  const submit = (event: FormEvent) => { event.preventDefault(); onSubmit(draft.trim()); };
  return <form onSubmit={submit} className="flex gap-2"><input role="searchbox" aria-label="筛选详情" value={draft} onChange={(event) => setDraft(event.target.value)} /><button type="submit" aria-label="搜索详情">搜索详情</button></form>;
}

export interface DashboardDetailsWorkspaceProps { searchParams: URLSearchParams; }
export function DashboardDetailsWorkspace({ searchParams }: DashboardDetailsWorkspaceProps) {
  const router = useRouter(); const type = searchParams.get('type') || 'all'; const project = searchParams.get('project'); const projects = searchParams.get('projects'); const limit = integerParam(searchParams.get('limit'), 100, 1); const offset = integerParam(searchParams.get('offset'), 0, 0); const query = searchParams.get('q') || '';
  const [dataState, setDataState] = useState<{ url: string; data: DetailResponse } | null>(null); const [errorState, setErrorState] = useState<{ url: string; message: string } | null>(null); const [selectedId, setSelectedId] = useState<string | null>(null); const [inspectorCollapsed, setInspectorCollapsed] = useState(false); const [inspectorTab, setInspectorTab] = useState<'evidence' | 'details' | 'summary'>('evidence');
  const apiUrl = useMemo(() => { const parameters = new URLSearchParams({ type, limit: String(limit), offset: String(offset) }); if (project) parameters.set('project', project); else if (projects) parameters.set('projects', projects); if (query) parameters.set('q', query); return `/api/dashboard/details?${parameters}`; }, [limit, offset, project, projects, query, type]);
  useEffect(() => { let active = true; void fetch(apiUrl).then(async (response) => { const payload = await response.json() as DetailResponse; if (!response.ok || !payload.success) throw new Error(payload.error || '请求失败'); if (active) setDataState({ url: apiUrl, data: payload }); }).catch((reason: unknown) => { if (active) setErrorState({ url: apiUrl, message: reason instanceof Error ? reason.message : '请求失败' }); }); return () => { active = false; }; }, [apiUrl]);
  const data = dataState?.url === apiUrl ? dataState.data : null;
  const error = errorState?.url === apiUrl ? errorState.message : null;
  const selected = data?.items.find((item) => item.id === selectedId) ?? data?.items[0] ?? null;
  const title = LABELS[type] ?? LABELS.all; const currentLimit = data?.limit ?? limit; const currentOffset = data?.offset ?? offset; const total = data?.total ?? 0; const hasPreviousPage = currentOffset > 0; const hasNextPage = currentOffset + currentLimit < total; const nextHref = href(searchParams, { offset: String(currentOffset + currentLimit) }); const previousHref = href(searchParams, { offset: String(Math.max(0, currentOffset - currentLimit)) });
  const submit = (draft: string) => { router.push(href(searchParams, { q: draft, offset: '0' })); };
  return <WorkbenchShell mainLabel="数据健康详情主工作区" context={<ContextSidebar title="调查上下文"><p>类型：{title}</p><p>项目：{project ?? projects ?? '全部项目'}</p></ContextSidebar>} header={<WorkspaceHeader title={title} description={`${total.toLocaleString()} 条`} />}
    inspector={<EvidenceInspector title={selected?.title ?? '未选择条目'} activeTab={inspectorTab} collapsed={inspectorCollapsed} onTabChange={setInspectorTab} onCollapsedChange={setInspectorCollapsed} evidence={<dl><dt>项目</dt><dd>{selected?.project ?? '未提供'}</dd><dt>标签</dt><dd>{selected?.badge ?? '未提供'}</dd></dl>} details={<dl><dt>详情</dt><dd>{selected?.detail ?? selected?.subtitle ?? '未提供'}</dd><dt>数值</dt><dd>{selected?.value ?? '未提供'}</dd><dt>目标</dt><dd>{selected?.href ?? '未提供'}</dd></dl>} summary={<p>当前页面不提供摘要</p>} />} inspectorCollapsed={inspectorCollapsed} onInspectorCollapsedChange={setInspectorCollapsed}>
    <section className="grid gap-3 p-4"><DetailSearchForm key={query} initialQuery={query} onSubmit={submit} />{!data && !error ? <LoadingState label="正在加载详情" /> : null}{error ? <ErrorState title="详情加载失败" description={error} /> : null}{data && data.items.length === 0 ? <EmptyState title="暂无详情" description="当前条件没有匹配条目。" /> : null}{data && data.items.length > 0 ? <><div className="grid gap-2">{data.items.map((item) => <div key={item.id} className="rounded-md border border-[var(--line)] p-3"><button type="button" className="w-full text-left" aria-current={selected?.id === item.id ? 'true' : undefined} onClick={() => setSelectedId(item.id)}>{item.title}<span className="ml-2 text-xs">{item.project}</span></button>{item.href ? <Link href={item.href} aria-label={`打开 ${item.title}`} className="mt-2 inline-block text-xs">打开</Link> : null}</div>)}</div><nav aria-label="详情分页">{hasPreviousPage ? <Link href={previousHref}>上一页</Link> : <span aria-disabled="true">上一页</span>}{hasNextPage ? <Link href={nextHref}>下一页</Link> : <span aria-disabled="true">下一页</span>}</nav></> : null}</section>
  </WorkbenchShell>;
}
