// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ScenarioControls } from '@/components/chain/ScenarioControls';

const scenarios = [
  { id: 'scenario:bash-approved', name: 'bash-approved' },
  { id: 'scenario:mr-approved', name: 'mr-approved' },
];

function renderControls(
  overrides: Partial<React.ComponentProps<typeof ScenarioControls>> = {}
) {
  const callbacks = {
    onSelectScenario: vi.fn(),
    onRun: vi.fn(),
    onReset: vi.fn(),
    onPlay: vi.fn(),
    onStop: vi.fn(),
  };
  return {
    callbacks,
    ...render(
      <ScenarioControls
        scenarios={scenarios}
        scenarioId={null}
        runState="idle"
        outcome={null}
        error={null}
        playing={false}
        {...callbacks}
        {...overrides}
      />
    ),
  };
}

describe('ScenarioControls', () => {
  it('selects a scenario and runs it through the callbacks', async () => {
    const user = userEvent.setup();
    const { callbacks, rerender } = renderControls();

    await user.selectOptions(screen.getByRole('combobox', { name: '选择场景' }), 'scenario:bash-approved');
    expect(callbacks.onSelectScenario).toHaveBeenCalledWith('scenario:bash-approved');

    rerender(
      <ScenarioControls
        scenarios={scenarios}
        scenarioId="scenario:bash-approved"
        runState="idle"
        outcome={null}
        error={null}
        playing={false}
        {...callbacks}
      />
    );
    await user.click(screen.getByRole('button', { name: '运行场景' }));
    expect(callbacks.onRun).toHaveBeenCalledTimes(1);
  });

  it('shows the run outcome and marks stale results after input changes', () => {
    renderControls({
      scenarioId: 'scenario:bash-approved',
      runState: 'stale',
      outcome: { kind: 'RETURNED' },
    });

    expect(screen.getByText('场景输入已变化，结果已过期')).toBeInTheDocument();
    const outcome = screen.getByRole('status', { name: /执行结果/ });
    expect(outcome).toHaveAttribute('data-outcome-kind', 'RETURNED');
  });

  it('disables run while running and gates playback on a completed trace', () => {
    const { rerender } = renderControls({
      scenarioId: 'scenario:bash-approved',
      runState: 'running',
    });
    expect(screen.getByRole('button', { name: '执行中…' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '播放' })).toBeDisabled();

    rerender(
      <ScenarioControls
        scenarios={scenarios}
        scenarioId="scenario:bash-approved"
        runState="complete"
        outcome={{ kind: 'RETURNED' }}
        error={null}
        playing={false}
        onSelectScenario={vi.fn()}
        onRun={vi.fn()}
        onReset={vi.fn()}
        onPlay={vi.fn()}
        onStop={vi.fn()}
      />
    );
    expect(screen.getByRole('button', { name: '播放' })).toBeEnabled();
    expect(screen.getByRole('button', { name: '停止' })).toBeDisabled();
  });

  it('surfaces run errors without fabricating an outcome', () => {
    renderControls({
      scenarioId: 'scenario:bash-approved',
      runState: 'error',
      error: '场景执行失败',
    });

    expect(screen.getByRole('alert')).toHaveTextContent('场景执行失败');
    expect(screen.queryByRole('status', { name: /执行结果/ })).not.toBeInTheDocument();
  });
});
