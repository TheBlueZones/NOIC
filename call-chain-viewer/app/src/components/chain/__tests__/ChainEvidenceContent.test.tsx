// @vitest-environment jsdom

import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ChainEvidenceContent } from '@/components/chain/ChainEvidenceContent';
import { CopyToastProvider } from '@/components/CopyToast';
import { normalizeCallChain } from '@/lib/chain-model';
import type { ChainInstance, NormalizedChain } from '@/types/chain-workspace';
import type { CallChainDoc, CallNode } from '@/types/dsl';

function fixture(): {
  model: NormalizedChain;
  rpc: ChainInstance;
  database: ChainInstance;
  normal: ChainInstance;
} {
  const rpc: CallNode = {
    call: 'PaymentFacade#pay',
    fullMethod: 'com.example.PaymentFacade.pay(PayRequest)',
    methodHash: 'rpc-hash',
    type: 'rpc:dubbo[payment]' as CallNode['type'],
    file: 'payment/PaymentFacade.java:15-28',
    funcDesc: '提交支付',
    desc: '调用支付服务',
    params: [{ name: 'request', type: 'PayRequest' }],
    returns: 'PayResult',
    children: [
      {
        call: 'PaymentMapper#insert',
        methodHash: 'db-hash',
        type: 'db:insert t_payment' as CallNode['type'],
        file: 'payment/PaymentMapper.java:30-38',
        desc: '写入支付记录',
      },
    ],
  };
  const document: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/payments',
      handler: 'PaymentController#pay',
      file: 'gateway/PaymentController.java:10-20',
      methodHash: 'entry-hash',
      funcDesc: '支付入口',
      description: '接收支付请求',
    },
    chain: [
      rpc,
      {
        call: 'AuditService#record',
        methodHash: 'audit-hash',
        type: 'internal',
        file: 'gateway/AuditService.java:8-12',
        desc: '记录审计信息',
      },
    ],
  };
  const model = normalizeCallChain(document, { project: 'gateway' });
  const rpcInstance = model.instancesById.get('r0');
  const database = model.instancesById.get('r0.c0');
  const normal = model.instancesById.get('r1');
  if (!rpcInstance || !database || !normal)
    throw new Error('Expected fixture instances');
  return { model, rpc: rpcInstance, database, normal };
}

function documentFor(model: NormalizedChain): CallChainDoc {
  return {
    version: '1.0',
    entry: model.entry.entry,
    chain: model.roots.flatMap((id) => {
      const root = model.instancesById.get(id);
      return root?.kind === 'call' ? [root.node] : [];
    }),
  };
}

function renderContent(
  model: NormalizedChain,
  instance: ChainInstance | null,
  overrides: Partial<React.ComponentProps<typeof ChainEvidenceContent>> = {}
) {
  return render(
    <CopyToastProvider>
      <ChainEvidenceContent
        tab="evidence"
        instance={instance}
        model={model}
        ide="cursor"
        document={documentFor(model)}
        onDocumentChange={vi.fn()}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError={null}
        onGenerateSummary={vi.fn()}
        {...overrides}
      />
    </CopyToastProvider>
  );
}

describe('ChainEvidenceContent', () => {
  it('renders typed RPC and database evidence with their traceable sources', () => {
    const { model, rpc, database } = fixture();
    if (rpc.kind !== 'call') throw new Error('Expected RPC call');
    if (
      rpc.evidence.file.status !== 'available' ||
      rpc.evidence.project.status !== 'available'
    ) {
      throw new Error('Expected available RPC file and project evidence');
    }
    const rpcWithSummaryFile: ChainInstance = {
      ...rpc,
      evidence: {
        ...rpc.evidence,
        file: { ...rpc.evidence.file, source: 'summary' },
        project: { ...rpc.evidence.project, source: 'route_context' },
      },
    };
    const view = renderContent(model, rpcWithSummaryFile);

    const evidence = screen.getByRole('list', { name: '调用证据' });
    expect(within(evidence).getByText('PaymentFacade#pay')).toBeInTheDocument();
    expect(
      within(evidence).getByRole('link', {
        name: 'payment/PaymentFacade.java:15-28',
      })
    ).toHaveAttribute('href', 'cursor://search?query=PaymentFacade.java');
    expect(
      within(evidence).getAllByText('来源项目：gateway').length
    ).toBeGreaterThan(0);
    expect(
      within(evidence).getAllByText('目标项目：payment').length
    ).toBeGreaterThan(0);
    expect(within(evidence).getByText('协议：dubbo')).toBeInTheDocument();
    expect(within(evidence).getAllByText('来源：响应').length).toBeGreaterThan(
      0
    );
    expect(within(evidence).getByText('来源：路由上下文')).toBeInTheDocument();
    expect(within(evidence).getByText('来源：类型解析')).toBeInTheDocument();
    expect(within(evidence).getByText('来源：摘要')).toBeInTheDocument();

    view.rerender(
      <ChainEvidenceContent
        tab="evidence"
        instance={database}
        model={model}
        ide="cursor"
        document={documentFor(model)}
        onDocumentChange={vi.fn()}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError={null}
        onGenerateSummary={vi.fn()}
      />
    );
    expect(screen.getByText('操作：insert')).toBeInTheDocument();
    expect(screen.getByText('表名：t_payment')).toBeInTheDocument();
    expect(screen.getByText('当前数据未提供 SQL 文本')).toBeInTheDocument();
  });

  it('omits irrelevant SQL and does not invent truncation for an ordinary leaf', () => {
    const { model, normal } = fixture();
    renderContent(model, normal);

    expect(screen.queryByText('SQL')).not.toBeInTheDocument();
    expect(
      screen.queryByText('当前数据未提供 SQL 文本')
    ).not.toBeInTheDocument();
    expect(
      screen.getByText('当前数据未提供循环或截断原因')
    ).toBeInTheDocument();
    expect(screen.queryByText(/^截断$/)).not.toBeInTheDocument();
    expect(screen.queryByText(/叶子.*截断|截断.*叶子/)).not.toBeInTheDocument();
  });

  it('renders occurrence details from the selected instance and its parent', () => {
    const { model, rpc } = fixture();
    renderContent(model, rpc, { tab: 'details' });

    const details = screen.getByRole('list', { name: '调用详情' });
    expect(within(details).getByText('r0')).toBeInTheDocument();
    expect(within(details).getByText('1')).toBeInTheDocument();
    expect(
      within(details).getByText('PaymentController#pay')
    ).toBeInTheDocument();
    expect(within(details).getByText('PayRequest request')).toBeInTheDocument();
    expect(within(details).getByText('PayResult')).toBeInTheDocument();
    expect(within(details).getByText('提交支付')).toBeInTheDocument();
    expect(within(details).getByText('调用支付服务')).toBeInTheDocument();
    expect(within(details).getByText('rpc-hash')).toBeInTheDocument();
    expect(within(details).getByText('1 个')).toBeInTheDocument();
  });

  it.each(['复制方法', '复制文件'])(
    'reports a %s failure and clears it after a successful retry',
    async (copyAction) => {
      const user = userEvent.setup();
      const writeText = vi
        .fn()
        .mockRejectedValueOnce(new Error('clipboard denied'))
        .mockResolvedValueOnce(undefined);
      Object.defineProperty(navigator, 'clipboard', {
        configurable: true,
        value: { writeText },
      });
      const execCommand = vi.fn(() => false);
      Object.defineProperty(window.document, 'execCommand', {
        configurable: true,
        value: execCommand,
      });
      const { model, rpc } = fixture();
      renderContent(model, rpc, { tab: 'details' });

      await user.click(screen.getByRole('button', { name: copyAction }));

      expect(await screen.findByRole('alert')).toHaveTextContent('复制失败');
      expect(execCommand).toHaveBeenCalledWith('copy');
      expect(screen.queryByText('已复制')).not.toBeInTheDocument();

      await user.click(screen.getByRole('button', { name: copyAction }));

      expect(await screen.findByRole('status')).toHaveTextContent('已复制');
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    }
  );

  it('keeps AI provenance and uncertainty visible across generated, empty, and error states', async () => {
    const user = userEvent.setup();
    const onGenerateSummary = vi.fn();
    const { model, rpc } = fixture();
    const view = renderContent(model, rpc, {
      tab: 'summary',
      summary: '支付调用摘要',
      onGenerateSummary,
    });

    expect(screen.getByText('来源：AI 摘要')).toBeInTheDocument();
    expect(
      screen.getByText('AI 生成内容可能不完整，请以可追溯证据为准')
    ).toBeInTheDocument();
    expect(screen.getByText('支付调用摘要')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '生成摘要' })
    ).not.toBeInTheDocument();

    view.rerender(
      <ChainEvidenceContent
        tab="summary"
        instance={rpc}
        model={model}
        ide="cursor"
        document={documentFor(model)}
        onDocumentChange={vi.fn()}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError="摘要服务暂不可用"
        onGenerateSummary={onGenerateSummary}
      />
    );
    expect(screen.getByText('来源：AI 摘要')).toBeInTheDocument();
    expect(
      screen.getByText('AI 生成内容可能不完整，请以可追溯证据为准')
    ).toBeInTheDocument();
    expect(screen.getByText('摘要服务暂不可用')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '生成摘要' }));
    expect(onGenerateSummary).toHaveBeenCalledOnce();

    view.rerender(
      <ChainEvidenceContent
        tab="evidence"
        instance={rpc}
        model={model}
        ide="cursor"
        document={documentFor(model)}
        onDocumentChange={vi.fn()}
        isMethodFavorited={() => false}
        onToggleMethodFavorite={vi.fn()}
        summaryPending={false}
        summaryError="摘要服务暂不可用"
        onGenerateSummary={onGenerateSummary}
      />
    );
    expect(screen.queryByText('摘要服务暂不可用')).not.toBeInTheDocument();
    expect(screen.queryByText('来源：AI 摘要')).not.toBeInTheDocument();
  });

  it('renders an explicit empty selection without leaking summary errors', () => {
    const { model } = fixture();
    renderContent(model, null, { summaryError: '摘要服务暂不可用' });

    expect(screen.getByText('未选择调用实例')).toBeInTheDocument();
    expect(screen.queryByText('摘要服务暂不可用')).not.toBeInTheDocument();
  });
});
