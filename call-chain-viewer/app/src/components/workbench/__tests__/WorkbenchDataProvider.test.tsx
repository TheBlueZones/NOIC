// @vitest-environment jsdom

import { act, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  WorkbenchDataProvider,
  useWorkbenchData,
  type WorkbenchDataValue,
} from '../WorkbenchDataProvider';

const PREFERENCE_KEYS = [
  'global.presets',
  'ui.theme',
  'ui.workbench.defaultChainView',
  'ui.workbench.contextCollapsed',
  'ui.workbench.evidenceCollapsed',
  'call-chain.keyNodeTags',
] as const;

function jsonResponse(data: unknown, ok = true): Response {
  return {
    ok,
    status: ok ? 200 : 500,
    json: vi.fn().mockResolvedValue(data),
  } as unknown as Response;
}

function preferenceKey(input: RequestInfo | URL): string | null {
  const url = new URL(String(input), 'http://localhost');
  return url.pathname === '/api/preferences' ? url.searchParams.get('key') : null;
}

function Consumer({ name, capture }: { name: string; capture?: (value: WorkbenchDataValue) => void }) {
  const value = useWorkbenchData();
  capture?.(value);
  return (
    <output data-testid={name}>
      {value.loading ? 'loading' : `${value.projects.map((project) => project.key).join(',')}|${value.stats?.methods ?? 0}`}
    </output>
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('WorkbenchDataProvider', () => {
  it('shares one methods request and preloads each workbench preference once', async () => {
    const values = new Map<string, string | null>([
      ['global.presets', '[{"id":"core","name":"Core","projects":["gateway"]}]'],
      ['ui.theme', 'dark'],
      ['ui.workbench.defaultChainView', 'tree'],
      ['ui.workbench.contextCollapsed', 'false'],
      ['ui.workbench.evidenceCollapsed', 'true'],
      ['call-chain.keyNodeTags', '["rpc"]'],
    ]);
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/methods') {
        return jsonResponse({
          success: true,
          projects: [
            { key: 'gateway', label: 'Gateway' },
            { key: 'order-core', label: 'Order Core' },
          ],
          stats: { controllers: 4, methods: 12, calls: 27 },
        });
      }
      const key = preferenceKey(input);
      if (key) return jsonResponse({ success: true, key, value: values.get(key) ?? null });
      throw new Error(`Unexpected request: ${String(input)}`);
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="first" />
        <Consumer name="second" />
      </WorkbenchDataProvider>,
    );

    await waitFor(() => expect(screen.getByTestId('first')).toHaveTextContent('gateway,order-core|12'));
    expect(screen.getByTestId('second')).toHaveTextContent('gateway,order-core|12');
    expect(fetchMock.mock.calls.filter(([input]) => String(input) === '/api/methods')).toHaveLength(1);
    for (const key of PREFERENCE_KEYS) {
      expect(fetchMock.mock.calls.filter(([input]) => preferenceKey(input) === key)).toHaveLength(1);
    }
  });

  it('keeps project data available when preferences fail or contain malformed values', async () => {
    let latest: WorkbenchDataValue | undefined;
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      if (String(input) === '/api/methods') {
        return jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 2, methods: 8, calls: 13 },
        });
      }
      const key = preferenceKey(input);
      if (key === 'ui.theme') return jsonResponse({ success: true, key, value: { mode: 'dark' } });
      if (key === 'call-chain.keyNodeTags') throw new Error('preference service unavailable');
      if (key) return jsonResponse({ success: true, key, value: null });
      throw new Error(`Unexpected request: ${String(input)}`);
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );

    await waitFor(() => expect(screen.getByTestId('consumer')).toHaveTextContent('gateway|8'));
    expect(latest?.getPreference('ui.theme')).toBeNull();
    expect(latest?.getPreference('call-chain.keyNodeTags')).toBeNull();
    expect(latest?.error).toMatch(/preference/i);
  });

  it('updates a preference only after a successful POST', async () => {
    let latest: WorkbenchDataValue | undefined;
    let resolvePost: ((response: Response) => void) | undefined;
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => { resolvePost = resolve; });
      }
      const key = preferenceKey(input);
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let pending!: Promise<void>;
    act(() => {
      pending = latest!.setPreference('ui.theme', 'light');
    });
    expect(latest?.getPreference('ui.theme')).toBe('dark');

    await act(async () => {
      resolvePost?.(jsonResponse({ success: true, key: 'ui.theme', value: 'light' }));
      await pending;
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');
    const post = fetchMock.mock.calls.find(([, init]) => init?.method === 'POST');
    expect(JSON.parse(String(post?.[1]?.body))).toEqual({ key: 'ui.theme', value: 'light' });
  });

  it('retains an error and the old cached value when a preference POST fails', async () => {
    let latest: WorkbenchDataValue | undefined;
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        });
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return jsonResponse({ success: false, error: 'write failed' }, false);
      }
      const key = preferenceKey(input);
      if (key) return jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null });
      throw new Error(`Unexpected request: ${String(input)}`);
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    await act(async () => {
      await expect(latest!.setPreference('ui.theme', 'light')).rejects.toThrow(/write failed|save preference/i);
    });
    expect(latest?.getPreference('ui.theme')).toBe('dark');
    expect(latest?.error).toMatch(/write failed|save preference/i);
  });

  it.each([
    {},
    { success: 'true' },
    { success: 1 },
  ])('rejects a 200 preference POST unless success is boolean true: %j', async (payload) => {
    let latest: WorkbenchDataValue | undefined;
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        });
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return jsonResponse(payload);
      }
      const key = preferenceKey(input);
      if (key) return jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null });
      throw new Error(`Unexpected request: ${String(input)}`);
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    await act(async () => {
      await expect(latest!.setPreference('ui.theme', 'light')).rejects.toThrow(/save preference/i);
    });
    expect(latest?.getPreference('ui.theme')).toBe('dark');
    expect(latest?.error).toMatch(/save preference/i);
  });

  it('does not let a late refresh overwrite a preference saved after refresh started', async () => {
    let latest: WorkbenchDataValue | undefined;
    let themeReadCount = 0;
    let resolveLateTheme: ((response: Response) => void) | undefined;
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        return Promise.resolve(jsonResponse({ success: true, ...body }));
      }
      const key = preferenceKey(input);
      if (key === 'ui.theme') {
        themeReadCount += 1;
        if (themeReadCount === 2) {
          return new Promise<Response>((resolve) => { resolveLateTheme = resolve; });
        }
        return Promise.resolve(jsonResponse({ success: true, key, value: 'dark' }));
      }
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let refreshPromise!: Promise<void>;
    act(() => { refreshPromise = latest!.refresh(); });
    await waitFor(() => expect(resolveLateTheme).toBeTypeOf('function'));
    await act(async () => {
      await latest!.setPreference('ui.theme', 'light');
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');

    await act(async () => {
      resolveLateTheme?.(jsonResponse({ success: true, key: 'ui.theme', value: 'dark' }));
      await refreshPromise;
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');
  });

  it('does not let a refresh started during a pending write overwrite its later success', async () => {
    let latest: WorkbenchDataValue | undefined;
    let themeReadCount = 0;
    let resolvePost: ((response: Response) => void) | undefined;
    let resolveLateTheme: ((response: Response) => void) | undefined;
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => { resolvePost = resolve; });
      }
      const key = preferenceKey(input);
      if (key === 'ui.theme') {
        themeReadCount += 1;
        if (themeReadCount === 2) {
          return new Promise<Response>((resolve) => { resolveLateTheme = resolve; });
        }
        return Promise.resolve(jsonResponse({ success: true, key, value: 'dark' }));
      }
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let writePromise!: Promise<void>;
    act(() => { writePromise = latest!.setPreference('ui.theme', 'light'); });
    await waitFor(() => expect(resolvePost).toBeTypeOf('function'));

    let refreshPromise!: Promise<void>;
    act(() => { refreshPromise = latest!.refresh(); });
    await waitFor(() => expect(resolveLateTheme).toBeTypeOf('function'));

    await act(async () => {
      resolvePost?.(jsonResponse({ success: true, key: 'ui.theme', value: 'light' }));
      await writePromise;
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');

    await act(async () => {
      resolveLateTheme?.(jsonResponse({ success: true, key: 'ui.theme', value: 'dark' }));
      await refreshPromise;
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');
  });

  it('serializes same-key writes so the server persists invocation order', async () => {
    let latest: WorkbenchDataValue | undefined;
    const postResolvers: Array<(response: Response) => void> = [];
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => { postResolvers.push(resolve); });
      }
      const key = preferenceKey(input);
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let firstWrite!: Promise<void>;
    let secondWrite!: Promise<void>;
    act(() => {
      firstWrite = latest!.setPreference('ui.theme', 'light');
      secondWrite = latest!.setPreference('ui.theme', 'system');
    });
    expect(postResolvers).toHaveLength(1);

    await act(async () => {
      postResolvers[0](jsonResponse({ success: true, key: 'ui.theme', value: 'light' }));
      await firstWrite;
    });
    await waitFor(() => expect(postResolvers).toHaveLength(2));
    expect(latest?.getPreference('ui.theme')).toBe('dark');

    await act(async () => {
      postResolvers[1](jsonResponse({ success: true, key: 'ui.theme', value: 'system' }));
      await secondWrite;
    });
    expect(latest?.getPreference('ui.theme')).toBe('system');
  });

  it('restores the latest persisted value when the final queued write fails', async () => {
    let latest: WorkbenchDataValue | undefined;
    const postResolvers: Array<(response: Response) => void> = [];
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => { postResolvers.push(resolve); });
      }
      const key = preferenceKey(input);
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let firstWrite!: Promise<void>;
    let secondWrite!: Promise<void>;
    act(() => {
      firstWrite = latest!.setPreference('ui.theme', 'light');
      secondWrite = latest!.setPreference('ui.theme', 'system');
    });
    await act(async () => {
      postResolvers[0](jsonResponse({ success: true, key: 'ui.theme', value: 'light' }));
      await firstWrite;
    });
    await waitFor(() => expect(postResolvers).toHaveLength(2));
    expect(latest?.getPreference('ui.theme')).toBe('dark');

    await act(async () => {
      postResolvers[1](jsonResponse({ success: false, error: 'system failed' }, false));
      await expect(secondWrite).rejects.toThrow(/system failed/i);
    });
    expect(latest?.getPreference('ui.theme')).toBe('light');
    expect(latest?.error).toMatch(/system failed/i);
  });

  it('continues after a failed queued write and releases the queue after success', async () => {
    let latest: WorkbenchDataValue | undefined;
    const postResolvers: Array<(response: Response) => void> = [];
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return Promise.resolve(jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        }));
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        return new Promise<Response>((resolve) => { postResolvers.push(resolve); });
      }
      const key = preferenceKey(input);
      if (key) return Promise.resolve(jsonResponse({ success: true, key, value: key === 'ui.theme' ? 'dark' : null }));
      return Promise.reject(new Error(`Unexpected request: ${String(input)}`));
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    let firstWrite!: Promise<void>;
    let secondWrite!: Promise<void>;
    act(() => {
      firstWrite = latest!.setPreference('ui.theme', 'light');
      secondWrite = latest!.setPreference('ui.theme', 'system');
    });
    await act(async () => {
      postResolvers[0](jsonResponse({ success: false, error: 'light failed' }, false));
      await expect(firstWrite).rejects.toThrow(/light failed/i);
    });
    await waitFor(() => expect(postResolvers).toHaveLength(2));

    await act(async () => {
      postResolvers[1](jsonResponse({ success: true, key: 'ui.theme', value: 'system' }));
      await secondWrite;
    });
    expect(latest?.getPreference('ui.theme')).toBe('system');

    let thirdWrite!: Promise<void>;
    act(() => { thirdWrite = latest!.setPreference('ui.theme', 'contrast'); });
    expect(postResolvers).toHaveLength(3);
    await act(async () => {
      postResolvers[2](jsonResponse({ success: true, key: 'ui.theme', value: 'contrast' }));
      await thirdWrite;
    });
    expect(latest?.getPreference('ui.theme')).toBe('contrast');
  });

  it('saves presets through only the global preset preference', async () => {
    let latest: WorkbenchDataValue | undefined;
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      if (String(input) === '/api/methods') {
        return jsonResponse({
          success: true,
          projects: [{ key: 'gateway', label: 'Gateway' }],
          stats: { controllers: 1, methods: 2, calls: 3 },
        });
      }
      if (String(input) === '/api/preferences' && init?.method === 'POST') {
        const body = JSON.parse(String(init.body));
        return jsonResponse({ success: true, ...body });
      }
      const key = preferenceKey(input);
      if (key) return jsonResponse({ success: true, key, value: null });
      throw new Error(`Unexpected request: ${String(input)}`);
    });
    vi.stubGlobal('fetch', fetchMock);

    render(
      <WorkbenchDataProvider>
        <Consumer name="consumer" capture={(value) => { latest = value; }} />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(latest?.loading).toBe(false));

    const presets = [{ id: 'core', name: 'Core', projects: ['gateway'] }];
    await act(async () => {
      await latest!.savePresets(presets);
    });

    const postBodies = fetchMock.mock.calls
      .filter(([, init]) => init?.method === 'POST')
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(postBodies).toEqual([{ key: 'global.presets', value: JSON.stringify(presets) }]);
    expect(latest?.presets).toEqual(presets);
  });
});
