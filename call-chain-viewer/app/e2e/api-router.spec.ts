import { test, expect } from '@playwright/test';
import {
  resolveApiFixture,
  type ApiFixtureRequest,
  type ApiOverrides,
  type FixtureResponse,
} from './fixtures/api-router';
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
} from './fixtures/safe-data';

interface RouteContract {
  name: string;
  request: ApiFixtureRequest;
  overrides?: ApiOverrides;
  expected: FixtureResponse;
}

const defaultOverrides: ApiOverrides = { summaryStatus: 200 };

function request(method: string, path: string, body?: unknown): ApiFixtureRequest {
  return { method, url: new URL(`http://fixture${path}`), body };
}

function jsonEnvelope(body: object, status?: number): FixtureResponse {
  return { body, status };
}

const declaredRouteContracts: RouteContract[] = [
  {
    name: 'GET /api/preferences',
    request: request('GET', '/api/preferences?key=ui.theme'),
    expected: jsonEnvelope({ success: true, key: 'ui.theme', value: null }),
  },
  {
    name: 'POST /api/preferences',
    request: request('POST', '/api/preferences', { key: 'ui.theme', value: 'dark' }),
    expected: jsonEnvelope({ success: true, key: 'ui.theme', value: 'dark' }),
  },
  {
    name: 'GET /api/projects',
    request: request('GET', '/api/projects'),
    expected: jsonEnvelope({ success: true, projects: PROJECTS }),
  },
  {
    name: 'GET /api/methods (initialization)',
    request: request('GET', '/api/methods'),
    expected: jsonEnvelope({
      success: true,
      methods: [],
      total: 0,
      projects: PROJECTS,
      stats: { controllers: 1, methods: 4, calls: 3 },
    }),
  },
  {
    name: 'GET /api/methods (search)',
    request: request('GET', '/api/methods?q=order&limit=50'),
    expected: jsonEnvelope({ success: true, methods: [METHOD_RESULT], total: 1 }),
  },
  {
    name: 'GET /api/chain',
    request: request('GET', '/api/chain?methodHash=fixture-order-create'),
    expected: jsonEnvelope({ success: true, chain: CHAIN_DOC }),
  },
  {
    name: 'GET /api/chain (large)',
    request: request('GET', '/api/chain?methodHash=fixture-large-chain'),
    expected: jsonEnvelope({ success: true, chain: buildLargeChain() }),
  },
  {
    name: 'GET /api/chain (yaml)',
    request: request('GET', '/api/chain?methodHash=fixture-order-create&format=yaml'),
    expected: {
      contentType: 'text/yaml',
      body: 'version: "1.0"\nentry:\n  handler: OrderController#create\n',
    },
  },
  {
    name: 'POST /api/summary (success)',
    request: request('POST', '/api/summary', { methodHash: 'fixture-order-create' }),
    expected: jsonEnvelope({ success: true, summary: CHAIN_DOC.summary }),
  },
  {
    name: 'POST /api/summary (503)',
    request: request('POST', '/api/summary', { methodHash: 'fixture-order-create' }),
    overrides: { summaryStatus: 503 },
    expected: jsonEnvelope({ success: false, error: '脱敏摘要服务不可用' }, 503),
  },
  {
    name: 'GET /api/method-info',
    request: request('GET', '/api/method-info?methodHash=fixture-order-submit'),
    expected: jsonEnvelope({
      success: true,
      info: { tag: 'rpc:dubbo[payment]', description: '调用支付服务', funcDesc: '支付' },
    }),
  },
  {
    name: 'PUT /api/method-info',
    request: request('PUT', '/api/method-info', {
      methodHash: 'fixture-order-submit',
      tag: 'rpc:dubbo[payment]',
    }),
    expected: jsonEnvelope({ success: true, updated: true }),
  },
  {
    name: 'GET /api/api-info',
    request: request('GET', '/api/api-info?methodHash=fixture-order-create'),
    expected: jsonEnvelope({
      success: true,
      info: { action: '创建订单', description: '订单创建入口' },
    }),
  },
  {
    name: 'PUT /api/api-info',
    request: request('PUT', '/api/api-info', {
      methodHash: 'fixture-order-create',
      action: '创建订单',
    }),
    expected: jsonEnvelope({ success: true, updated: true }),
  },
  {
    name: 'GET /api/favorites',
    request: request('GET', '/api/favorites'),
    expected: jsonEnvelope({ success: true, favorites: FAVORITES }),
  },
  {
    name: 'POST /api/favorites',
    request: request('POST', '/api/favorites', { id: 'fav-chain' }),
    expected: jsonEnvelope({ success: true, added: true }),
  },
  {
    name: 'DELETE /api/favorites',
    request: request('DELETE', '/api/favorites?id=fav-chain'),
    expected: jsonEnvelope({ success: true, deleted: true }),
  },
  {
    name: 'GET /api/impact',
    request: request('GET', '/api/impact?methodHash=fixture-order-submit'),
    expected: jsonEnvelope(IMPACT_DATA),
  },
  {
    name: 'GET /api/tables',
    request: request('GET', '/api/tables?project=order-core'),
    expected: jsonEnvelope({ success: true, tables: TABLES }),
  },
  {
    name: 'GET /api/tables/search',
    request: request('GET', '/api/tables/search?q=order&project=order-core'),
    expected: jsonEnvelope({ success: true, tableMatches: TABLES, columnMatches: [] }),
  },
  {
    name: 'GET /api/tables/<table>',
    request: request('GET', '/api/tables/t_order?project=order-core'),
    expected: jsonEnvelope({ success: true, columns: TABLE_COLUMNS }),
  },
  {
    name: 'PUT /api/tables/<table>',
    request: request('PUT', '/api/tables/t_order?project=order-core', { description: '订单' }),
    expected: jsonEnvelope({ success: true, updated: true }),
  },
  {
    name: 'GET /api/tables/<table>/flow',
    request: request('GET', '/api/tables/t_order/flow?project=order-core'),
    expected: jsonEnvelope({ success: true, ...TABLE_FLOW }),
  },
  {
    name: 'GET /api/tables/<table>/relations',
    request: request('GET', '/api/tables/t_order/relations?project=order-core'),
    expected: jsonEnvelope({ success: true, ...TABLE_RELATIONS }),
  },
  {
    name: 'GET /api/dashboard',
    request: request('GET', '/api/dashboard'),
    expected: jsonEnvelope(DASHBOARD_DATA),
  },
  {
    name: 'GET /api/dashboard/details',
    request: request('GET', '/api/dashboard/details'),
    expected: jsonEnvelope(DASHBOARD_DETAILS),
  },
  {
    name: 'GET /api/dashboard/details (filters)',
    request: request(
      'GET',
      '/api/dashboard/details?type=tables&project=gateway&q=order&limit=7&offset=14',
    ),
    expected: jsonEnvelope({
      ...DASHBOARD_DETAILS,
      type: 'tables',
      project: 'gateway',
      query: 'order',
      limit: 7,
      offset: 14,
    }),
  },
  {
    name: 'GET /api/prompts',
    request: request('GET', '/api/prompts'),
    expected: jsonEnvelope({
      success: true,
      data: { systemPrompt: SYSTEM_PROMPT, snippets: [] },
    }),
  },
  {
    name: 'POST /api/prompts',
    request: request('POST', '/api/prompts', { systemPrompt: 'Use only supplied evidence.' }),
    expected: jsonEnvelope({
      success: true,
      data: { systemPrompt: 'Use only supplied evidence.', snippets: [] },
    }),
  },
  {
    name: 'POST /api/prompts (reset)',
    request: request('POST', '/api/prompts?reset=true', {
      systemPrompt: 'This value must be ignored.',
    }),
    expected: jsonEnvelope({
      success: true,
      data: { systemPrompt: SYSTEM_PROMPT, snippets: [] },
    }),
  },
];

test.describe('fixture resolver declared route contracts', () => {
  for (const contract of declaredRouteContracts) {
    test(contract.name, () => {
      const actual = resolveApiFixture(
        contract.request,
        contract.overrides ?? defaultOverrides,
      );

      expect(actual).toStrictEqual(contract.expected);
    });
  }
});

test('fixture resolver returns null for undeclared method/path pairs', () => {
  const undeclaredRequests = [
    request('PATCH', '/api/preferences'),
    request('GET', '/api/summary'),
    request('POST', '/api/projects'),
    request('GET', '/api/not-declared'),
  ];

  for (const undeclaredRequest of undeclaredRequests) {
    expect(resolveApiFixture(undeclaredRequest, defaultOverrides)).toBeNull();
  }
});
