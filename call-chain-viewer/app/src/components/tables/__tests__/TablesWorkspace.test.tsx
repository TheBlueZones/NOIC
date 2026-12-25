// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TablesWorkspace } from '@/components/tables/TablesWorkspace';

vi.mock('@/components/workbench/WorkbenchDataProvider', () => ({
  useWorkbenchData: () => ({
    projects: [{ key: 'order-core', label: 'Order Core' }],
    stats: null,
    presets: [],
    loading: false,
    error: null,
    getPreference: vi.fn(() => null),
    setPreference: vi.fn(),
    savePresets: vi.fn(),
    refresh: vi.fn(),
  }),
}));

let failNextPut = false;
let pendingPutResponses: Promise<Response>[] = [];
const fetchMock = vi.fn(
  async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);

    if (url.startsWith('/api/preferences?')) {
      return new Response(JSON.stringify({ success: true, value: null }));
    }
    if (url.startsWith('/api/tables?')) {
      return new Response(
        JSON.stringify({
          success: true,
          tables: [
            {
              tableName: 't_order',
              project: 'order-core',
              description: '订单',
              entityClass: 'OrderEntity',
              mapperClass: 'OrderMapper',
            },
            {
              tableName: 't_order_item',
              project: 'order-core',
              description: '订单明细',
              entityClass: 'OrderItemEntity',
              mapperClass: 'OrderItemMapper',
            },
          ],
        })
      );
    }
    if (url.includes('/flow')) {
      return new Response(
        JSON.stringify({
          table: 't_order',
          project: 'order-core',
          operations: { select: [], insert: [], update: [], delete: [] },
          stats: {
            selectCount: 0,
            insertCount: 0,
            updateCount: 0,
            deleteCount: 0,
            totalEntries: 0,
          },
        })
      );
    }
    if (url.includes('/relations')) {
      return new Response(
        JSON.stringify({
          table: 't_order',
          project: 'order-core',
          relations: [],
          stats: { total: 0, sqlJoinCount: 0, columnHintCount: 0 },
        })
      );
    }
    if (url.startsWith('/api/tables/') && init?.method === 'PUT') {
      if (pendingPutResponses.length > 0) {
        const response = pendingPutResponses.shift();
        if (!response) throw new Error('Missing pending PUT response');
        return response;
      }
      if (failNextPut) {
        failNextPut = false;
        return new Response(
          JSON.stringify({ success: false, error: 'fixture failure' }),
          { status: 500 }
        );
      }
      return new Response(JSON.stringify({ success: true }));
    }
    if (url.includes('/api/tables/t_order')) {
      return new Response(
        JSON.stringify({
          success: true,
          columns: [{ name: 'order_id', comment: '订单 ID' }],
        })
      );
    }
    throw new Error(`Unexpected test request: ${url}`);
  }
);

describe('TablesWorkspace', () => {
  beforeEach(() => {
    Object.defineProperty(window, 'innerWidth', {
      configurable: true,
      value: 1440,
    });
    act(() => window.dispatchEvent(new Event('resize')));
    failNextPut = false;
    pendingPutResponses = [];
    fetchMock.mockClear();
    vi.stubGlobal('fetch', fetchMock);
  });

  it('selects a table, preserves all three modes, and exposes table evidence', async () => {
    const user = userEvent.setup();
    render(<TablesWorkspace initialTable="t_order" />);

    expect(
      await screen.findByRole('heading', { name: 't_order' })
    ).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: '字段信息' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(
      screen.getByRole('complementary', { name: '证据检查器' })
    ).toHaveTextContent('OrderMapper');

    await user.click(screen.getByRole('tab', { name: '数据流向' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(expect.stringContaining('/flow'))
    );
    await user.click(screen.getByRole('tab', { name: '关联表' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        expect.stringContaining('/relations')
      )
    );

    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(
      screen.getByRole('textbox', { name: '表说明' }),
      '订单主表'
    );
    await user.click(screen.getByRole('button', { name: '保存表说明' }));
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/tables/t_order',
      expect.objectContaining({
        method: 'PUT',
        body: JSON.stringify({
          project: 'order-core',
          description: '订单主表',
        }),
      })
    );

    await user.click(screen.getByRole('tab', { name: '字段信息' }));
    await user.click(screen.getByRole('button', { name: '编辑字段 order_id' }));
    await user.clear(
      screen.getByRole('textbox', { name: '字段 order_id 说明' })
    );
    await user.type(
      screen.getByRole('textbox', { name: '字段 order_id 说明' }),
      '订单主键'
    );
    await user.click(screen.getByRole('button', { name: '保存字段 order_id' }));
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/tables/t_order',
      expect.objectContaining({
        method: 'PUT',
        body: JSON.stringify({
          project: 'order-core',
          columns: [{ name: 'order_id', comment: '订单主键' }],
        }),
      })
    );
  });

  it('keeps the draft and never reports success after a failed table update', async () => {
    const user = userEvent.setup();
    render(<TablesWorkspace initialTable="t_order" />);

    await screen.findByRole('heading', { name: 't_order' });
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(
      screen.getByRole('textbox', { name: '表说明' }),
      '失败后保留'
    );
    failNextPut = true;
    await user.click(screen.getByRole('button', { name: '保存表说明' }));

    expect(await screen.findByText('保存失败，请重试')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: '表说明' })).toHaveValue(
      '失败后保留'
    );
    expect(screen.queryByText('保存成功')).not.toBeInTheDocument();
  });

  it('discards an unsaved description draft when switching tables', async () => {
    const user = userEvent.setup();
    render(<TablesWorkspace initialTable="t_order" />);

    await screen.findByRole('heading', { name: 't_order' });
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(
      screen.getByRole('textbox', { name: '表说明' }),
      '旧表草稿'
    );

    await user.click(
      screen.getByRole('button', { name: /t_order_item/ })
    );

    expect(
      await screen.findByRole('heading', { name: 't_order_item' })
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('textbox', { name: '表说明' })
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    expect(screen.getByRole('textbox', { name: '表说明' })).toHaveValue(
      '订单明细'
    );
    await user.click(screen.getByRole('button', { name: '保存表说明' }));

    expect(fetchMock).toHaveBeenCalledWith(
      '/api/tables/t_order_item',
      expect.objectContaining({
        method: 'PUT',
        body: JSON.stringify({
          project: 'order-core',
          description: '订单明细',
        }),
      })
    );
  });

  it('keeps the newly selected table active when an earlier save finishes', async () => {
    const user = userEvent.setup();
    let resolvePut: ((response: Response) => void) | undefined;
    pendingPutResponses = [new Promise<Response>((resolve) => {
      resolvePut = resolve;
    })];
    render(<TablesWorkspace initialTable="t_order" />);

    await screen.findByRole('heading', { name: 't_order' });
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(
      screen.getByRole('textbox', { name: '表说明' }),
      '保存中的订单表'
    );
    await user.click(screen.getByRole('button', { name: '保存表说明' }));
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/tables/t_order',
        expect.objectContaining({ method: 'PUT' })
      )
    );

    await user.click(
      screen.getByRole('button', { name: /t_order_item/ })
    );
    expect(
      await screen.findByRole('heading', { name: 't_order_item' })
    ).toBeInTheDocument();

    resolvePut?.(new Response(JSON.stringify({ success: true })));

    await waitFor(() =>
      expect(
        screen.getByRole('heading', { name: 't_order_item' })
      ).toBeInTheDocument()
    );
    expect(screen.queryByText('保存成功')).not.toBeInTheDocument();
  });

  it('serializes saves for the same table so an older request cannot win after an ABA switch', async () => {
    const user = userEvent.setup();
    let resolveFirst: ((response: Response) => void) | undefined;
    let resolveSecond: ((response: Response) => void) | undefined;
    pendingPutResponses = [
      new Promise<Response>((resolve) => {
        resolveFirst = resolve;
      }),
      new Promise<Response>((resolve) => {
        resolveSecond = resolve;
      }),
    ];
    render(<TablesWorkspace initialTable="t_order" />);

    await screen.findByRole('heading', { name: 't_order' });
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(screen.getByRole('textbox', { name: '表说明' }), '旧值');
    await user.click(screen.getByRole('button', { name: '保存表说明' }));
    await waitFor(() =>
      expect(
        fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT')
      ).toHaveLength(1)
    );

    await user.click(screen.getByRole('button', { name: /t_order_item/ }));
    await user.click(screen.getByRole('button', { name: 't_order订单' }));
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(screen.getByRole('textbox', { name: '表说明' }), '新值');
    await user.click(screen.getByRole('button', { name: '保存表说明' }));

    expect(
      fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT')
    ).toHaveLength(1);

    resolveFirst?.(new Response(JSON.stringify({ success: true })));
    await waitFor(() =>
      expect(
        fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT')
      ).toHaveLength(2)
    );
    resolveSecond?.(new Response(JSON.stringify({ success: true })));

    expect(await screen.findByText('order-core · 新值')).toBeInTheDocument();
    expect(screen.queryByText('order-core · 旧值')).not.toBeInTheDocument();
  });

  it('applies queued description and column patches without dropping either field', async () => {
    const user = userEvent.setup();
    let resolveDescription: ((response: Response) => void) | undefined;
    let resolveColumn: ((response: Response) => void) | undefined;
    pendingPutResponses = [
      new Promise<Response>((resolve) => {
        resolveDescription = resolve;
      }),
      new Promise<Response>((resolve) => {
        resolveColumn = resolve;
      }),
    ];
    render(<TablesWorkspace initialTable="t_order" />);

    await screen.findByRole('heading', { name: 't_order' });
    await user.click(screen.getByRole('button', { name: '编辑表说明' }));
    await user.clear(screen.getByRole('textbox', { name: '表说明' }));
    await user.type(
      screen.getByRole('textbox', { name: '表说明' }),
      '新的表说明'
    );
    await user.click(screen.getByRole('button', { name: '保存表说明' }));

    await user.click(screen.getByRole('button', { name: /t_order_item/ }));
    await user.click(screen.getByRole('button', { name: 't_order订单' }));
    await user.click(screen.getByRole('button', { name: '编辑字段 order_id' }));
    await user.clear(
      screen.getByRole('textbox', { name: '字段 order_id 说明' })
    );
    await user.type(
      screen.getByRole('textbox', { name: '字段 order_id 说明' }),
      '新的字段说明'
    );
    await user.click(screen.getByRole('button', { name: '保存字段 order_id' }));

    resolveDescription?.(new Response(JSON.stringify({ success: true })));
    await waitFor(() =>
      expect(
        fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT')
      ).toHaveLength(2)
    );
    resolveColumn?.(new Response(JSON.stringify({ success: true })));

    expect(
      await screen.findByText('order-core · 新的表说明')
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '编辑字段 order_id' })
    ).toHaveTextContent('新的字段说明');
  });
});
