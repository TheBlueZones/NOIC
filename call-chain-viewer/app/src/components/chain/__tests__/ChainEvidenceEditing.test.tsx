// @vitest-environment jsdom

import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ChainEvidenceContent } from '@/components/chain/ChainEvidenceContent';
import { normalizeCallChain } from '@/lib/chain-model';
import type { CallChainDoc } from '@/types/dsl';

const document: CallChainDoc = {
  version: '1.0',
  entry: {
    type: 'http:post',
    path: '/orders',
    handler: 'OrderController#create',
    file: 'OrderController.java:1-10',
    methodHash: 'entry-hash',
    funcDesc: '创建订单',
    description: '订单创建入口',
  },
  chain: [{
    call: 'PaymentFacade#pay',
    type: 'rpc:dubbo[payment]' as never,
    file: 'PaymentFacade.java:1-10',
    methodHash: 'rpc-hash',
    funcDesc: '支付',
    desc: '支付请求',
  }],
};

function renderDetails(instanceId = 'r0', onDocumentChange = vi.fn()) {
  const model = normalizeCallChain(document, { project: 'gateway' });
  return {
    onDocumentChange,
    ...render(
      <ChainEvidenceContent
        tab="details"
        instance={model.instancesById.get(instanceId) ?? null}
        model={model}
        ide="cursor"
        document={document}
        onDocumentChange={onDocumentChange}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError={null}
        onGenerateSummary={vi.fn()}
      />,
    ),
  };
}

afterEach(() => vi.unstubAllGlobals());

describe('ChainEvidenceContent editing', () => {
  it('persists a call-instance edit transactionally and patches only after the API accepts it', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ success: true }),
    });
    vi.stubGlobal('fetch', fetchMock);
    const { onDocumentChange } = renderDetails();

    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    await user.clear(screen.getByLabelText('功能名称'));
    await user.type(screen.getByLabelText('功能名称'), '提交支付');
    await user.selectOptions(screen.getByLabelText('标签'), 'rpc:dubbo[payment]');
    await user.clear(screen.getByLabelText('描述'));
    await user.type(screen.getByLabelText('描述'), '提交支付请求');
    await user.click(screen.getByRole('button', { name: '保存方法信息' }));

    expect(fetchMock).toHaveBeenCalledWith('/api/method-info', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        methodHash: 'rpc-hash',
        tag: 'rpc:dubbo[payment]',
        description: '提交支付请求',
        funcDesc: '提交支付',
      }),
    });
    expect(onDocumentChange).toHaveBeenCalledWith(
      expect.objectContaining({
        chain: [expect.objectContaining({
          funcDesc: '提交支付',
          desc: '提交支付请求',
          type: 'rpc:dubbo[payment]',
        })],
      }),
    );
  });

  it('keeps the method editor and draft available after a rejected save', async () => {
    const user = userEvent.setup();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue({
      ok: false,
      json: async () => ({ error: 'server detail' }),
    }));
    const { onDocumentChange } = renderDetails();

    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    await user.clear(screen.getByLabelText('功能名称'));
    await user.type(screen.getByLabelText('功能名称'), '提交支付');
    await user.click(screen.getByRole('button', { name: '保存方法信息' }));

    expect(screen.getByText('保存失败，请重试')).toBeInTheDocument();
    expect(screen.getByLabelText('功能名称')).toHaveValue('提交支付');
    expect(onDocumentChange).not.toHaveBeenCalled();
  });

  it('uses the entry endpoint and disables editing when no method hash exists', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue({
      ok: true,
      json: async () => ({ success: true }),
    });
    vi.stubGlobal('fetch', fetchMock);
    const { onDocumentChange } = renderDetails('entry');

    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    await user.clear(screen.getByLabelText('功能名称'));
    await user.type(screen.getByLabelText('功能名称'), '创建订单动作');
    await user.clear(screen.getByLabelText('描述'));
    await user.type(screen.getByLabelText('描述'), '新的入口描述');
    await user.click(screen.getByRole('button', { name: '保存入口信息' }));

    expect(fetchMock).toHaveBeenCalledWith('/api/api-info', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        methodHash: 'entry-hash',
        action: '创建订单动作',
        description: '新的入口描述',
      }),
    });
    expect(onDocumentChange).toHaveBeenCalledOnce();

    const missingHashDocument: CallChainDoc = {
      ...document,
      chain: [{ ...document.chain[0], methodHash: undefined }],
    };
    const missingHashModel = normalizeCallChain(missingHashDocument);
    const view = render(
      <ChainEvidenceContent
        tab="details"
        instance={missingHashModel.instancesById.get('r0') ?? null}
        model={missingHashModel}
        ide="cursor"
        document={missingHashDocument}
        onDocumentChange={vi.fn()}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError={null}
        onGenerateSummary={vi.fn()}
      />,
    );
    expect(screen.getAllByText('当前数据未提供方法哈希').length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: '编辑当前方法' }).at(-1)).toBeDisabled();
    expect(screen.getAllByRole('button', { name: '收藏当前方法' }).at(-1)).toBeDisabled();
    view.unmount();
  });

  it('ignores an in-flight save after the user cancels the editor', async () => {
    const user = userEvent.setup();
    let resolveRequest: ((value: { ok: boolean; json: () => Promise<unknown> }) => void) | undefined;
    const pendingRequest = new Promise<{ ok: boolean; json: () => Promise<unknown> }>((resolve) => {
      resolveRequest = resolve;
    });
    vi.stubGlobal('fetch', vi.fn(() => pendingRequest));
    const { onDocumentChange } = renderDetails();

    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    await user.clear(screen.getByLabelText('功能名称'));
    await user.type(screen.getByLabelText('功能名称'), '不会保存的支付');
    await user.click(screen.getByRole('button', { name: '保存方法信息' }));
    expect(screen.getByRole('button', { name: '保存方法信息' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.queryByRole('form', { name: '方法信息编辑器' })).not.toBeInTheDocument();

    await act(async () => {
      resolveRequest?.({ ok: true, json: async () => ({ success: true }) });
      await pendingRequest;
    });

    expect(onDocumentChange).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    expect(screen.getByLabelText('功能名称')).toHaveValue('支付');
    expect(screen.getByRole('button', { name: '保存方法信息' })).toBeEnabled();
  });

  it('ignores a stale save after selection changes and resets the new editor to persisted values', async () => {
    const user = userEvent.setup();
    let resolveRequest: ((value: { ok: boolean; json: () => Promise<unknown> }) => void) | undefined;
    const pendingRequest = new Promise<{ ok: boolean; json: () => Promise<unknown> }>((resolve) => {
      resolveRequest = resolve;
    });
    vi.stubGlobal('fetch', vi.fn(() => pendingRequest));
    const { onDocumentChange, rerender } = renderDetails();
    const entryModel = normalizeCallChain(document, { project: 'gateway' });

    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    await user.clear(screen.getByLabelText('功能名称'));
    await user.type(screen.getByLabelText('功能名称'), '过期支付');
    await user.click(screen.getByRole('button', { name: '保存方法信息' }));

    rerender(
      <ChainEvidenceContent
        tab="details"
        instance={entryModel.instancesById.get('entry') ?? null}
        model={entryModel}
        ide="cursor"
        document={document}
        onDocumentChange={onDocumentChange}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError={null}
        onGenerateSummary={vi.fn()}
      />,
    );
    expect(screen.queryByRole('form', { name: '方法信息编辑器' })).not.toBeInTheDocument();

    await act(async () => {
      resolveRequest?.({ ok: true, json: async () => ({ success: true }) });
      await pendingRequest;
    });

    expect(onDocumentChange).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '编辑当前方法' }));
    expect(screen.getByLabelText('功能名称')).toHaveValue('创建订单');
    expect(screen.getByRole('button', { name: '保存入口信息' })).toBeEnabled();
  });
});
