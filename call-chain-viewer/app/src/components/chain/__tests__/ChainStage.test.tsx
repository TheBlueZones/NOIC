// @vitest-environment jsdom

import { act, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { ChainStage, resolveStageMode } from '@/components/chain/ChainStage';

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  });
  act(() => window.dispatchEvent(new Event('resize')));
}

function renderStage(
  overrides: Partial<React.ComponentProps<typeof ChainStage>> = {}
) {
  return render(
    <ChainStage
      view="tree"
      split={undefined}
      tree={<div>树内容</div>}
      topology={<div>拓扑内容</div>}
      pseudocode={<div>伪代码内容</div>}
      {...overrides}
    />
  );
}

beforeEach(() => setViewport(1440));

describe('resolveStageMode', () => {
  it('allows split only on wide viewports and keeps single view otherwise', () => {
    expect(resolveStageMode('tree', 'pseudocode-tree', 1440)).toBe('pseudocode-tree');
    expect(resolveStageMode('tree', 'pseudocode-topology', 1280)).toBe('pseudocode-topology');
    expect(resolveStageMode('tree', 'pseudocode-tree', 820)).toBe('single');
    expect(resolveStageMode('pseudocode', undefined, 1440)).toBe('single');
  });
});

describe('ChainStage', () => {
  it('renders the pseudocode pane while keeping tree hidden and inert and topology unmounted', () => {
    renderStage({ view: 'pseudocode' });

    const pseudocodeSurface = screen.getByTestId('chain-pseudocode-surface');
    const treeSurface = screen.getByTestId('chain-tree-surface');
    expect(pseudocodeSurface).not.toHaveAttribute('hidden');
    expect(treeSurface).toHaveAttribute('hidden');
    expect(treeSurface).toHaveAttribute('inert');
    expect(treeSurface).toHaveAttribute('aria-hidden', 'true');
    expect(screen.queryByTestId('chain-topology-surface')).not.toBeInTheDocument();
  });

  it('mounts the pseudocode pane lazily only after first use, then keeps it mounted', () => {
    const { rerender } = render(
      <ChainStage
        view="tree"
        split={undefined}
        tree={<div>树内容</div>}
        topology={<div>拓扑内容</div>}
        pseudocode={<div>伪代码内容</div>}
      />
    );
    expect(screen.queryByTestId('chain-pseudocode-surface')).not.toBeInTheDocument();

    rerender(
      <ChainStage
        view="pseudocode"
        split={undefined}
        tree={<div>树内容</div>}
        topology={<div>拓扑内容</div>}
        pseudocode={<div>伪代码内容</div>}
      />
    );
    expect(screen.getByTestId('chain-pseudocode-surface')).toBeInTheDocument();

    rerender(
      <ChainStage
        view="tree"
        split={undefined}
        tree={<div>树内容</div>}
        topology={<div>拓扑内容</div>}
        pseudocode={<div>伪代码内容</div>}
      />
    );
    const pseudocodeSurface = screen.getByTestId('chain-pseudocode-surface');
    expect(pseudocodeSurface).toHaveAttribute('hidden');
    expect(pseudocodeSurface).toHaveAttribute('inert');
  });

  it('shows both panes in split mode with shared content and keeps the third pane inert', () => {
    renderStage({ view: 'tree', split: 'pseudocode-tree' });

    const stage = screen.getByTestId('chain-pseudocode-surface').closest('[data-chain-stage]');
    expect(stage).toHaveAttribute('data-stage-mode', 'pseudocode-tree');
    expect(screen.getByTestId('chain-pseudocode-surface')).not.toHaveAttribute('hidden');
    expect(screen.getByTestId('chain-tree-surface')).not.toHaveAttribute('hidden');
    const topologySurface = screen.queryByTestId('chain-topology-surface');
    if (topologySurface) {
      expect(topologySurface).toHaveAttribute('hidden');
      expect(topologySurface).toHaveAttribute('inert');
    }
  });

  it('falls back to the single active view on narrow screens', () => {
    setViewport(820);
    renderStage({ view: 'tree', split: 'pseudocode-topology' });

    const stage = screen.getByTestId('chain-tree-surface').closest('[data-chain-stage]');
    expect(stage).toHaveAttribute('data-stage-mode', 'single');
    expect(screen.getByTestId('chain-tree-surface')).not.toHaveAttribute('hidden');
    expect(screen.getByTestId('chain-pseudocode-surface')).toHaveAttribute('hidden');
    expect(screen.getByTestId('chain-pseudocode-surface')).toHaveAttribute('inert');
  });
});
