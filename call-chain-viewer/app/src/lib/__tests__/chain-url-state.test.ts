import { describe, expect, it } from 'vitest';
import { parseChainUrlState, updateChainSearchParams } from '@/lib/chain-url-state';

describe('chain URL state', () => {
  it('accepts supported values and preserves route identity params', () => {
    const state = parseChainUrlState(new URLSearchParams(
      'project=gateway&uri=a%23b&view=topology&q= pay &node=r0.c1&nodeHash=h1&panel=yaml&evidence=pinned',
    ));
    expect(state).toEqual({
      view: 'topology', query: 'pay', node: 'r0.c1', nodeHash: 'h1', panel: 'yaml', evidence: 'pinned',
    });

    const current = new URLSearchParams('project=gateway&uri=a%23b&view=topology&panel=yaml');
    const next = updateChainSearchParams(current, { view: 'tree', panel: null });
    expect(next.toString()).toBe('project=gateway&uri=a%23b&view=tree');
    expect(current.toString()).toBe('project=gateway&uri=a%23b&view=topology&panel=yaml');
  });

  it('ignores invalid values and uses the first duplicate parameter', () => {
    expect(parseChainUrlState(new URLSearchParams('view=bad&view=tree&panel=debug&evidence=drawer'))).toEqual({
      view: undefined, query: '', node: undefined, nodeHash: undefined, panel: undefined, evidence: undefined,
    });
  });

  it('round-trips encoded route context without manual decoding', () => {
    const current = new URLSearchParams();
    current.set('project', 'gateway');
    current.set('uri', '/orders#new?x=1 + 中文%');
    current.append('keep', 'first');
    current.append('keep', 'second');
    const next = updateChainSearchParams(current, { q: '订单', node: 'r0.c0' });

    expect(next.get('uri')).toBe('/orders#new?x=1 + 中文%');
    expect(next.getAll('keep')).toEqual(['first', 'second']);
    expect(next.get('q')).toBe('订单');
    expect(next.get('node')).toBe('r0.c0');
  });

  it('deletes empty values and normalizes modified duplicates', () => {
    const current = new URLSearchParams('q=old&q=stale&project=gateway');
    const next = updateChainSearchParams(current, { q: '  ', nodeHash: null });
    expect(next.get('q')).toBeNull();
    expect(next.getAll('q')).toEqual([]);
    expect(next.toString()).toBe('project=gateway');
  });

  it('removes evidence without mutating the current parameters', () => {
    const current = new URLSearchParams(
      'project=gateway&view=tree&evidence=pinned&node=r0',
    );
    const next = updateChainSearchParams(current, { evidence: null });

    expect(next.toString()).toBe('project=gateway&view=tree&node=r0');
    expect(current.get('evidence')).toBe('pinned');
  });
});
