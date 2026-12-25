import { NextRequest } from 'next/server';
import {
  clampInt,
  countDubboConsumerInterfaces,
  countDubboProviderInterfaces,
  countMapperMethods,
  countProjectCalls,
  countProjectMethods,
  countScheduledTasks,
  getAllControllers,
  getBusinessTables,
  getProjectKeys,
  getSemanticsDb,
  getStats,
  listMapperMethods,
  listProjectCalls,
  listProjectDubboConsumerInterfaces,
  listProjectDubboProviderInterfaces,
  listProjectMethods,
  parseClassName,
  parseMethodName,
  parseProjectKeysParam,
  searchScheduledTasks,
} from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';
import type { TableCountRow } from '@/types/db-rows';

const log = createLogger('dashboard-details');

const DETAIL_TYPES = [
  'all',
  'controllers',
  'methods',
  'calls',
  'tables',
  'jobs',
  'dubbo-providers',
  'dubbo-consumers',
  'mapper-methods',
] as const;
type DetailType = (typeof DETAIL_TYPES)[number];

type MetricKey = Exclude<DetailType, 'all' | 'mapper-methods'>;
type EntityType = Exclude<DetailType, 'all'>;
type CountMetricKey = keyof Omit<ProjectCounts, 'project'>;

interface ProjectCounts {
  project: string;
  controllers: number;
  methods: number;
  calls: number;
  tables: number;
  jobs: number;
  dubboProviders: number;
  dubboConsumers: number;
}

interface DetailItem {
  id: string;
  title: string;
  subtitle?: string | null;
  detail?: string | null;
  project?: string;
  badge?: string;
  value?: number;
  href?: string;
}

const METRICS: Array<{
  type: MetricKey;
  countKey: CountMetricKey;
  label: string;
}> = [
  { type: 'controllers', countKey: 'controllers', label: 'HTTP 接口' },
  { type: 'methods', countKey: 'methods', label: '方法' },
  { type: 'calls', countKey: 'calls', label: '调用关系' },
  { type: 'tables', countKey: 'tables', label: '数据表' },
  { type: 'jobs', countKey: 'jobs', label: 'Job' },
  {
    type: 'dubbo-providers',
    countKey: 'dubboProviders',
    label: 'Dubbo 生产者',
  },
  {
    type: 'dubbo-consumers',
    countKey: 'dubboConsumers',
    label: 'Dubbo 消费者',
  },
];

function parseDetailType(raw: string | null): DetailType | null {
  if (!raw) return 'all';
  if (raw === 'http') return 'controllers';
  if (raw === 'job') return 'jobs';
  if (raw === 'dubbo') return 'dubbo-providers';
  if (raw === 'mapper') return 'mapper-methods';
  return DETAIL_TYPES.includes(raw as DetailType) ? (raw as DetailType) : null;
}

function parseOffset(raw: string | null): number {
  const parsed = parseInt(raw || '0', 10);
  if (Number.isNaN(parsed) || parsed < 0) return 0;
  return parsed;
}

function detailHref(type: DetailType, project?: string): string {
  const params = new URLSearchParams({ type });
  if (project) params.set('project', project);
  return `/dashboard/details?${params.toString()}`;
}

function detailsHrefForProjects(
  type: DetailType,
  projects: string[] | undefined
): string {
  const params = new URLSearchParams({ type });
  if (projects && projects.length > 0)
    params.set('projects', projects.join(','));
  return `/dashboard/details?${params.toString()}`;
}

function chainHref(methodHash: string, project: string, uri?: string): string {
  const params = new URLSearchParams({ project });
  if (uri) params.set('uri', uri);
  return `/chain/${encodeURIComponent(methodHash)}?${params.toString()}`;
}

function getTableCounts(): Map<string, number> {
  try {
    const rows = getSemanticsDb()
      .prepare(
        'SELECT project, COUNT(*) as count FROM table_info GROUP BY project'
      )
      .all() as TableCountRow[];
    const counts = new Map<string, number>();
    for (const row of rows) {
      counts.set(row.project, (counts.get(row.project) || 0) + row.count);
    }
    return counts;
  } catch (e) {
    log.warn('table counts query failed:', e);
    return new Map();
  }
}

function getProjectCounts(): ProjectCounts[] {
  const baseMap = new Map(getStats().map((stat) => [stat.project, stat]));
  const tableCounts = getTableCounts();

  return getProjectKeys().map((project) => {
    const base = baseMap.get(project) || {
      controllers: 0,
      methods: 0,
      calls: 0,
    };
    let jobs = 0;
    let dubboProviders = 0;
    let dubboConsumers = 0;

    try {
      jobs = countScheduledTasks(project);
    } catch (e) {
      log.warn(`job count failed for ${project}:`, e);
    }
    try {
      dubboProviders = countDubboProviderInterfaces(project);
    } catch (e) {
      log.warn(`dubbo provider count failed for ${project}:`, e);
    }
    try {
      dubboConsumers = countDubboConsumerInterfaces(project);
    } catch (e) {
      log.warn(`dubbo consumer count failed for ${project}:`, e);
    }

    return {
      project,
      controllers: base.controllers,
      methods: base.methods,
      calls: base.calls,
      tables: tableCounts.get(project) || 0,
      jobs,
      dubboProviders,
      dubboConsumers,
    };
  });
}

function projectMetricItems(
  counts: ProjectCounts,
  project?: string,
  projects?: string[]
): DetailItem[] {
  return METRICS.map((metric) => ({
    id: `${project || 'all'}:${metric.type}`,
    title: metric.label,
    subtitle:
      project ||
      (projects && projects.length > 0
        ? `${projects.length} 个项目`
        : '全部项目'),
    project,
    badge: metric.type,
    value: counts[metric.countKey],
    href: project
      ? detailHref(metric.type, project)
      : detailsHrefForProjects(metric.type, projects),
  }));
}

function aggregateCounts(counts: ProjectCounts[]): ProjectCounts {
  return counts.reduce<ProjectCounts>(
    (sum, row) => ({
      project: 'all',
      controllers: sum.controllers + row.controllers,
      methods: sum.methods + row.methods,
      calls: sum.calls + row.calls,
      tables: sum.tables + row.tables,
      jobs: sum.jobs + row.jobs,
      dubboProviders: sum.dubboProviders + row.dubboProviders,
      dubboConsumers: sum.dubboConsumers + row.dubboConsumers,
    }),
    {
      project: 'all',
      controllers: 0,
      methods: 0,
      calls: 0,
      tables: 0,
      jobs: 0,
      dubboProviders: 0,
      dubboConsumers: 0,
    }
  );
}

function matchesQuery(
  query: string,
  ...values: Array<string | number | null | undefined>
): boolean {
  if (!query) return true;
  const q = query.toLowerCase();
  return values.some((value) =>
    String(value ?? '')
      .toLowerCase()
      .includes(q)
  );
}

function paginateProjects<T>(
  projects: string[],
  limit: number,
  offset: number,
  countProject: (project: string) => number,
  listProject: (project: string, limit: number, offset: number) => T[]
): { items: T[]; total: number } {
  const projectTotals = projects.map((project) => ({
    project,
    total: countProject(project),
  }));
  const total = projectTotals.reduce((sum, row) => sum + row.total, 0);
  const items: T[] = [];
  let remainingOffset = offset;
  let remainingLimit = limit;

  for (const row of projectTotals) {
    if (remainingLimit <= 0) break;
    if (remainingOffset >= row.total) {
      remainingOffset -= row.total;
      continue;
    }

    const page = listProject(row.project, remainingLimit, remainingOffset);
    items.push(...page);
    remainingLimit -= page.length;
    remainingOffset = 0;
  }

  return { items, total };
}

function projectEntityItems(
  type: EntityType,
  projects: string[],
  limit: number,
  offset: number,
  query: string
): { items: DetailItem[]; total: number } {
  if (type === 'mapper-methods') {
    const total = countMapperMethods(query);
    const mapperMethods = listMapperMethods(limit, offset, query);
    return {
      total,
      items: mapperMethods.map((item) => ({
        id: `mapper:${item.mapperClass}:${item.methodName}`,
        title: `${item.mapperClass}#${item.methodName}`,
        subtitle: item.tableNames.slice(0, 8).join(', '),
        detail: item.tableNames.length > 8 ? `${item.tableCount} 张表` : null,
        badge: item.sqlTypes.join(', ') || 'Mapper',
        value: item.tableCount,
        href: `/?q=${encodeURIComponent(`${item.mapperClass}#${item.methodName}`)}`,
      })),
    };
  }

  if (type === 'controllers') {
    const controllers = getAllControllers()
      .filter((controller) => projects.includes(controller.project))
      .filter((controller) =>
        matchesQuery(
          query,
          controller.showUri,
          controller.simpleClassName,
          parseMethodName(controller.fullMethod),
          controller.fullMethod,
          controller.annotationName
        )
      );
    return {
      total: controllers.length,
      items: controllers.slice(offset, offset + limit).map((controller) => ({
        id: `${controller.project}:${controller.methodHash}`,
        title: controller.showUri,
        subtitle: `${controller.simpleClassName}#${parseMethodName(controller.fullMethod)}`,
        detail: controller.annotationName,
        project: controller.project,
        badge: 'HTTP',
        href: chainHref(
          controller.methodHash,
          controller.project,
          controller.showUri
        ),
      })),
    };
  }

  if (type === 'methods') {
    const { items: methods, total } = paginateProjects(
      projects,
      limit,
      offset,
      (project) => countProjectMethods(project, query),
      (project, pageLimit, pageOffset) =>
        listProjectMethods(project, pageLimit, pageOffset, query)
    );
    return {
      total,
      items: methods.map((method) => ({
        id: `${method.project}:${method.methodHash}`,
        title: `${method.simpleClassName}#${method.methodName}`,
        subtitle: method.className,
        detail: method.fullMethod,
        project: method.project,
        badge: method.returnType || 'void',
        href: chainHref(method.methodHash, method.project),
      })),
    };
  }

  if (type === 'calls') {
    const { items: calls, total } = paginateProjects(
      projects,
      limit,
      offset,
      (project) => countProjectCalls(project, query),
      (project, pageLimit, pageOffset) =>
        listProjectCalls(project, pageLimit, pageOffset, query)
    );
    return {
      total,
      items: calls.map((call) => ({
        id: `${call.project}:${call.callId}`,
        title: `${call.callerSimpleClassName}#${call.callerMethodName} -> ${call.calleeSimpleClassName}#${call.calleeMethodName}`,
        subtitle: call.callerFullMethod,
        detail: `line ${call.callerLineNumber} | ${call.callType}`,
        project: call.project,
        badge: call.calleeObjType || 'call',
        href: chainHref(call.callerMethodHash, call.project),
      })),
    };
  }

  if (type === 'tables') {
    const tables = getBusinessTables(projects).filter((table) =>
      matchesQuery(
        query,
        table.tableName,
        table.description,
        table.mapperClass,
        table.entityClass,
        table.project
      )
    );
    return {
      total: tables.length,
      items: tables.slice(offset, offset + limit).map((table) => ({
        id: `${table.project}:${table.tableName}`,
        title: table.tableName,
        subtitle: table.description,
        detail: table.mapperClass || table.entityClass,
        project: table.project,
        badge: 'table',
        href: `/tables?table=${encodeURIComponent(table.tableName)}`,
      })),
    };
  }

  if (type === 'jobs') {
    const allJobs = query
      ? searchScheduledTasks(query, 100000, projects)
      : searchScheduledTasks('', 100000, projects);
    const total = query
      ? allJobs.length
      : projects.reduce(
          (sum, project) => sum + countScheduledTasks(project),
          0
        );
    const jobs = allJobs.slice(offset, offset + limit);
    return {
      total,
      items: jobs.map((job) => ({
        id: `${job.project}:${job.methodHash}`,
        title: job.jobName,
        subtitle: `${job.simpleClassName}#${parseMethodName(job.fullMethod)}`,
        detail: parseClassName(job.fullMethod),
        project: job.project,
        badge: job.annotationName,
        href: chainHref(job.methodHash, job.project),
      })),
    };
  }

  if (type === 'dubbo-providers') {
    const { items: dubbo, total } = paginateProjects(
      projects,
      limit,
      offset,
      (project) => countDubboProviderInterfaces(project, query),
      (project, pageLimit, pageOffset) =>
        listProjectDubboProviderInterfaces(
          project,
          pageLimit,
          pageOffset,
          query
        )
    );
    return {
      total,
      items: dubbo.map((item) => ({
        id: `${item.project}:${item.interfaceName}`,
        title: item.interfaceName,
        subtitle: item.fullInterfaceName,
        detail: `${item.implSimpleClassName}#${item.methodName}`,
        project: item.project,
        badge: 'Dubbo 生产者',
        href: chainHref(item.methodHash, item.project),
      })),
    };
  }

  const { items: dubbo, total } = paginateProjects(
    projects,
    limit,
    offset,
    (project) => countDubboConsumerInterfaces(project, query),
    (project, pageLimit, pageOffset) =>
      listProjectDubboConsumerInterfaces(project, pageLimit, pageOffset, query)
  );
  return {
    total,
    items: dubbo.map((item) => ({
      id: `${item.project}:${item.interfaceName}`,
      title: item.interfaceName,
      subtitle: item.fullInterfaceName,
      detail: `${item.consumerClassName}.${item.fieldName}`,
      project: item.project,
      badge: 'Dubbo 消费者',
      href: `/?q=${encodeURIComponent(item.interfaceName)}`,
    })),
  };
}

export async function GET(request: NextRequest) {
  try {
    const searchParams = request.nextUrl.searchParams;
    const type = parseDetailType(searchParams.get('type'));
    if (!type) return badRequest('Invalid detail type');

    const limit = clampInt(searchParams.get('limit'), 100, 1, 300);
    const offset = parseOffset(searchParams.get('offset'));
    const query = (searchParams.get('q') || '').trim();
    const projectParam = searchParams.get('project');
    const projectsParam = searchParams.get('projects');
    if (type === 'mapper-methods' && (projectParam || projectsParam)) {
      return badRequest(
        'Mapper methods are only available across all projects'
      );
    }
    const { projects, invalid } = parseProjectKeysParam(
      projectParam || projectsParam
    );
    if (invalid.length > 0)
      return badRequest(`Invalid project: ${invalid.join(',')}`);
    if (projectParam && projects && projects.length > 1)
      return badRequest('Only one project is supported by project');

    const project =
      projectParam && projects?.length === 1 ? projects[0] : undefined;
    const selectedProjects = projectsParam ? projects : undefined;
    const counts = selectedProjects
      ? getProjectCounts().filter((row) =>
          selectedProjects.includes(row.project)
        )
      : getProjectCounts();

    if (type === 'all') {
      const targetCounts = project
        ? counts.find((row) => row.project === project) || aggregateCounts([])
        : aggregateCounts(counts);
      const items = projectMetricItems(
        targetCounts,
        project,
        selectedProjects
      ).filter((item) =>
        matchesQuery(query, item.title, item.subtitle, item.badge, item.value)
      );
      return ok({
        type,
        project: project || null,
        projects: selectedProjects || null,
        query,
        total: items.length,
        items,
        limit,
        offset: 0,
      });
    }

    const scopeProjects = project
      ? [project]
      : selectedProjects || getProjectKeys();
    const { items, total } = projectEntityItems(
      type,
      scopeProjects,
      limit,
      offset,
      query
    );
    return ok({
      type,
      project: project || null,
      projects: project ? null : selectedProjects || null,
      query,
      total,
      items,
      limit,
      offset,
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to load dashboard details:', error);
    return fail(`Failed to load dashboard details: ${message}`);
  }
}
