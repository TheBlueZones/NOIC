'use client';

import { useEffect, useMemo, useState } from 'react';
import Link from 'next/link';
import { ProjectSelector } from '@/components/ProjectSelector';
import { usePresets } from '@/hooks/usePresets';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import { EvidenceInspector } from '@/components/workbench/EvidenceInspector';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';

interface ProjectStat { project: string; controllers: number; methods: number; calls: number; tables: number; jobTasks: number; dubboProviders: number; dubboConsumers: number; }
interface DashboardData { success: boolean; projects: ProjectStat[]; totals: { controllers: number; methods: number; calls: number; tables: number; jobTasks: number; dubboProviders: number; dubboConsumers: number; mapperMethods: number }; error?: string; }
type MetricKey = keyof DashboardData['totals'];
type Metric = { key: MetricKey; type: string; label: string; scope?: 'global' };
const METRICS: readonly Metric[] = [
  { key: 'controllers', type: 'controllers', label: 'HTTP 接口' }, { key: 'methods', type: 'methods', label: '方法' },
  { key: 'calls', type: 'calls', label: '调用关系' }, { key: 'tables', type: 'tables', label: '数据表' },
  { key: 'jobTasks', type: 'jobs', label: '定时任务' }, { key: 'dubboProviders', type: 'dubbo-providers', label: 'Dubbo 生产者' },
  { key: 'dubboConsumers', type: 'dubbo-consumers', label: 'Dubbo 消费者' }, { key: 'mapperMethods', type: 'mapper-methods', label: 'Mapper 方法（全局）', scope: 'global' },
];
const count = (value: number | undefined) => (value ?? 0).toLocaleString();
function dashboardDetailHref(type: string, project?: string, projects?: string[]) {
  const params = new URLSearchParams({ type });
  if (project) params.set('project', project);
  if (!project && projects && projects.length > 0) params.set('projects', projects.join(','));
  return `/dashboard/details?${params}`;
}

export function DashboardWorkspace() {
  const [data, setData] = useState<DashboardData | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selectedProject, setSelectedProject] = useState<string | null>(null);
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const [inspectorTab, setInspectorTab] = useState<'evidence' | 'details' | 'summary'>('evidence');
  const projectOptions = useMemo(() => data?.projects.map((project) => ({ key: project.project, label: project.project })) ?? [], [data]);
  const presets = usePresets({ prefKey: 'dashboard', allProjectKeys: projectOptions.map((project) => project.key), presetsKey: 'global.presets', allSelectionMode: 'explicit', selectionStorageFormat: 'json' });
  const refresh = async () => {
    setLoading(true); setError(null);
    try { const response = await fetch('/api/dashboard'); const payload = await response.json() as DashboardData; if (!response.ok || !payload.success) throw new Error(payload.error || '请求失败'); setData(payload); }
    catch (requestError) { setError(requestError instanceof Error ? requestError.message : '请求失败'); }
    finally { setLoading(false); }
  };
  useEffect(() => { void refresh(); }, []);
  const allProjects = data?.projects ?? [];
  const selectedProjects = presets.selectedProjects.size > 0 ? presets.selectedProjects : new Set(allProjects.map((project) => project.project));
  const filteredProjects = allProjects.filter((project) => selectedProjects.has(project.project));
  const isAllSelected = filteredProjects.length === allProjects.length;
  const selectedProjectList = isAllSelected ? undefined : filteredProjects.map((project) => project.project);
  const scopedTotals = filteredProjects.reduce<Omit<DashboardData['totals'], 'mapperMethods'>>((aggregate, project) => ({
    controllers: aggregate.controllers + project.controllers, methods: aggregate.methods + project.methods, calls: aggregate.calls + project.calls,
    tables: aggregate.tables + project.tables, jobTasks: aggregate.jobTasks + project.jobTasks, dubboProviders: aggregate.dubboProviders + project.dubboProviders,
    dubboConsumers: aggregate.dubboConsumers + project.dubboConsumers,
  }), { controllers: 0, methods: 0, calls: 0, tables: 0, jobTasks: 0, dubboProviders: 0, dubboConsumers: 0 });
  const totals = { ...scopedTotals, mapperMethods: data?.totals.mapperMethods ?? 0 };
  const selected = filteredProjects.find((project) => project.project === selectedProject) ?? filteredProjects[0] ?? null;
  const projectCountLabel = isAllSelected ? `共 ${allProjects.length} 个项目` : `已选 ${filteredProjects.length} / 共 ${allProjects.length} 个项目`;
  const context = <ContextSidebar title="调查上下文" description="选择项目与预设；除 Mapper 方法（全局）外，指标和明细链接会保留项目范围"><ProjectSelector projects={projectOptions} presets={presets.presets} selectedProjects={selectedProjects} isAllSelected={isAllSelected} toggleProject={presets.toggleProject} toggleAll={presets.toggleAll} applyPreset={presets.applyPreset} matchingPreset={presets.matchingPreset} /><p className="text-xs text-[var(--text-muted)]">{projectCountLabel}</p></ContextSidebar>;
  const inspector = <EvidenceInspector title={selected?.project ?? '未选择项目'} activeTab={inspectorTab} collapsed={inspectorCollapsed} onTabChange={setInspectorTab} onCollapsedChange={setInspectorCollapsed}
    evidence={<dl><dt>方法</dt><dd>{count(selected?.methods)}</dd><dt>调用关系</dt><dd>{count(selected?.calls)}</dd><dt>数据表</dt><dd>{count(selected?.tables)}</dd></dl>}
    details={<ul>{METRICS.filter((metric) => metric.key !== 'mapperMethods').map((metric) => <li key={metric.key}><Link href={dashboardDetailHref(metric.type, selected?.project)}>{metric.label} {count(selected?.[metric.key as keyof ProjectStat] as number | undefined)}</Link></li>)}</ul>}
    summary={<p>当前页面不提供摘要</p>}
  />;
  return <WorkbenchShell mainLabel="数据健康主工作区" context={context} header={<WorkspaceHeader title="数据集健康度" description={loading ? '加载中' : projectCountLabel} />} inspector={inspector} inspectorCollapsed={inspectorCollapsed} onInspectorCollapsedChange={setInspectorCollapsed}>
    <section className="grid gap-4 p-4">
      {loading ? <LoadingState label="正在加载数据健康度" /> : null}
      {error ? <ErrorState title="数据健康度加载失败" description={error} onRetry={() => void refresh()} retryLabel="重试数据健康度" /> : null}
      {data && !loading ? <>
        <div className="grid grid-cols-2 gap-3 md:grid-cols-4">{METRICS.map((metric) => <Link key={metric.key} href={dashboardDetailHref(metric.type, undefined, metric.scope === 'global' ? undefined : selectedProjectList)} aria-label={`${metric.label} ${count(totals[metric.key])}`} className="rounded-md border border-[var(--line)] p-3"><span className="block text-xs text-[var(--text-muted)]">{metric.label}</span><span className="text-xl font-semibold">{count(totals[metric.key])}</span></Link>)}</div>
        <table aria-label="项目数据集统计" className="w-full border-collapse"><thead><tr><th>项目</th><th>接口</th><th>方法</th><th>调用</th><th>表</th><th>Job</th><th>Dubbo 生产者</th><th>Dubbo 消费者</th></tr></thead><tbody>{filteredProjects.map((project) => <tr key={project.project}><td><button type="button" aria-current={selected?.project === project.project ? 'true' : undefined} onClick={() => setSelectedProject(project.project)}>{project.project}</button></td><td><Link href={dashboardDetailHref('controllers', project.project)}>{count(project.controllers)}</Link></td><td><Link href={dashboardDetailHref('methods', project.project)}>{count(project.methods)}</Link></td><td><Link href={dashboardDetailHref('calls', project.project)}>{count(project.calls)}</Link></td><td><Link href={dashboardDetailHref('tables', project.project)}>{count(project.tables)}</Link></td><td><Link href={dashboardDetailHref('jobs', project.project)}>{count(project.jobTasks)}</Link></td><td><Link href={dashboardDetailHref('dubbo-providers', project.project)}>{count(project.dubboProviders)}</Link></td><td><Link href={dashboardDetailHref('dubbo-consumers', project.project)}>{count(project.dubboConsumers)}</Link></td></tr>)}</tbody></table>
      </> : null}
    </section>
  </WorkbenchShell>;
}
