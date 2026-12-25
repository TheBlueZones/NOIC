// @vitest-environment jsdom

import { useState } from 'react';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import {
  ChainFilterPopover,
  resolveChainFilterPresentation,
} from '@/components/chain/ChainFilterPopover';

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', {
    configurable: true,
    value: width,
  });
  act(() => window.dispatchEvent(new Event('resize')));
}

function createCallbacks() {
  return {
    onQueryChange: vi.fn(),
    onIncludeTagsChange: vi.fn(),
    onExcludeTagsChange: vi.fn(),
    onKeyNodeOnlyChange: vi.fn(),
    onKeyNodeTagsChange: vi.fn(),
    onClearActiveFilters: vi.fn(),
    onExpandAll: vi.fn(),
    onCollapseAll: vi.fn(),
    onNextMatch: vi.fn(),
    onPreviousMatch: vi.fn(),
  };
}

type Callbacks = ReturnType<typeof createCallbacks>;

interface HarnessProps {
  callbacks: Callbacks;
  initialQuery?: string;
  initialIncludeTags?: ReadonlySet<string>;
  initialExcludeTags?: ReadonlySet<string>;
  initialKeyNodeOnly?: boolean;
  initialKeyNodeTags?: ReadonlySet<string>;
}

function Harness({
  callbacks,
  initialQuery = '',
  initialIncludeTags = new Set(),
  initialExcludeTags = new Set(),
  initialKeyNodeOnly = false,
  initialKeyNodeTags = new Set(['rpc:dubbo']),
}: HarnessProps) {
  const [query, setQuery] = useState(initialQuery);
  const [includeTags, setIncludeTags] = useState(initialIncludeTags);
  const [excludeTags, setExcludeTags] = useState(initialExcludeTags);
  const [keyNodeOnly, setKeyNodeOnly] = useState(initialKeyNodeOnly);
  const [keyNodeTags, setKeyNodeTags] = useState(initialKeyNodeTags);

  return (
    <ChainFilterPopover
      query={query}
      includeTags={includeTags}
      excludeTags={excludeTags}
      keyNodeOnly={keyNodeOnly}
      keyNodeTags={keyNodeTags}
      availableTags={['rpc:dubbo', 'db:insert']}
      currentMatchIndex={1}
      matchCount={4}
      onQueryChange={(next) => {
        setQuery(next);
        callbacks.onQueryChange(next);
      }}
      onIncludeTagsChange={(next) => {
        setIncludeTags(next);
        callbacks.onIncludeTagsChange(next);
      }}
      onExcludeTagsChange={(next) => {
        setExcludeTags(next);
        callbacks.onExcludeTagsChange(next);
      }}
      onKeyNodeOnlyChange={(next) => {
        setKeyNodeOnly(next);
        callbacks.onKeyNodeOnlyChange(next);
      }}
      onKeyNodeTagsChange={(next) => {
        setKeyNodeTags(next);
        callbacks.onKeyNodeTagsChange(next);
      }}
      onClearActiveFilters={() => {
        setQuery('');
        setIncludeTags(new Set());
        setExcludeTags(new Set());
        setKeyNodeOnly(false);
        callbacks.onClearActiveFilters();
      }}
      onExpandAll={callbacks.onExpandAll}
      onCollapseAll={callbacks.onCollapseAll}
      onNextMatch={callbacks.onNextMatch}
      onPreviousMatch={callbacks.onPreviousMatch}
    />
  );
}

describe('ChainFilterPopover', () => {
  it('resolves popover and drawer presentations at the 960px boundary', () => {
    expect(resolveChainFilterPresentation(960)).toBe('popover');
    expect(resolveChainFilterPresentation(820)).toBe('drawer');
  });

  it('opens a controlled popover and retains active chips after Escape', async () => {
    setViewport(960);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    render(<Harness callbacks={callbacks} />);

    const trigger = screen.getByRole('button', { name: '筛选调用链' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(
      screen.queryByRole('dialog', { name: '调用链筛选' })
    ).not.toBeInTheDocument();

    await user.click(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('searchbox', { name: '链内搜索' })).toHaveFocus();

    await user.click(
      screen.getByRole('checkbox', { name: '包含 rpc:dubbo' })
    );
    expect(callbacks.onIncludeTagsChange).toHaveBeenCalledWith(
      new Set(['rpc:dubbo'])
    );

    await user.keyboard('{Escape}');
    expect(trigger).toHaveFocus();
    expect(
      screen.getByRole('button', { name: '移除包含 rpc:dubbo' })
    ).toBeVisible();
  });

  it('emits controlled search, match, filter, and expansion callbacks without mutating sets', async () => {
    setViewport(960);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    const initialKeyNodeTags = new Set(['rpc:dubbo']);
    render(
      <Harness
        callbacks={callbacks}
        initialKeyNodeTags={initialKeyNodeTags}
      />
    );

    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    const search = screen.getByRole('searchbox', { name: '链内搜索' });
    await user.type(search, 'payment');
    expect(callbacks.onQueryChange).toHaveBeenLastCalledWith('payment');
    expect(screen.getByText('2/4')).toBeInTheDocument();

    await user.keyboard('{Enter}');
    expect(callbacks.onNextMatch).toHaveBeenCalledTimes(1);
    await user.keyboard('{Shift>}{Enter}{/Shift}');
    expect(callbacks.onPreviousMatch).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '仅关键节点' }));
    expect(callbacks.onKeyNodeOnlyChange).toHaveBeenCalledWith(true);
    await user.click(
      screen.getByRole('checkbox', { name: '排除 db:insert' })
    );
    expect(callbacks.onExcludeTagsChange).toHaveBeenCalledWith(
      new Set(['db:insert'])
    );
    expect(
      screen.getByRole('checkbox', { name: '包含 db:insert' })
    ).toBeDisabled();
    await user.click(
      screen.getByRole('checkbox', { name: '关键节点 db:insert' })
    );
    expect(callbacks.onKeyNodeTagsChange).toHaveBeenCalledWith(
      new Set(['rpc:dubbo', 'db:insert'])
    );
    expect(initialKeyNodeTags).toEqual(new Set(['rpc:dubbo']));

    await user.click(screen.getByRole('button', { name: '展开全部' }));
    await user.click(screen.getByRole('button', { name: '折叠全部' }));
    expect(callbacks.onExpandAll).toHaveBeenCalledTimes(1);
    expect(callbacks.onCollapseAll).toHaveBeenCalledTimes(1);
  });

  it('shows include/exclude conflicts and disables both conflicting choices', async () => {
    setViewport(960);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    render(
      <Harness
        callbacks={callbacks}
        initialIncludeTags={new Set(['db:insert'])}
        initialExcludeTags={new Set(['db:insert'])}
      />
    );

    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    expect(
      screen.getByText('同一标签不能同时包含和排除')
    ).toBeInTheDocument();
    expect(
      screen.getByRole('checkbox', { name: '包含 db:insert' })
    ).toBeDisabled();
    expect(
      screen.getByRole('checkbox', { name: '排除 db:insert' })
    ).toBeDisabled();
  });

  it('removes one active chip and clears active filters without changing configured key-node tags', async () => {
    setViewport(960);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    render(
      <Harness
        callbacks={callbacks}
        initialQuery="payment"
        initialIncludeTags={new Set(['rpc:dubbo'])}
        initialExcludeTags={new Set(['db:insert'])}
        initialKeyNodeOnly
        initialKeyNodeTags={new Set(['rpc:dubbo'])}
      />
    );

    await user.click(
      screen.getByRole('button', { name: '移除包含 rpc:dubbo' })
    );
    expect(callbacks.onIncludeTagsChange).toHaveBeenLastCalledWith(new Set());
    expect(
      screen.queryByRole('button', { name: '移除包含 rpc:dubbo' })
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '筛选调用链' }));
    await user.click(
      screen.getByRole('button', { name: '清除全部筛选' })
    );
    expect(callbacks.onClearActiveFilters).toHaveBeenCalledOnce();
    expect(callbacks.onKeyNodeTagsChange).not.toHaveBeenCalled();
    expect(
      screen.queryByRole('button', { name: '移除关键节点 rpc:dubbo' })
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole('checkbox', { name: '关键节点 rpc:dubbo' })
    ).toBeChecked();
  });

  it('closes a popover on outside click and restores trigger focus', async () => {
    setViewport(960);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    render(
      <div>
        <Harness callbacks={callbacks} />
        <button type="button">外部操作</button>
      </div>
    );

    const trigger = screen.getByRole('button', { name: '筛选调用链' });
    await user.click(trigger);
    fireEvent.mouseDown(screen.getByRole('button', { name: '外部操作' }));

    expect(
      screen.queryByRole('dialog', { name: '调用链筛选' })
    ).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('portals the drawer, isolates the background, traps focus, and retains filters after close', async () => {
    setViewport(820);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    const view = render(
      <div data-chain-workbench>
        <Harness
          callbacks={callbacks}
          initialIncludeTags={new Set(['rpc:dubbo'])}
        />
      </div>
    );
    const root = view.container.querySelector(
      '[data-chain-workbench]'
    ) as HTMLElement;
    const trigger = screen.getByRole('button', { name: '筛选调用链' });

    await user.click(trigger);
    const drawer = screen.getByRole('dialog', { name: '调用链筛选' });
    expect(drawer.parentElement).toBe(document.body);
    expect(root).not.toContainElement(drawer);
    expect(root.inert).toBe(true);
    expect(root).toHaveAttribute('aria-hidden', 'true');
    expect(drawer.inert).not.toBe(true);
    const close = screen.getByRole('button', { name: '关闭筛选' });
    await waitFor(() => expect(close).toHaveFocus());

    const clear = screen.getByRole('button', { name: '清除全部筛选' });
    clear.focus();
    fireEvent.keyDown(clear, { key: 'Tab' });
    expect(close).toHaveFocus();
    fireEvent.keyDown(close, { key: 'Tab', shiftKey: true });
    expect(clear).toHaveFocus();

    await user.keyboard('{Escape}');
    expect(root.inert).toBe(false);
    expect(root).not.toHaveAttribute('aria-hidden');
    expect(trigger).toHaveFocus();

    await user.click(trigger);
    expect(
      screen.getByRole('checkbox', { name: '包含 rpc:dubbo' })
    ).toBeChecked();
    await user.click(screen.getByRole('button', { name: '关闭筛选' }));
    expect(trigger).toHaveFocus();

    await user.click(trigger);
    fireEvent.mouseDown(
      screen.getByRole('dialog', { name: '调用链筛选' })
    );
    expect(
      screen.queryByRole('dialog', { name: '调用链筛选' })
    ).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });

  it('restores exact pre-existing background state on close and unmount', async () => {
    setViewport(820);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    const view = render(
      <div data-chain-workbench>
        <Harness callbacks={callbacks} />
      </div>
    );
    const root = view.container.querySelector(
      '[data-chain-workbench]'
    ) as HTMLElement;
    root.inert = true;
    const trigger = screen.getByRole('button', { name: '筛选调用链' });
    root.setAttribute('aria-hidden', 'legacy');

    await user.click(trigger);
    await user.keyboard('{Escape}');
    expect(root.inert).toBe(true);
    expect(root).toHaveAttribute('aria-hidden', 'legacy');

    await user.click(trigger);
    view.unmount();
    expect(root.inert).toBe(true);
    expect(root).toHaveAttribute('aria-hidden', 'legacy');
  });

  it('restores the background and keeps open intent and filters when resizing to popover', async () => {
    setViewport(820);
    const user = userEvent.setup();
    const callbacks = createCallbacks();
    const view = render(
      <div data-chain-workbench>
        <Harness
          callbacks={callbacks}
          initialQuery="payment"
          initialIncludeTags={new Set(['rpc:dubbo'])}
        />
      </div>
    );
    const root = view.container.querySelector(
      '[data-chain-workbench]'
    ) as HTMLElement;
    root.inert = false;
    const trigger = screen.getByRole('button', { name: '筛选调用链' });
    root.setAttribute('aria-hidden', 'legacy');
    await user.click(trigger);

    setViewport(960);

    const popover = await screen.findByRole('dialog', { name: '调用链筛选' });
    expect(popover.parentElement).toBe(document.body);
    expect(root).not.toContainElement(popover);
    expect(root.inert).toBe(false);
    expect(root).toHaveAttribute('aria-hidden', 'legacy');
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('searchbox', { name: '链内搜索' })).toHaveValue(
      'payment'
    );
    expect(
      screen.getByRole('checkbox', { name: '包含 rpc:dubbo' })
    ).toBeChecked();
    await waitFor(() =>
      expect(screen.getByRole('searchbox', { name: '链内搜索' })).toHaveFocus()
    );
    expect(callbacks.onQueryChange).not.toHaveBeenCalled();
    expect(callbacks.onIncludeTagsChange).not.toHaveBeenCalled();
    expect(callbacks.onExcludeTagsChange).not.toHaveBeenCalled();
    expect(callbacks.onKeyNodeOnlyChange).not.toHaveBeenCalled();
    expect(callbacks.onKeyNodeTagsChange).not.toHaveBeenCalled();
  });
});
