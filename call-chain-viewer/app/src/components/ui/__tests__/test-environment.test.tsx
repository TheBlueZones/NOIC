// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

describe('component test environment', () => {
  it('renders and interacts with DOM elements', async () => {
    const handleClick = vi.fn();

    render(<button onClick={handleClick}>Run trace</button>);

    const button = screen.getByRole('button', { name: 'Run trace' });
    expect(button).toBeInTheDocument();

    await userEvent.click(button);
    expect(handleClick).toHaveBeenCalledOnce();
  });
});
