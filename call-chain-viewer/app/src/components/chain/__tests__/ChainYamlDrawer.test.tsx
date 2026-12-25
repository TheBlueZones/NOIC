// @vitest-environment jsdom

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ChainYamlDrawer } from '@/components/chain/ChainYamlDrawer';
import type { CallChainDoc } from '@/types/dsl';

const document: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:post',
    path: '/orders',
    handler: 'OrderController#create',
    file: 'OrderController.java:1-10',
  },
  chain: [],
};

afterEach(() => {
  vi.restoreAllMocks();
});

function DrawerHarness({ onClose }: { onClose: () => void }) {
  const [open, setOpen] = useState(false);

  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        查看 YAML
      </button>
      <ChainYamlDrawer
        open={open}
        document={document}
        onClose={() => {
          onClose();
          setOpen(false);
        }}
      />
    </>
  );
}

describe('ChainYamlDrawer', () => {
  it('copies, downloads, and closes the current document without mutating it', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const createObjectURL = vi.fn(() => 'blob:chain');
    const revokeObjectURL = vi.fn();
    Object.defineProperties(URL, {
      createObjectURL: { configurable: true, value: createObjectURL },
      revokeObjectURL: { configurable: true, value: revokeObjectURL },
    });
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);

    render(<ChainYamlDrawer open document={document} onClose={onClose} />);

    expect(screen.getByRole('dialog', { name: '调用链 YAML' })).toBeInTheDocument();
    expect(screen.getByText(/handler: OrderController#create/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '复制 YAML' }));
    expect(writeText).toHaveBeenCalledWith(expect.stringContaining('OrderController#create'));
    expect(screen.getByText('已复制')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '下载 YAML' }));
    expect(createObjectURL).toHaveBeenCalledOnce();
    expect(revokeObjectURL).toHaveBeenCalledWith('blob:chain');
    await user.click(screen.getByRole('button', { name: '关闭 YAML' }));
    expect(onClose).toHaveBeenCalledOnce();
    expect(document.entry.handler).toBe('OrderController#create');
  });

  it('closes with Escape only while open', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { rerender } = render(
      <ChainYamlDrawer open={false} document={document} onClose={onClose} />,
    );
    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();
    rerender(<ChainYamlDrawer open document={document} onClose={onClose} />);
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('focuses the close action, traps Tab in both directions, and restores the opener after Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<DrawerHarness onClose={onClose} />);

    const opener = screen.getByRole('button', { name: '查看 YAML' });
    await user.click(opener);

    const close = screen.getByRole('button', { name: '关闭 YAML' });
    const copy = screen.getByRole('button', { name: '复制 YAML' });
    const download = screen.getByRole('button', { name: '下载 YAML' });
    expect(close).toHaveFocus();

    await user.tab();
    expect(copy).toHaveFocus();
    await user.tab();
    expect(download).toHaveFocus();
    await user.tab();
    expect(close).toHaveFocus();
    await user.tab({ shift: true });
    expect(download).toHaveFocus();

    await user.keyboard('{Escape}');

    expect(onClose).toHaveBeenCalledOnce();
    expect(
      screen.queryByRole('dialog', { name: '调用链 YAML' })
    ).not.toBeInTheDocument();
    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('closes from the backdrop and restores the opener', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<DrawerHarness onClose={onClose} />);

    const opener = screen.getByRole('button', { name: '查看 YAML' });
    await user.click(opener);
    const copy = screen.getByRole('button', { name: '复制 YAML' });
    copy.focus();
    expect(copy).toHaveFocus();

    fireEvent.mouseDown(
      screen.getByRole('dialog', { name: '调用链 YAML' })
    );

    expect(onClose).toHaveBeenCalledOnce();
    expect(
      screen.queryByRole('dialog', { name: '调用链 YAML' })
    ).not.toBeInTheDocument();
    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('falls back to legacy copy when the Clipboard API rejects', async () => {
    const user = userEvent.setup();
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error('denied')) },
    });
    const execCommand = vi.fn(() => true);
    Object.defineProperty(window.document, 'execCommand', {
      configurable: true,
      value: execCommand,
    });

    render(<ChainYamlDrawer open document={document} onClose={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: '复制 YAML' }));

    expect(execCommand).toHaveBeenCalledWith('copy');
    expect(await screen.findByRole('status')).toHaveTextContent('已复制');
  });

  it('reports a copy failure instead of leaving an unhandled rejection', async () => {
    const user = userEvent.setup();
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error('denied')) },
    });
    Object.defineProperty(window.document, 'execCommand', {
      configurable: true,
      value: vi.fn(() => false),
    });

    render(<ChainYamlDrawer open document={document} onClose={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: '复制 YAML' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('复制失败');
    expect(screen.queryByText('已复制')).not.toBeInTheDocument();
  });
});
