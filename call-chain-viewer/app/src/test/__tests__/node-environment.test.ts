import { describe, expect, it } from 'vitest';

describe('default Node test environment', () => {
  it('does not receive browser globals from shared setup', () => {
    expect(typeof window).toBe('undefined');
    expect(typeof document).toBe('undefined');
    expect(typeof ResizeObserver).toBe('undefined');
  });
});
