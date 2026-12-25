// @vitest-environment jsdom

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { PresetModal } from '@/components/PresetModal';
import type { Preset } from '@/hooks/usePresets';

const presets: Preset[] = [
  { id: 'gateway', name: '网关排查', projects: ['gateway'] },
  { id: 'orders', name: '订单排查', projects: ['orders'] },
];

const projects = [
  { key: 'gateway', label: 'Gateway' },
  { key: 'orders', label: 'Orders' },
];

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function PresetModalHarness() {
  const [open, setOpen] = useState(false);

  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        打开预设管理
      </button>
      {open ? (
        <PresetModal
          presets={presets}
          allProjects={projects}
          onSave={vi.fn()}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}

async function openModal() {
  const user = userEvent.setup();
  render(<PresetModalHarness />);
  const opener = screen.getByRole('button', { name: '打开预设管理' });
  await user.click(opener);
  return { user, opener };
}

describe('PresetModal', () => {
  it('opens as a labelled modal dialog and moves focus to its close button', async () => {
    await openModal();

    const dialog = screen.getByRole('dialog', { name: '预设管理' });
    expect(dialog.tagName).toBe('DIALOG');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(
      screen.getByRole('button', { name: '关闭预设管理' })
    ).toHaveFocus();
  });

  it('closes with Escape and restores focus to the opener', async () => {
    const { user, opener } = await openModal();

    expect(screen.getByRole('dialog', { name: '预设管理' })).toBeInTheDocument();
    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: '预设管理' })
      ).not.toBeInTheDocument();
      expect(opener).toHaveFocus();
    });
  });

  it('wraps Tab focus inside the modal', async () => {
    const { user } = await openModal();
    const first = screen.getByRole('button', { name: '新建预设' });
    const last = screen.getByRole('button', { name: '保存全部' });

    last.focus();
    await user.tab();
    expect(first).toHaveFocus();

    await user.tab({ shift: true });
    expect(last).toHaveFocus();
  });

  it('allows a preset to be selected from the keyboard', async () => {
    const { user } = await openModal();
    const ordersPreset = screen.getByRole('button', { name: /订单排查/ });

    ordersPreset.focus();
    await user.keyboard('{Enter}');

    expect(screen.getByRole('textbox')).toHaveValue('订单排查');
    expect(ordersPreset).toHaveAttribute('aria-pressed', 'true');
  });

  it('prevents duplicate saves, reports rejection, preserves the draft, and allows retry', async () => {
    const user = userEvent.setup();
    const firstSave = deferred<void>();
    const onSave = vi
      .fn()
      .mockReturnValueOnce(firstSave.promise)
      .mockResolvedValueOnce(undefined);
    render(
      <PresetModal
        presets={presets}
        allProjects={projects}
        onSave={onSave}
        onClose={vi.fn()}
      />
    );

    const nameInput = screen.getByRole('textbox');
    await user.clear(nameInput);
    await user.type(nameInput, '保留的草稿');
    const saveButton = screen.getByRole('button', { name: '保存全部' });
    await user.click(saveButton);

    expect(onSave).toHaveBeenCalledTimes(1);
    expect(onSave).toHaveBeenCalledWith([
      { id: 'gateway', name: '保留的草稿', projects: ['gateway'] },
      presets[1],
    ]);
    expect(saveButton).toBeDisabled();
    expect(saveButton).toHaveAttribute('aria-busy', 'true');
    await user.click(saveButton);
    expect(onSave).toHaveBeenCalledTimes(1);

    await act(async () => {
      firstSave.reject(new Error('预设写入失败'));
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('预设写入失败');
    expect(screen.getByRole('dialog', { name: '预设管理' })).toBeInTheDocument();
    expect(nameInput).toHaveValue('保留的草稿');

    await user.click(screen.getByRole('button', { name: '保存全部' }));
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '保存全部' })).toBeEnabled();
  });

  it('blocks every close path while a save is pending', async () => {
    const user = userEvent.setup();
    const pendingSave = deferred<void>();
    const onClose = vi.fn();
    render(
      <PresetModal
        presets={presets}
        allProjects={projects}
        onSave={() => pendingSave.promise}
        onClose={onClose}
      />
    );

    await user.click(screen.getByRole('button', { name: '保存全部' }));
    const dialog = screen.getByRole('dialog', { name: '预设管理' });
    const closeButton = screen.getByRole('button', {
      name: '关闭预设管理',
    });

    expect(closeButton).toBeDisabled();
    await user.click(closeButton);
    await user.keyboard('{Escape}');
    fireEvent(dialog, new Event('cancel', { cancelable: true }));
    fireEvent.mouseDown(dialog.firstElementChild as HTMLElement);

    expect(onClose).not.toHaveBeenCalled();
    expect(dialog).toBeInTheDocument();

    await act(async () => {
      pendingSave.resolve();
    });
    await waitFor(() => expect(closeButton).toBeEnabled());
    await user.click(closeButton);
    expect(onClose).toHaveBeenCalledOnce();
  });
});
