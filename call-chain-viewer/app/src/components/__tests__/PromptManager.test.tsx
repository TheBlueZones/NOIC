// @vitest-environment jsdom

import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PromptManager } from '@/components/PromptManager';

const INITIAL_DATA = {
  systemPrompt: 'Initial system prompt.',
  snippets: [
    { id: 'snippet-1', label: 'Initial label', content: 'Initial content' },
  ],
};

const UPDATED_DATA = {
  systemPrompt: INITIAL_DATA.systemPrompt,
  snippets: [
    { id: 'snippet-1', label: 'Retried label', content: 'Retried content' },
  ],
};

const fetchMock = vi.fn();

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((promiseResolve) => {
    resolve = promiseResolve;
  });
  return { promise, resolve };
}

function response(body: object, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function mockPromptApi(postResults: Array<Response | Error>) {
  let postIndex = 0;
  fetchMock.mockImplementation(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) !== '/api/prompts') {
        throw new Error(`Unexpected request: ${String(input)}`);
      }
      if (!init?.method) {
        return response({ success: true, data: INITIAL_DATA });
      }
      if (init.method !== 'POST') {
        throw new Error(`Unexpected method: ${init.method}`);
      }
      const result = postResults[postIndex++];
      if (result instanceof Error) throw result;
      if (!result) throw new Error('Missing POST fixture');
      return result;
    }
  );
}

function mockPromptLoads(getResults: Array<Response | Promise<Response> | Error>) {
  let getIndex = 0;
  fetchMock.mockImplementation(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) !== '/api/prompts') {
        throw new Error(`Unexpected request: ${String(input)}`);
      }
      if (init?.method) {
        throw new Error(`Unexpected method: ${init.method}`);
      }
      const result = getResults[getIndex++];
      if (result instanceof Error) throw result;
      if (!result) throw new Error('Missing GET fixture');
      return result;
    }
  );
}

async function openEditedSnippet() {
  const user = userEvent.setup();
  render(<PromptManager />);

  await user.click(screen.getByRole('button', { name: '常用提示词' }));
  await screen.findByText('Initial label');
  await user.click(screen.getByRole('button', { name: '编辑' }));

  const label = screen.getByPlaceholderText('例如：解释代码');
  const content = screen.getByPlaceholderText('输入详细的提示词内容...');
  await user.clear(label);
  await user.type(label, 'Retried label');
  await user.clear(content);
  await user.type(content, 'Retried content');

  return { user, label, content };
}

describe('PromptManager', () => {
  beforeEach(() => {
    fetchMock.mockReset();
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('ignores a stale load response after the popover closes and reopens', async () => {
    const firstLoad = deferred<Response>();
    const secondLoad = deferred<Response>();
    mockPromptLoads([firstLoad.promise, secondLoad.promise]);
    const user = userEvent.setup();
    render(<PromptManager />);

    const trigger = screen.getByRole('button', { name: '常用提示词' });
    await user.click(trigger);
    expect(fetchMock).toHaveBeenCalledTimes(1);
    await user.click(trigger);
    await user.click(trigger);
    expect(fetchMock).toHaveBeenCalledTimes(2);

    await act(async () => {
      secondLoad.resolve(response({ success: true, data: UPDATED_DATA }));
      await secondLoad.promise;
    });
    expect(await screen.findByText('Retried label')).toBeInTheDocument();

    await act(async () => {
      firstLoad.resolve(response({ success: true, data: INITIAL_DATA }));
      await firstLoad.promise;
    });
    expect(screen.getByText('Retried label')).toBeInTheDocument();
    expect(screen.queryByText('Initial label')).not.toBeInTheDocument();
  });

  it('shows an HTTP load failure and retries without pretending the list is empty', async () => {
    mockPromptLoads([
      response({ success: false, error: '提示词加载失败' }, 500),
      response({ success: true, data: INITIAL_DATA }),
    ]);
    const user = userEvent.setup();
    render(<PromptManager />);

    await user.click(screen.getByRole('button', { name: '常用提示词' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      '提示词加载失败'
    );
    expect(screen.queryByText('暂无常用提示词')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '重试加载' }));

    expect(await screen.findByText('Initial label')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows a network load failure instead of an empty-list state', async () => {
    mockPromptLoads([new Error('网络中断')]);
    const user = userEvent.setup();
    render(<PromptManager />);

    await user.click(screen.getByRole('button', { name: '常用提示词' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('网络中断');
    expect(screen.queryByText('暂无常用提示词')).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '重试加载' })
    ).toBeInTheDocument();
  });

  it('copies a snippet through its native button with the Enter key', async () => {
    mockPromptApi([]);
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, 'writeText');
    render(<PromptManager />);

    await user.click(screen.getByRole('button', { name: '常用提示词' }));
    await screen.findByText('Initial label');
    const copyButton = screen.getByRole('button', {
      name: '复制提示词：Initial label',
    });

    copyButton.focus();
    await user.keyboard('{Enter}');

    expect(writeText).toHaveBeenCalledWith('Initial content');
    expect(screen.getByText('已复制')).toBeInTheDocument();
  });

  it('reports a rejected clipboard write without claiming the snippet was copied', async () => {
    mockPromptApi([]);
    const user = userEvent.setup();
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(
      new Error('clipboard denied')
    );
    render(<PromptManager />);

    await user.click(screen.getByRole('button', { name: '常用提示词' }));
    await screen.findByText('Initial label');
    await user.click(
      screen.getByRole('button', { name: '复制提示词：Initial label' })
    );

    expect(await screen.findByRole('alert')).toHaveTextContent('复制失败');
    expect(screen.queryByText('已复制')).not.toBeInTheDocument();
  });

  it('keeps edit and delete actions visible while keyboard focus is inside them', async () => {
    mockPromptApi([]);
    const user = userEvent.setup();
    render(<PromptManager />);

    await user.click(screen.getByRole('button', { name: '常用提示词' }));
    await screen.findByText('Initial label');
    const editButton = screen.getByRole('button', { name: '编辑' });
    const deleteButton = screen.getByRole('button', { name: '删除' });

    editButton.focus();
    expect(editButton).toHaveFocus();
    expect(editButton.parentElement).toHaveClass(
      'group-focus-within:opacity-100'
    );

    await user.tab();
    expect(deleteButton).toHaveFocus();
  });

  it('keeps the draft after HTTP failure and retries it successfully', async () => {
    mockPromptApi([
      response({ success: true, data: INITIAL_DATA }, 500),
      response({ success: true, data: UPDATED_DATA }),
    ]);
    const { user, label, content } = await openEditedSnippet();

    await user.click(screen.getByRole('button', { name: '保存' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(
      '保存失败，请重试'
    );
    expect(label).toHaveValue('Retried label');
    expect(content).toHaveValue('Retried content');

    await user.click(screen.getByRole('button', { name: '保存' }));

    expect(await screen.findByText('Retried label')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('keeps the draft and shows the business error from a successful HTTP response', async () => {
    mockPromptApi([response({ success: false, error: '业务校验失败' })]);
    const { user, label, content } = await openEditedSnippet();

    await user.click(screen.getByRole('button', { name: '保存' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('业务校验失败');
    expect(label).toHaveValue('Retried label');
    expect(content).toHaveValue('Retried content');
  });

  it('keeps the draft and shows the network rejection', async () => {
    mockPromptApi([new Error('网络中断')]);
    const { user, label, content } = await openEditedSnippet();

    await user.click(screen.getByRole('button', { name: '保存' }));

    expect(await screen.findByRole('alert')).toHaveTextContent('网络中断');
    expect(label).toHaveValue('Retried label');
    expect(content).toHaveValue('Retried content');
  });
});
