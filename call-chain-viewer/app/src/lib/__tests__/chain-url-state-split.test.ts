import { describe, expect, it } from 'vitest';
import {
  parseChainUrlState,
  updateChainSearchParams,
} from '@/lib/chain-url-state';

describe('chain URL state: pseudocode and split views', () => {
  it('keeps existing tree/topology URLs working unchanged', () => {
    expect(
      parseChainUrlState(new URLSearchParams('view=tree&node=r0&nodeHash=h1'))
    ).toMatchObject({ view: 'tree', node: 'r0', nodeHash: 'h1' });
    expect(
      parseChainUrlState(new URLSearchParams('view=topology&node=r0.c0'))
    ).toMatchObject({ view: 'topology', node: 'r0.c0' });
  });

  it('parses the additive pseudocode view without touching split', () => {
    const state = parseChainUrlState(
      new URLSearchParams('view=pseudocode&node=r0')
    );
    expect(state.view).toBe('pseudocode');
    expect(state.split).toBeUndefined();
    expect(state.node).toBe('r0');
  });

  it('parses a split value that pairs pseudocode with tree or topology', () => {
    expect(
      parseChainUrlState(new URLSearchParams('split=pseudocode-tree')).split
    ).toBe('pseudocode-tree');
    expect(
      parseChainUrlState(new URLSearchParams('split=pseudocode-topology')).split
    ).toBe('pseudocode-topology');
  });

  it('never overloads view with split values and rejects unknown values', () => {
    const overloaded = parseChainUrlState(
      new URLSearchParams('view=pseudocode-tree')
    );
    expect(overloaded.view).toBeUndefined();
    expect(overloaded.split).toBeUndefined();
    expect(
      parseChainUrlState(new URLSearchParams('split=tree-topology')).split
    ).toBeUndefined();
    expect(
      parseChainUrlState(new URLSearchParams('split=banana')).split
    ).toBeUndefined();
  });

  it('round-trips split through updateChainSearchParams', () => {
    const withSplit = updateChainSearchParams(new URLSearchParams('view=tree'), {
      split: 'pseudocode-tree',
    });
    expect(withSplit.get('split')).toBe('pseudocode-tree');
    expect(withSplit.get('view')).toBe('tree');

    const cleared = updateChainSearchParams(withSplit, { split: null });
    expect(cleared.get('split')).toBeNull();
    expect(cleared.get('view')).toBe('tree');
  });

  it('round-trips the pseudocode view without disturbing split', () => {
    const params = updateChainSearchParams(
      new URLSearchParams('split=pseudocode-topology'),
      { view: 'pseudocode' }
    );
    expect(params.get('view')).toBe('pseudocode');
    expect(params.get('split')).toBe('pseudocode-topology');
  });
});
