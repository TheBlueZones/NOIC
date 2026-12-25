import {
  CHAIN_DOC,
  DASHBOARD_DATA,
  DASHBOARD_DETAILS,
  FAVORITES,
  IMPACT_DATA,
  METHOD_RESULT,
  PROJECTS,
  SYSTEM_PROMPT,
  TABLE_COLUMNS,
  TABLE_FLOW,
  TABLE_RELATIONS,
  TABLES,
  buildLargeChain,
} from './safe-data';

export interface FixtureResponse { status?: number; contentType?: string; body: object | string; }
export interface ApiOverrides { summaryStatus: number; }
export interface ApiFixtureRequest { method: string; url: URL; body?: unknown; }

function json(body: object, status?: number): FixtureResponse { return { body, status }; }
function bodyRecord(body: unknown): Record<string, unknown> { return typeof body === 'object' && body !== null ? body as Record<string, unknown> : {}; }

export function resolveApiFixture(request: ApiFixtureRequest, overrides: ApiOverrides): FixtureResponse | null {
  const { pathname, searchParams } = request.url;
  const method = request.method.toUpperCase();
  const body = bodyRecord(request.body);
  if (pathname === '/api/preferences' && method === 'GET') return json({ success: true, key: searchParams.get('key') ?? '', value: null });
  if (pathname === '/api/preferences' && method === 'POST') return json({ success: true, key: typeof body.key === 'string' ? body.key : '', value: typeof body.value === 'string' ? body.value : '' });
  if (pathname === '/api/projects' && method === 'GET') return json({ success: true, projects: PROJECTS });
  if (pathname === '/api/methods' && method === 'GET') return searchParams.get('q') ? json({ success: true, methods: [METHOD_RESULT], total: 1 }) : json({ success: true, methods: [], total: 0, projects: PROJECTS, stats: { controllers: 1, methods: 4, calls: 3 } });
  if (pathname === '/api/chain' && method === 'GET') {
    if (searchParams.get('format') === 'yaml') return { contentType: 'text/yaml', body: 'version: "1.0"\nentry:\n  handler: OrderController#create\n' };
    return json({ success: true, chain: searchParams.get('methodHash') === 'fixture-large-chain' ? buildLargeChain() : CHAIN_DOC });
  }
  if (pathname === '/api/summary' && method === 'POST') return overrides.summaryStatus === 200 ? json({ success: true, summary: CHAIN_DOC.summary }) : json({ success: false, error: '脱敏摘要服务不可用' }, overrides.summaryStatus);
  if (pathname === '/api/method-info' && method === 'GET') return json({ success: true, info: { tag: 'rpc:dubbo[payment]', description: '调用支付服务', funcDesc: '支付' } });
  if (pathname === '/api/method-info' && method === 'PUT') return json({ success: true, updated: true });
  if (pathname === '/api/api-info' && method === 'GET') return json({ success: true, info: { action: '创建订单', description: '订单创建入口' } });
  if (pathname === '/api/api-info' && method === 'PUT') return json({ success: true, updated: true });
  if (pathname === '/api/favorites' && method === 'GET') return json({ success: true, favorites: FAVORITES });
  if (pathname === '/api/favorites' && method === 'POST') return json({ success: true, added: true });
  if (pathname === '/api/favorites' && method === 'DELETE') return json({ success: true, deleted: true });
  if (pathname === '/api/impact' && method === 'GET') return json(IMPACT_DATA);
  if (pathname === '/api/tables' && method === 'GET') return json({ success: true, tables: TABLES });
  if (pathname === '/api/tables/search' && method === 'GET') return json({ success: true, tableMatches: TABLES, columnMatches: [] });
  const tableMatch = pathname.match(/^\/api\/tables\/([^/]+)$/);
  if (tableMatch && method === 'GET') return json({ success: true, columns: TABLE_COLUMNS });
  if (tableMatch && method === 'PUT') return json({ success: true, updated: true });
  if (/^\/api\/tables\/[^/]+\/flow$/.test(pathname) && method === 'GET') return json({ success: true, ...TABLE_FLOW });
  if (/^\/api\/tables\/[^/]+\/relations$/.test(pathname) && method === 'GET') return json({ success: true, ...TABLE_RELATIONS });
  if (pathname === '/api/dashboard' && method === 'GET') return json(DASHBOARD_DATA);
  if (pathname === '/api/dashboard/details' && method === 'GET') return json({ ...DASHBOARD_DETAILS, type: searchParams.get('type') ?? DASHBOARD_DETAILS.type, project: searchParams.get('project') ?? DASHBOARD_DETAILS.project, query: searchParams.get('q') ?? '', limit: Number(searchParams.get('limit') ?? DASHBOARD_DETAILS.limit), offset: Number(searchParams.get('offset') ?? DASHBOARD_DETAILS.offset) });
  if (pathname === '/api/prompts' && method === 'GET') return json({ success: true, data: { systemPrompt: SYSTEM_PROMPT, snippets: [] } });
  if (pathname === '/api/prompts' && method === 'POST') return json({ success: true, data: { systemPrompt: searchParams.get('reset') === 'true' ? SYSTEM_PROMPT : typeof body.systemPrompt === 'string' ? body.systemPrompt : SYSTEM_PROMPT, snippets: [] } });
  return null;
}
