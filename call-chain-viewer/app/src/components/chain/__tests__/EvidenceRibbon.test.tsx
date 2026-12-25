// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { EvidenceRibbon } from '@/components/chain/EvidenceRibbon';
import { normalizeCallChain } from '@/lib/chain-model';
import type { CallChainDoc, CallNode } from '@/types/dsl';

function modelFixture() {
  const document: CallChainDoc = {
    version: '1.0',
    entry: {
      type: 'http:post',
      path: '/payments',
      handler: 'PaymentController#pay',
      file: 'PaymentController.java:10-20',
    },
    chain: [
      {
        call: 'PaymentFacade#pay',
        type: 'rpc:dubbo[payment]' as CallNode['type'],
        file: 'PaymentFacade.java:15-28',
        desc: '调用支付服务',
        children: [
          {
            call: 'PaymentMapper#insert',
            type: 'db:insert t_payment' as CallNode['type'],
            file: 'PaymentMapper.java:30-38',
            desc: '写入支付记录',
          },
        ],
      },
      {
        call: 'AuditService#record',
        type: 'internal',
        file: 'AuditService.java:8-12',
        desc: '记录审计信息',
      },
    ],
  };
  return normalizeCallChain(document, { project: 'gateway' });
}

describe('EvidenceRibbon', () => {
  it('derives occurrence, available evidence, unique gap-category, and summary counts', async () => {
    const user = userEvent.setup();
    const onOpenInspector = vi.fn();
    const model = modelFixture();
    const view = render(
      <EvidenceRibbon
        model={model}
        summary={undefined}
        onOpenInspector={onOpenInspector}
      />
    );

    expect(screen.getByText('链路概览')).toBeInTheDocument();
    expect(screen.queryByText('TRACE STATUS')).not.toBeInTheDocument();
    expect(screen.getAllByRole('button')).toHaveLength(5);
    expect(screen.getByRole('button', { name: '方法 4' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'RPC 1' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '表 1' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '缺口 2' })).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '摘要 未生成' })
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'RPC 1' }));
    expect(onOpenInspector).toHaveBeenLastCalledWith('evidence');
    await user.click(screen.getByRole('button', { name: '摘要 未生成' }));
    expect(onOpenInspector).toHaveBeenLastCalledWith('summary');

    view.rerender(
      <EvidenceRibbon
        model={model}
        summary="摘要内容"
        onOpenInspector={onOpenInspector}
      />
    );
    expect(
      screen.getByRole('button', { name: '摘要 已生成' })
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '摘要 未生成' })
    ).not.toBeInTheDocument();
  });
});
