import { describe, expect, it } from 'vitest';
import {
  normalizeCallChain,
  patchEntry,
  patchNodeByInstanceId,
  resolveChainSelection,
} from '@/lib/chain-model';
import type { CallChainDoc, CallNode } from '@/types/dsl';

function call(callName: string, type: CallNode['type'], methodHash: string): CallNode {
  return {
    call: callName,
    type,
    methodHash,
    file: `${callName.split('#')[0]}.java:10-20`,
    desc: callName,
  };
}

describe('normalizeCallChain', () => {
  it('assigns deterministic occurrence IDs across children and condition branches', () => {
    const repeated = call('SharedService#load', 'internal', 'same-hash');
    const root = call('OrderService#create', 'internal', 'root-hash');
    root.children = [repeated];
    root.condition = {
      type: 'if',
      expression: 'request.isPaid()',
      branches: [
        { label: 'paid', children: [call('SharedService#load', 'internal', 'same-hash')] },
      ],
    };
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:post',
        path: '/orders',
        handler: 'OrderController#create',
        file: 'OrderController.java:20-40',
        methodHash: 'entry-hash',
      },
      chain: [root],
    };

    const model = normalizeCallChain(doc, { project: 'gateway' });

    expect(model.entry.instanceId).toBe('entry');
    expect(model.entry.childInstanceIds).toEqual(['r0']);
    expect(model.instancesById.get('r0')?.childInstanceIds).toEqual([
      'r0.b0.c0',
      'r0.c0',
    ]);
    expect(model.instancesByMethodHash.get('same-hash')).toEqual([
      'r0.b0.c0',
      'r0.c0',
    ]);
    expect(model.preorderIds).toEqual(['entry', 'r0', 'r0.b0.c0', 'r0.c0']);
  });

  it('inherits target project only after an explicit Dubbo boundary', () => {
    const dubbo = call(
      'PaymentFacade#pay',
      'rpc:dubbo[payment]' as CallNode['type'],
      'rpc-hash',
    );
    dubbo.children = [call('PaymentService#submit', 'internal', 'service-hash')];
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:post',
        path: '/pay',
        handler: 'PayController#pay',
        file: 'PayController.java',
      },
      chain: [dubbo],
    };

    const model = normalizeCallChain(doc, { project: 'gateway' });
    const rpc = model.instancesById.get('r0');
    const service = model.instancesById.get('r0.c0');

    expect(rpc?.kind).toBe('call');
    if (rpc?.kind !== 'call') throw new Error('Expected a call instance');
    expect(rpc?.sourceProject).toBe('gateway');
    expect(rpc?.targetProject).toBe('payment');
    expect(rpc.node.type).toBe('rpc:dubbo[payment]');
    expect(service?.sourceProject).toBe('payment');
    expect(rpc?.evidence.rpc).toEqual({
      status: 'available',
      value: { protocol: 'dubbo', source: 'gateway', target: 'payment' },
      source: 'type_parser',
    });
  });

  it('keeps plain Dubbo evidence available without inventing a target project', () => {
    const dubbo = call(
      'PaymentFacade#pay',
      'rpc:dubbo' as CallNode['type'],
      'plain-rpc-hash',
    );
    dubbo.children = [call('PaymentService#submit', 'internal', 'plain-service-hash')];
    const model = normalizeCallChain(
      {
        version: '1.0',
        entry: {
          type: 'http:post',
          path: '/pay',
          handler: 'PayController#pay',
          file: 'PayController.java',
        },
        chain: [dubbo],
      },
      { project: 'gateway' },
    );

    const rpc = model.instancesById.get('r0');
    expect(rpc?.kind).toBe('call');
    if (rpc?.kind !== 'call') throw new Error('Expected a call instance');
    expect(rpc?.evidence.rpc.status).toBe('available');
    expect(rpc?.targetProject).toBeUndefined();
    expect(model.instancesById.get('r0.c0')?.sourceProject).toBe('gateway');
  });

  it('distinguishes missing database evidence from irrelevant evidence', () => {
    const table = call(
      'OrderMapper#insert',
      'db:insert t_order' as CallNode['type'],
      'mapper-hash',
    );
    const internal = call('OrderService#validate', 'internal', 'service-hash');
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:post',
        path: '/orders',
        handler: 'OrderController#create',
        file: 'OrderController.java',
      },
      chain: [table, internal],
    };

    const model = normalizeCallChain(doc, { project: 'order-core' });

    expect(model.instancesById.get('r0')?.evidence.table).toEqual({
      status: 'available',
      value: { operation: 'insert', name: 't_order' },
      source: 'type_parser',
    });
    const tableInstance = model.instancesById.get('r0');
    expect(tableInstance?.kind === 'call' ? tableInstance.node.type : undefined).toBe(
      'db:insert t_order',
    );
    expect(model.instancesById.get('r0')?.evidence.sql.status).toBe('unavailable');
    expect(model.instancesById.get('r1')?.evidence.table.status).toBe('not_applicable');
    expect(model.instancesById.get('r1')?.evidence.sql.status).toBe('not_applicable');
    expect(model.instancesById.get('r1')?.evidence.termination.status).toBe('unavailable');
  });

  it('returns a detached deeply frozen snapshot with non-mutable map views', () => {
    const child = call('OrderMapper#insert', 'db:insert t_order' as CallNode['type'], 'child-hash');
    const root = call('OrderService#create', 'internal', 'root-hash');
    root.children = [child];
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:post',
        path: '/orders',
        handler: 'OrderController#create',
        file: 'OrderController.java',
      },
      chain: [root],
    };

    const model = normalizeCallChain(doc, { project: 'order-core' });
    const rootInstance = model.instancesById.get('r0');
    const childInstance = model.instancesById.get('r0.c0');
    expect(rootInstance?.kind).toBe('call');
    expect(childInstance?.kind).toBe('call');
    if (rootInstance?.kind !== 'call' || childInstance?.kind !== 'call') {
      throw new Error('Expected call instances');
    }

    doc.entry.handler = 'ChangedController#create';
    root.call = 'ChangedService#create';
    child.call = 'ChangedMapper#insert';

    expect(model.entry.entry.handler).toBe('OrderController#create');
    expect(rootInstance.node.call).toBe('OrderService#create');
    expect(childInstance.node.call).toBe('OrderMapper#insert');

    expect(Object.isFrozen(model.entry)).toBe(true);
    expect(Object.isFrozen(model.entry.entry)).toBe(true);
    expect(Object.isFrozen(rootInstance)).toBe(true);
    expect(Object.isFrozen(rootInstance.node)).toBe(true);
    expect(Object.isFrozen(rootInstance.evidence)).toBe(true);
    expect(Object.isFrozen(rootInstance.evidence.method)).toBe(true);
    expect(Object.isFrozen(model.roots)).toBe(true);
    expect(Object.isFrozen(model.preorderIds)).toBe(true);
    expect(Object.isFrozen(rootInstance.childInstanceIds)).toBe(true);
    expect(Object.isFrozen(model.instancesByMethodHash.get('root-hash'))).toBe(true);

    expect(() => {
      (rootInstance.node as CallNode).call = 'MutatedService#create';
    }).toThrow(TypeError);
    expect(() => {
      (model.roots as string[]).push('r9');
    }).toThrow(TypeError);
    expect(() => {
      (rootInstance.childInstanceIds as string[]).push('r0.c9');
    }).toThrow(TypeError);
    expect('set' in model.instancesById).toBe(false);
    expect(() => {
      (model.instancesById as unknown as Map<string, unknown>).set('r9', rootInstance);
    }).toThrow(TypeError);
  });

  it('rejects malformed RPC prefixes and treats a blank DB table as unavailable', () => {
    const dubbox = call('InvalidFacade#call', 'rpc:dubbox' as CallNode['type'], 'dubbox-hash');
    dubbox.children = [call('InternalService#run', 'internal', 'internal-hash')];
    const httpGetting = call(
      'InvalidHttpClient#get',
      'rpc:http:getting' as CallNode['type'],
      'http-hash',
    );
    const blankTable = call(
      'OrderMapper#select',
      'db:select   ' as CallNode['type'],
      'blank-table-hash',
    );
    const model = normalizeCallChain(
      {
        version: '1.0',
        entry: {
          type: 'http:get',
          path: '/orders',
          handler: 'OrderController#list',
          file: 'OrderController.java',
        },
        chain: [dubbox, httpGetting, blankTable],
      },
      { project: 'gateway' },
    );

    const invalidDubbo = model.instancesById.get('r0');
    const invalidHttp = model.instancesById.get('r1');
    const database = model.instancesById.get('r2');
    expect(invalidDubbo?.evidence.rpc.status).toBe('not_applicable');
    expect(invalidDubbo?.kind === 'call' ? invalidDubbo.targetProject : undefined).toBeUndefined();
    expect(model.instancesById.get('r0.c0')?.sourceProject).toBe('gateway');
    expect(invalidHttp?.evidence.rpc.status).toBe('not_applicable');
    expect(database?.evidence.table).toEqual({
      status: 'unavailable',
      reason: '数据库调用未提供表名',
      expectedSource: 'type_parser',
    });
    expect(database?.evidence.sql.status).toBe('unavailable');
    expect(database?.kind === 'call' ? database.node.type : undefined).toBe('db:select   ');
  });

  it('restores selection only when the occurrence identity is safe', () => {
    const first = call('SharedService#load', 'internal', 'same-hash');
    const second = call('SharedService#load', 'internal', 'same-hash');
    const unique = call(
      'OrderMapper#insert',
      'db:insert' as CallNode['type'],
      'unique-hash',
    );
    const model = normalizeCallChain(
      {
        version: '1.0',
        entry: {
          type: 'http:post',
          path: '/orders',
          handler: 'OrderController#create',
          file: 'OrderController.java',
        },
        chain: [first, second, unique],
      },
      { project: 'order-core' },
    );

    expect(resolveChainSelection(model)).toEqual({
      instanceId: 'entry',
      reason: 'default',
    });
    expect(resolveChainSelection(model, 'r2', 'unique-hash')).toEqual({
      instanceId: 'r2',
      reason: 'exact',
    });
    expect(resolveChainSelection(model, 'removed', 'unique-hash')).toEqual({
      instanceId: 'r2',
      reason: 'hash_fallback',
    });
    expect(resolveChainSelection(model, 'removed', 'same-hash')).toEqual({
      instanceId: null,
      reason: 'ambiguous',
    });
    expect(resolveChainSelection(model, 'removed')).toEqual({
      instanceId: null,
      reason: 'missing',
    });
  });

  it('patches one repeated occurrence and the entry without mutating the source', () => {
    const first = call('SharedService#load', 'internal', 'same-hash');
    const second = call('SharedService#load', 'internal', 'same-hash');
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:get',
        path: '/orders',
        handler: 'OrderController#list',
        file: 'OrderController.java',
      },
      chain: [first, second],
    };

    const next = patchNodeByInstanceId(doc, 'r1', {
      desc: '读取订单详情',
      funcDesc: '查订单',
    });
    const entryNext = patchEntry(next, { description: '订单查询入口' });

    expect(doc.chain[1].desc).toBe('SharedService#load');
    expect(next).not.toBe(doc);
    expect(next.chain).not.toBe(doc.chain);
    expect(next.chain[0]).toBe(doc.chain[0]);
    expect(next.chain[1]).not.toBe(doc.chain[1]);
    expect(next.chain[0].desc).toBe('SharedService#load');
    expect(next.chain[1].desc).toBe('读取订单详情');
    expect(patchNodeByInstanceId(doc, 'r0', { desc: 'SharedService#load' })).toBe(doc);
    expect(patchNodeByInstanceId(doc, 'entry', { desc: 'ignored' })).toBe(doc);
    expect(entryNext.entry.description).toBe('订单查询入口');
    expect(entryNext.chain).toBe(next.chain);
    expect(patchEntry(entryNext, { description: '订单查询入口' })).toBe(entryNext);
  });

  it('patches a condition occurrence with path sharing and returns the source for a missing ID', () => {
    const root = call('OrderService#create', 'internal', 'root-hash');
    const paid = call('PaymentService#submit', 'internal', 'paid-hash');
    const unpaid = call('AuditService#record', 'internal', 'unpaid-hash');
    const ordinary = call('OrderMapper#insert', 'db:insert' as CallNode['type'], 'db-hash');
    root.condition = {
      type: 'if',
      expression: 'request.isPaid()',
      branches: [
        { label: 'paid', children: [paid] },
        { label: 'unpaid', children: [unpaid] },
      ],
    };
    root.children = [ordinary];
    const doc: CallChainDoc = {
      version: '1.0',
      entry: {
        type: 'http:post',
        path: '/orders',
        handler: 'OrderController#create',
        file: 'OrderController.java',
      },
      chain: [root],
    };

    const next = patchNodeByInstanceId(doc, 'r0.b0.c0', { desc: '提交支付' });

    expect(next).not.toBe(doc);
    expect(next.chain[0]).not.toBe(root);
    expect(next.chain[0].condition).not.toBe(root.condition);
    expect(next.chain[0].condition?.branches[0]).not.toBe(root.condition.branches[0]);
    expect(next.chain[0].condition?.branches[0].children[0].desc).toBe('提交支付');
    expect(next.chain[0].condition?.branches[1]).toBe(root.condition.branches[1]);
    expect(next.chain[0].children).toBe(root.children);
    expect(paid.desc).toBe('PaymentService#submit');
    expect(patchNodeByInstanceId(doc, 'missing', { desc: 'x' })).toBe(doc);
  });
});
