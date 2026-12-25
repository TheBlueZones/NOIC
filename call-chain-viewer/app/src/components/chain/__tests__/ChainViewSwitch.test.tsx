// @vitest-environment jsdom
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ChainViewSwitch } from '@/components/chain/ChainViewSwitch';

describe('ChainViewSwitch', () => {
  it('announces and changes the selected chain view', async () => {
    const onChange = vi.fn();
    render(<ChainViewSwitch value="tree" onChange={onChange} />);
    expect(screen.getByRole('button', { name: '树形视图' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: '拓扑视图' }));
    expect(onChange).toHaveBeenCalledWith('topology');
  });

  it('does not emit for the current view and remains controlled until rerender', async () => {
    const onChange = vi.fn();
    const { rerender } = render(<ChainViewSwitch value="tree" onChange={onChange} />);
    await userEvent.click(screen.getByRole('button', { name: '树形视图' }));
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: '树形视图' })).toHaveAttribute('aria-pressed', 'true');
    rerender(<ChainViewSwitch value="topology" onChange={onChange} />);
    expect(screen.getByRole('button', { name: '拓扑视图' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('does not emit while disabled', async () => {
    const onChange = vi.fn();
    render(<ChainViewSwitch value="tree" onChange={onChange} disabled />);
    await userEvent.click(screen.getByRole('button', { name: '拓扑视图' }));
    expect(onChange).not.toHaveBeenCalled();
  });
});
