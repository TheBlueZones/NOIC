// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { readFileSync } from 'node:fs';
import { describe, expect, it, vi } from 'vitest';
import { EmptyState } from '../EmptyState';
import { ErrorState } from '../ErrorState';
import { LoadingState } from '../LoadingState';
import { Panel } from '../Panel';
import { StatusBadge } from '../StatusBadge';

function parseTokens(block: string) {
  return Object.fromEntries(
    Array.from(block.matchAll(/--([\w-]+):\s*([^;]+);/g), ([, name, value]) => [name, value.trim()]),
  );
}

function resolveToken(tokens: Record<string, string>, name: string) {
  let value = tokens[name];
  const visited = new Set<string>();

  while (value?.startsWith('var(--')) {
    if (visited.has(value)) throw new Error(`Circular CSS token: ${value}`);
    visited.add(value);
    const reference = value.match(/^var\(--([\w-]+)\)$/)?.[1];
    if (!reference) break;
    value = tokens[reference];
  }

  return value;
}

type RgbChannels = [number, number, number];

function colorChannels(color: string, backdrop?: string): RgbChannels {
  const hexChannels = color
    .slice(1)
    .match(/.{2}/g)
    ?.map((channel) => Number.parseInt(channel, 16));
  if (color.startsWith('#') && hexChannels?.length === 3) return hexChannels as RgbChannels;

  const rgba = color.match(/^rgba\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*,\s*([\d.]+)\s*\)$/);
  if (rgba && backdrop) {
    const backgroundChannels = colorChannels(backdrop);
    const alpha = Number(rgba[4]);
    return [
      Number(rgba[1]) * alpha + backgroundChannels[0] * (1 - alpha),
      Number(rgba[2]) * alpha + backgroundChannels[1] * (1 - alpha),
      Number(rgba[3]) * alpha + backgroundChannels[2] * (1 - alpha),
    ];
  }

  throw new Error(`Expected six-digit hex or composited rgba color, received ${color}`);
}

function relativeLuminance(color: string, backdrop?: string) {
  const channels = colorChannels(color, backdrop).map((channel) => channel / 255);

  const [red, green, blue] = channels.map((channel) =>
    channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4,
  );
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

function contrastRatio(foreground: string, background: string, backdrop?: string) {
  const backgroundLuminance = relativeLuminance(background, backdrop);
  const foregroundLuminance = relativeLuminance(foreground);
  const correctedLighter = Math.max(foregroundLuminance, backgroundLuminance);
  const darker = Math.min(foregroundLuminance, backgroundLuminance);
  return (correctedLighter + 0.05) / (darker + 0.05);
}

describe('state primitives', () => {
  it('keeps canvas-facing legacy muted aliases at WCAG AA contrast in both themes', () => {
    const css = readFileSync('src/app/globals.css', 'utf8');
    const lightTheme = css.match(/:root\s*{([\s\S]*?)\n}/)?.[1] ?? '';
    const darkTheme = css.match(/\.dark\s*{([\s\S]*?)\n}/)?.[1] ?? '';

    for (const theme of [lightTheme, darkTheme]) {
      const tokens = parseTokens(theme);
      const canvas = resolveToken(tokens, 'canvas');
      for (const alias of ['muted', 'muted-foreground', 'sidebar-text', 'sidebar-text-muted']) {
        const color = resolveToken(tokens, alias);
        expect(contrastRatio(color, canvas), `${alias} against canvas`).toBeGreaterThanOrEqual(4.5);
      }

      const activeText = resolveToken(tokens, 'sidebar-active-text');
      const activeBackground = resolveToken(tokens, 'sidebar-active');
      const sidebarBackground = resolveToken(tokens, 'sidebar-bg');
      expect(
        contrastRatio(activeText, activeBackground, sidebarBackground),
        'sidebar active text against active background',
      ).toBeGreaterThanOrEqual(4.5);
    }

    expect(resolveToken(parseTokens(lightTheme), 'text-muted')).toBe('#607586');
  });

  it('renders Panel as the requested semantic element and forwards attributes', () => {
    render(
      <Panel as="article" tone="raised" className="custom-panel" aria-label="Trace evidence" data-kind="evidence">
        Evidence
      </Panel>,
    );

    const panel = screen.getByRole('article', { name: 'Trace evidence' });
    expect(panel).toHaveClass('custom-panel');
    expect(panel).toHaveAttribute('data-kind', 'evidence');
    expect(panel).toHaveTextContent('Evidence');
  });

  it.each(['neutral', 'info', 'success', 'warning', 'danger'] as const)(
    'renders %s status with text and a non-color marker',
    (tone) => {
      const { container } = render(<StatusBadge tone={tone}>{tone} state</StatusBadge>);

      expect(screen.getByText(`${tone} state`)).toBeVisible();
      const marker = container.querySelector('[data-status-marker]');
      expect(marker).toBeVisible();
      expect(marker).not.toHaveTextContent(/^\s*$/);
    },
  );

  it('renders an explained empty state with an optional native action', async () => {
    const onAction = vi.fn();
    render(
      <EmptyState
        title="No methods yet"
        description="Choose a project and enter a method name."
        action={<button onClick={onAction}>Choose project</button>}
      />,
    );

    expect(screen.getByRole('heading', { name: 'No methods yet' })).toBeVisible();
    expect(screen.getByText('Choose a project and enter a method name.')).toBeVisible();
    await userEvent.click(screen.getByRole('button', { name: 'Choose project' }));
    expect(onAction).toHaveBeenCalledOnce();
  });

  it('gives multiple empty states unique labels tied to their own headings', () => {
    const { container } = render(
      <>
        <EmptyState title="No methods" description="Try a method query." />
        <EmptyState title="No tables" description="Try a table query." />
      </>,
    );

    const sections = Array.from(container.querySelectorAll('.state-message--empty'));
    const labelIds = sections.map((section) => section.getAttribute('aria-labelledby'));
    expect(new Set(labelIds).size).toBe(sections.length);
    sections.forEach((section, index) => {
      const heading = document.getElementById(labelIds[index] ?? '');
      expect(heading).not.toBeNull();
      expect(section).toContainElement(heading);
    });
  });

  it('names a scoped failure and invokes retry', async () => {
    const onRetry = vi.fn();
    render(
      <ErrorState
        title="Projects unavailable"
        description="The project index could not be loaded."
        onRetry={onRetry}
        retryLabel="Retry projects"
      />,
    );

    expect(screen.getByRole('heading', { name: 'Projects unavailable' })).toBeVisible();
    expect(screen.getByText('The project index could not be loaded.')).toBeVisible();
    await userEvent.click(screen.getByRole('button', { name: 'Retry projects' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('gives multiple error states unique labels tied to their own headings', () => {
    const { container } = render(
      <>
        <ErrorState title="Projects unavailable" description="Retry projects." />
        <ErrorState title="Statistics unavailable" description="Retry statistics." />
      </>,
    );

    const sections = Array.from(container.querySelectorAll('.state-message--error'));
    const labelIds = sections.map((section) => section.getAttribute('aria-labelledby'));
    expect(new Set(labelIds).size).toBe(sections.length);
    sections.forEach((section, index) => {
      const heading = document.getElementById(labelIds[index] ?? '');
      expect(heading).not.toBeNull();
      expect(section).toContainElement(heading);
    });
  });

  it('exposes an accessible loading label and a stable skeleton count', () => {
    render(<LoadingState label="Loading methods" rows={4} />);

    expect(screen.getByRole('status', { name: 'Loading methods' })).toBeVisible();
    expect(screen.getAllByTestId('loading-row')).toHaveLength(4);
  });
});
