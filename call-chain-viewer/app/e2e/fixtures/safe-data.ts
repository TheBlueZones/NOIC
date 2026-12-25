export const PROJECTS = [
  { key: 'gateway', label: 'Gateway' },
  { key: 'order-core', label: 'Order Core' },
  { key: 'payment', label: 'Payment' },
];

export const METHOD_RESULT = {
  project: 'gateway', methodHash: 'fixture-order-create', simpleClassName: 'OrderController', methodName: 'create',
  className: 'demo.OrderController', fullMethod: 'demo.OrderController:create(java.lang.String)', returnType: 'demo.Order',
  showUri: 'POST /orders', annotationName: 'PostMapping', action: '创建订单', description: '创建订单并调用支付服务', entryType: 'http' as const,
};

export const CHAIN_DOC = {
  version: '1.0', entry: { type: 'http:post', path: '/orders', handler: 'OrderController#create', file: 'OrderController.java:20-40', methodHash: 'fixture-order-create' },
  chain: [{ call: 'OrderService#submit', fullMethod: 'demo.OrderService:submit(java.lang.String)', type: 'internal', file: 'OrderService.java:30-70', methodHash: 'fixture-order-submit', desc: '提交订单', children: [{ call: 'PaymentFacade#pay', fullMethod: 'demo.PaymentFacade:pay(java.lang.String)', type: 'rpc:dubbo[payment]', file: 'PaymentFacade.java:10-20', methodHash: 'fixture-payment-pay', desc: '调用支付服务', children: [{ call: 'OrderMapper#insert', fullMethod: 'demo.OrderMapper:insert(demo.Order)', type: 'db:insert t_order', file: 'OrderMapper.java:8-12', methodHash: 'fixture-order-insert', desc: '写入订单表' }] }] }],
  summary: '订单入口经过订单服务和支付 RPC，最终写入 t_order。',
};

export function buildLargeChain(size = 10_000) {
  return { ...CHAIN_DOC, entry: { ...CHAIN_DOC.entry, methodHash: 'fixture-large-chain' }, chain: Array.from({ length: size }, (_, index) => ({ call: `SyntheticService#step${index}`, fullMethod: `demo.SyntheticService:step${index}()`, type: index % 50 === 0 ? 'rpc:http:get' : 'internal', file: `SyntheticService.java:${index + 1}-${index + 2}`, methodHash: `fixture-large-${index}`, desc: `脱敏节点 ${index}` })) };
}

export const IMPACT_DATA = { success: true, targets: [{ methodHash: 'fixture-order-submit', simpleClassName: 'OrderService', methodName: 'submit', project: 'order-core' }], entries: [{ entryType: 'http', methodHash: 'fixture-order-create', simpleClassName: 'OrderController', methodName: 'create', fullMethod: 'demo.OrderController:create(java.lang.String)', showUri: 'POST /orders', path: ['OrderController#create', 'OrderService#submit'], project: 'gateway', confidence: 'confirmed' }], crossProjectEntries: [{ entryType: 'dubbo', methodHash: 'fixture-payment-pay', simpleClassName: 'PaymentFacade', methodName: 'pay', fullMethod: 'demo.PaymentFacade:pay(java.lang.String)', showUri: 'PaymentFacade#pay', path: ['PaymentFacade#pay', 'OrderService#submit'], project: 'payment', crossProjectHop: 'payment -> order-core', confidence: 'confirmed' }], potentialEntries: [{ entryType: 'job', methodHash: 'fixture-order-retry', simpleClassName: 'OrderRetryJob', methodName: 'execute', fullMethod: 'demo.OrderRetryJob:execute()', showUri: 'order-retry', path: ['OrderRetryJob#execute'], project: 'order-core', jobName: 'order-retry', confidence: 'potential', reason: '仅存在候选反向路径' }], stats: { targetCount: 1, totalEntries: 3, httpCount: 1, dubboCount: 1, jobCount: 1, potentialCount: 1, projectsAffected: ['gateway', 'payment', 'order-core'] } };
export const TABLES = [{ tableName: 't_order', project: 'order-core', description: '订单', entityClass: 'OrderEntity', mapperClass: 'OrderMapper' }, { tableName: 't_order_item', project: 'order-core', description: '订单明细', entityClass: 'OrderItemEntity', mapperClass: 'OrderItemMapper' }];
export const TABLE_COLUMNS = [{ name: 'order_id', comment: '订单 ID' }, { name: 'status', comment: '订单状态' }];
export const TABLE_FLOW = { table: 't_order', project: 'order-core', operations: { select: [], insert: [{ mapperClassName: 'OrderMapper', mapperMethodName: 'insert', methodHash: 'fixture-order-insert', entries: [{ entryType: 'http', methodHash: 'fixture-order-create', simpleClassName: 'OrderController', methodName: 'create', fullMethod: 'demo.OrderController:create(java.lang.String)', showUri: 'POST /orders', project: 'gateway' }] }], update: [], delete: [] }, stats: { selectCount: 0, insertCount: 1, updateCount: 0, deleteCount: 0, totalEntries: 1 } };
export const TABLE_RELATIONS = { table: 't_order', project: 'order-core', relations: [{ relatedTable: 't_order_item', relationType: 'sql_join', detail: 't_order.order_id = t_order_item.order_id', extra: 'fixture SQL join', count: 1 }], stats: { total: 1, sqlJoinCount: 1, columnHintCount: 0 } };
export const DASHBOARD_DATA = { success: true, projects: [{ project: 'order-core', controllers: 4, methods: 120, calls: 360, tables: 8, jobTasks: 2, dubboProviders: 3, dubboConsumers: 5 }], totals: { controllers: 4, methods: 120, calls: 360, tables: 8, jobTasks: 2, dubboProviders: 3, dubboConsumers: 5, mapperMethods: 20 }, dependencies: [], tableHotspots: [], deepestChains: [] };
export const DASHBOARD_DETAILS = { success: true, type: 'methods', project: 'order-core', projects: null, query: '', total: 30, limit: 20, offset: 0, items: [{ id: 'fixture-order-submit', title: 'OrderService#submit', project: 'order-core', badge: 'internal', href: '/chain/fixture-order-submit?project=order-core' }] };
export const FAVORITES = [{ id: 'fav-chain', type: 'chain', title: 'OrderController#create', subtitle: 'gateway', href: '/chain/fixture-order-create?project=gateway', created_at: 1 }, { id: 'fav-table', type: 'table', title: 't_order', subtitle: 'order-core', href: '/tables?table=t_order', created_at: 2 }];
export const SYSTEM_PROMPT = 'Summarize only supplied fixture evidence.';
