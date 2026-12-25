// @vitest-environment jsdom

import { describe, expect, it } from 'vitest';
import { sanitizeMermaidSvg } from '@/components/MermaidRenderer';

describe('sanitizeMermaidSvg', () => {
  it('removes executable and HTML-bearing SVG content before DOM insertion', () => {
    const result = sanitizeMermaidSvg(
      '<svg onload="window.__xss = true"><script>window.__xss = true</script><foreignObject><a href="javascript:window.__xss = true">unsafe</a></foreignObject><text>safe</text></svg>'
    );

    expect(result).toContain('safe');
    expect(result).not.toMatch(/<script|onload=|foreignObject|javascript:/i);
  });
});
