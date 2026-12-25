// @vitest-environment jsdom

import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PromptsWorkspace } from '@/components/prompts/PromptsWorkspace';

const fetchMock = vi.fn();

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

describe('PromptsWorkspace', () => {
  beforeEach(() => {
    fetchMock.mockReset();
    fetchMock.mockImplementation(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url === '/api/prompts' && !init?.method) {
          return new Response(
            JSON.stringify({
              success: true,
              data: { systemPrompt: 'Initial prompt.' },
            })
          );
        }
        if (url === '/api/prompts' && init?.method === 'POST') {
          return new Response(
            JSON.stringify({
              success: true,
              data: { systemPrompt: 'Use only supplied evidence.' },
            })
          );
        }
        if (url === '/api/prompts?reset=true' && init?.method === 'POST') {
          return new Response(
            JSON.stringify({
              success: true,
              data: { systemPrompt: 'Default prompt.' },
            })
          );
        }
        throw new Error(`Unexpected request: ${url}`);
      }
    );
    vi.stubGlobal('fetch', fetchMock);
  });

  it('tracks a dirty prompt, saves only after an ok response, and asks before reset', async () => {
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    const editor = await screen.findByRole('textbox', { name: '系统提示词' });
    await user.clear(editor);
    await user.type(editor, 'Use only supplied evidence.');
    expect(screen.getByText('有未保存更改')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '保存提示词' }));
    expect(await screen.findByText('保存成功')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '恢复默认提示词' }));
    expect(
      screen.getByRole('dialog', { name: '确认恢复默认提示词' })
    ).toBeInTheDocument();
  });

  it('switches the evidence inspector to the selected tab', async () => {
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    await screen.findByRole('textbox', { name: '系统提示词' });
    await user.click(
      screen.getByRole('button', { name: '打开证据检查器' })
    );
    const detailsTab = screen.getByRole('tab', { name: '详情' });
    await user.click(detailsTab);

    expect(detailsTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('修改在保存成功后才生效。')).toBeInTheDocument();
    expect(
      screen.queryByText('系统提示词仅影响本地摘要生成。')
    ).not.toBeInTheDocument();
  });

  it('does not show success when saving receives a non-ok response', async () => {
    fetchMock.mockImplementation(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/prompts' && !init?.method) {
          return new Response(
            JSON.stringify({
              success: true,
              data: { systemPrompt: 'Initial prompt.' },
            })
          );
        }
        return new Response(
          JSON.stringify({ success: false, error: 'fixture failure' }),
          { status: 500 }
        );
      }
    );
    const user = userEvent.setup();
    render(<PromptsWorkspace />);
    const editor = await screen.findByRole('textbox', { name: '系统提示词' });
    await user.type(editor, ' changed');
    await user.click(screen.getByRole('button', { name: '保存提示词' }));
    expect(await screen.findByText('fixture failure')).toBeInTheDocument();
    expect(screen.queryByText('保存成功')).not.toBeInTheDocument();
  });

  it('does not expose an empty editor when the initial prompt load fails, and can retry', async () => {
    let loadCount = 0;
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) !== '/api/prompts' || init?.method) {
          throw new Error(`Unexpected request: ${String(input)}`);
        }
        loadCount += 1;
        if (loadCount === 1) {
          return Promise.resolve(
            new Response(
              JSON.stringify({ success: false, error: '加载失败' }),
              { status: 500 }
            )
          );
        }
        return Promise.resolve(
          new Response(
            JSON.stringify({
              success: true,
              data: { systemPrompt: 'Recovered prompt.' },
            })
          )
        );
      }
    );
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    expect(await screen.findByText('加载失败')).toBeInTheDocument();
    expect(
      screen.queryByRole('textbox', { name: '系统提示词' })
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '保存提示词' })
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '重试加载' }));

    expect(
      await screen.findByRole('textbox', { name: '系统提示词' })
    ).toHaveValue('Recovered prompt.');
  });

  it('locks the editor and conflicting actions while a save is pending', async () => {
    const pendingSave = deferred<Response>();
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/prompts' && !init?.method) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                success: true,
                data: { systemPrompt: 'Initial prompt.' },
              })
            )
          );
        }
        if (String(input) === '/api/prompts' && init?.method === 'POST')
          return pendingSave.promise;
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    const editor = await screen.findByRole('textbox', { name: '系统提示词' });
    await user.type(editor, ' changed');
    await user.click(screen.getByRole('button', { name: '保存提示词' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/prompts',
        expect.objectContaining({ method: 'POST' })
      )
    );

    expect(editor).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存提示词' })).toBeDisabled();
    expect(
      screen.getByRole('button', { name: '恢复默认提示词' })
    ).toBeDisabled();

    await act(async () => {
      pendingSave.resolve(
        new Response(
          JSON.stringify({
            success: true,
            data: { systemPrompt: 'Saved prompt.' },
          })
        )
      );
      await Promise.resolve();
    });
  });

  it('does not let a delayed save overwrite a newer draft', async () => {
    const pendingSave = deferred<Response>();
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/prompts' && !init?.method) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                success: true,
                data: { systemPrompt: 'Initial prompt.' },
              })
            )
          );
        }
        if (String(input) === '/api/prompts' && init?.method === 'POST')
          return pendingSave.promise;
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    const editor = await screen.findByRole('textbox', { name: '系统提示词' });
    await user.clear(editor);
    await user.type(editor, 'Saved snapshot.');
    await user.click(screen.getByRole('button', { name: '保存提示词' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/prompts',
        expect.objectContaining({ method: 'POST' })
      )
    );
    fireEvent.change(editor, { target: { value: 'Newer draft.' } });

    await act(async () => {
      pendingSave.resolve(
        new Response(
          JSON.stringify({
            success: true,
            data: { systemPrompt: 'Saved canonical value.' },
          })
        )
      );
      await Promise.resolve();
    });

    expect(editor).toHaveValue('Newer draft.');
    expect(screen.getByText('有未保存更改')).toBeInTheDocument();
  });

  it('provides a keyboard-cancellable reset modal and restores opener focus', async () => {
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    await screen.findByRole('textbox', { name: '系统提示词' });
    const resetButton = screen.getByRole('button', { name: '恢复默认提示词' });
    await user.click(resetButton);
    const dialog = screen.getByRole('dialog', { name: '确认恢复默认提示词' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');

    await user.keyboard('{Escape}');

    expect(
      screen.queryByRole('dialog', { name: '确认恢复默认提示词' })
    ).not.toBeInTheDocument();
    expect(resetButton).toHaveFocus();
  });

  it('opens reset confirmation through the native dialog API when available', async () => {
    const originalShowModal = Object.getOwnPropertyDescriptor(
      HTMLDialogElement.prototype,
      'showModal'
    );
    const showModal = vi.fn(function showModal(this: HTMLDialogElement) {
      this.open = true;
    });
    Object.defineProperty(HTMLDialogElement.prototype, 'showModal', {
      configurable: true,
      value: showModal,
    });

    try {
      const user = userEvent.setup();
      render(<PromptsWorkspace />);

      await screen.findByRole('textbox', { name: '系统提示词' });
      await user.click(screen.getByRole('button', { name: '恢复默认提示词' }));

      await waitFor(() => expect(showModal).toHaveBeenCalledTimes(1));
    } finally {
      if (originalShowModal) {
        Object.defineProperty(
          HTMLDialogElement.prototype,
          'showModal',
          originalShowModal
        );
      } else {
        Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
      }
    }
  });

  it('synchronizes reset modal state after explicit cancellation', async () => {
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    await screen.findByRole('textbox', { name: '系统提示词' });
    const resetButton = screen.getByRole('button', { name: '恢复默认提示词' });
    await user.click(resetButton);
    expect(
      screen.getByRole('dialog', { name: '确认恢复默认提示词' })
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '取消' }));

    expect(
      screen.queryByRole('dialog', { name: '确认恢复默认提示词' })
    ).not.toBeInTheDocument();
    expect(resetButton).toHaveFocus();
  });

  it('locks the editor and save action while a reset is pending', async () => {
    const pendingReset = deferred<Response>();
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/prompts' && !init?.method) {
          return Promise.resolve(
            new Response(
              JSON.stringify({
                success: true,
                data: { systemPrompt: 'Initial prompt.' },
              })
            )
          );
        }
        if (
          String(input) === '/api/prompts?reset=true' &&
          init?.method === 'POST'
        )
          return pendingReset.promise;
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const user = userEvent.setup();
    render(<PromptsWorkspace />);

    const editor = await screen.findByRole('textbox', { name: '系统提示词' });
    await user.click(screen.getByRole('button', { name: '恢复默认提示词' }));
    await user.click(screen.getByRole('button', { name: '确认恢复' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/prompts?reset=true',
        expect.objectContaining({ method: 'POST' })
      )
    );

    expect(editor).toBeDisabled();
    expect(screen.getByRole('button', { name: '保存提示词' })).toBeDisabled();
    expect(
      screen.getByRole('button', { name: '恢复默认提示词' })
    ).toBeDisabled();

    await act(async () => {
      pendingReset.resolve(
        new Response(
          JSON.stringify({
            success: true,
            data: { systemPrompt: 'Default prompt.' },
          })
        )
      );
      await Promise.resolve();
    });
  });
});
