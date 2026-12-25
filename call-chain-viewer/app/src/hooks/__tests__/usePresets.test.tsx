// @vitest-environment jsdom

import { act, render, renderHook, screen, waitFor } from '@testing-library/react';
import { StrictMode, type PropsWithChildren } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  WorkbenchDataProvider,
  useWorkbenchData,
} from '@/components/workbench/WorkbenchDataProvider';
import { usePresets, type Preset, type UsePresetsResult } from '../usePresets';

function jsonResponse(data: unknown, ok = true): Response {
  return {
    ok,
    status: ok ? 200 : 500,
    json: vi.fn().mockResolvedValue(data),
  } as unknown as Response;
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function createPreferenceFetch(
  initial: Record<string, string | null>,
  options: {
    postError?: string;
    selectionWrite?: (value: string) => Promise<Response> | Response;
  } = {},
) {
  const values = new Map(Object.entries(initial));
  return vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://localhost');
    if (url.pathname === '/api/methods') {
      return jsonResponse({
        success: true,
        projects: [
          { key: 'gateway', label: 'Gateway' },
          { key: 'order-core', label: 'Order Core' },
          { key: 'payment', label: 'Payment' },
        ],
        stats: { controllers: 3, methods: 9, calls: 18 },
      });
    }
    if (url.pathname === '/api/preferences' && init?.method === 'POST') {
      const body = JSON.parse(String(init.body)) as { key: string; value: string };
      if (body.key.endsWith('.selectedProjects') && options.selectionWrite) {
        return options.selectionWrite(body.value);
      }
      if (options.postError) {
        return jsonResponse({ success: false, error: options.postError }, false);
      }
      values.set(body.key, body.value);
      return jsonResponse({ success: true, ...body });
    }
    if (url.pathname === '/api/preferences') {
      const key = url.searchParams.get('key') ?? '';
      return jsonResponse({ success: true, key, value: values.get(key) ?? null });
    }
    throw new Error(`Unexpected request: ${String(input)}`);
  });
}

function wrapper({ children }: PropsWithChildren) {
  return <WorkbenchDataProvider>{children}</WorkbenchDataProvider>;
}

function strictWrapper({ children }: PropsWithChildren) {
  return (
    <StrictMode>
      <WorkbenchDataProvider>{children}</WorkbenchDataProvider>
    </StrictMode>
  );
}

function postedPreferences(fetchMock: ReturnType<typeof createPreferenceFetch>) {
  return fetchMock.mock.calls
    .filter(([, init]) => init?.method === 'POST')
    .map(([, init]) => JSON.parse(String(init?.body)) as { key: string; value: string });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('usePresets', () => {
  it('emits one toggle side effect in StrictMode', async () => {
    const onChange = vi.fn();
    const fetchMock = createPreferenceFetch({
      'global.presets': '[]',
      'search.selectedProjects': null,
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
      onChange,
    }), { wrapper: strictWrapper });
    await waitFor(() => expect(result.current.selectionHydrated).toBe(true));

    act(() => result.current.toggleProject('gateway'));

    await waitFor(() => expect(result.current.selectedProjects).toEqual(new Set(['gateway'])));
    expect(onChange).toHaveBeenCalledOnce();
    expect(onChange).toHaveBeenCalledWith(new Set(['gateway']));
    await waitFor(() => expect(postedPreferences(fetchMock).filter(
      ({ key }) => key === 'search.selectedProjects',
    )).toEqual([{ key: 'search.selectedProjects', value: 'gateway' }]));
  });

  it('serializes rapid selection writes so the older request cannot finish last', async () => {
    const firstWrite = deferred<Response>();
    const secondWrite = deferred<Response>();
    let writeCount = 0;
    const fetchMock = createPreferenceFetch({
      'global.presets': '[]',
      'search.selectedProjects': null,
    }, {
      selectionWrite: () => {
        writeCount += 1;
        return writeCount === 1 ? firstWrite.promise : secondWrite.promise;
      },
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
    }), { wrapper });
    await waitFor(() => expect(result.current.selectionHydrated).toBe(true));

    act(() => {
      result.current.toggleProject('gateway');
      result.current.toggleProject('order-core');
    });

    const selectionWrites = () => postedPreferences(fetchMock).filter(
      ({ key }) => key === 'search.selectedProjects',
    );
    await waitFor(() => expect(selectionWrites()).toEqual([
      { key: 'search.selectedProjects', value: 'gateway' },
    ]));

    await act(async () => {
      firstWrite.resolve(jsonResponse({ success: true }));
      await Promise.resolve();
    });
    await waitFor(() => expect(selectionWrites()).toEqual([
      { key: 'search.selectedProjects', value: 'gateway' },
      { key: 'search.selectedProjects', value: '__all__' },
    ]));
    expect(result.current.selectedProjects).toEqual(new Set(['gateway', 'order-core']));
    secondWrite.resolve(jsonResponse({ success: true }));
  });

  it('reports selection hydration only after the current project-key request settles', async () => {
    const selectionRead = deferred<Response>();
    const baseFetch = createPreferenceFetch({ 'global.presets': '[]' });
    const fetchMock = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), 'http://localhost');
      if (
        url.pathname === '/api/preferences'
        && init?.method !== 'POST'
        && url.searchParams.get('key') === 'search.selectedProjects'
      ) {
        return selectionRead.promise;
      }
      return baseFetch(input, init);
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
    }), { wrapper });

    expect(result.current.selectionHydrated).toBe(false);
    await act(async () => {
      selectionRead.resolve(jsonResponse({ success: true, value: 'gateway' }));
      await Promise.resolve();
    });
    await waitFor(() => expect(result.current.selectionHydrated).toBe(true));
    expect(result.current.selectedProjects).toEqual(new Set(['gateway']));
  });

  it('preserves search empty-means-all selection and CSV persistence', async () => {
    const fetchMock = createPreferenceFetch({
      'global.presets': '[{"id":"core","name":"Core","projects":["gateway","order-core"]}]',
      'search.selectedProjects': null,
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core', 'payment'],
    }), { wrapper });

    await waitFor(() => expect(result.current.presets).toHaveLength(1));
    expect(result.current.selectedProjects).toEqual(new Set());
    expect(result.current.isAllSelected).toBe(true);
    expect(result.current.getProjectsParam()).toBeUndefined();

    act(() => result.current.toggleProject('gateway'));
    await waitFor(() => expect(postedPreferences(fetchMock)).toContainEqual({
      key: 'search.selectedProjects',
      value: 'gateway',
    }));
    expect(result.current.getProjectsParam()).toBe('gateway');
  });

  it.each(['dashboard', 'impact', 'tables'] as const)(
    'preserves %s explicit-all selection and JSON persistence',
    async (prefKey) => {
      const fetchMock = createPreferenceFetch({
        'global.presets': '[]',
        [`${prefKey}.selectedProjects`]: '__all__',
      });
      vi.stubGlobal('fetch', fetchMock);

      const { result } = renderHook(() => usePresets({
        prefKey,
        allProjectKeys: ['gateway', 'order-core'],
        presetsKey: 'global.presets',
        allSelectionMode: 'explicit',
        selectionStorageFormat: 'json',
      }), { wrapper });

      await waitFor(() => expect(result.current.selectedProjects).toEqual(new Set(['gateway', 'order-core'])));
      expect(result.current.isAllSelected).toBe(true);
      expect(result.current.getProjectsParam()).toBeUndefined();

      act(() => result.current.toggleProject('gateway'));
      await waitFor(() => expect(postedPreferences(fetchMock)).toContainEqual({
        key: `${prefKey}.selectedProjects`,
        value: '["gateway"]',
      }));
      expect(result.current.getProjectsParam()).toBe('gateway');
    },
  );

  it('loads valid global presets before the legacy page-specific key', async () => {
    const globalPreset: Preset = { id: 'global', name: 'Global', projects: ['gateway'] };
    const legacyPreset: Preset = { id: 'legacy', name: 'Legacy', projects: ['order-core'] };
    const fetchMock = createPreferenceFetch({
      'global.presets': JSON.stringify([globalPreset]),
      'search.presets': JSON.stringify([legacyPreset]),
      'search.selectedProjects': null,
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
    }), { wrapper });

    await waitFor(() => expect(result.current.presets).toEqual([globalPreset]));
    expect(fetchMock.mock.calls.some(([input]) => String(input).includes('key=search.presets'))).toBe(false);
  });

  it('falls back to the legacy page-specific preset only when global presets are absent', async () => {
    const legacyPreset: Preset = { id: 'legacy', name: 'Legacy', projects: ['order-core'] };
    const fetchMock = createPreferenceFetch({
      'global.presets': null,
      'search.presets': JSON.stringify([legacyPreset]),
      'search.selectedProjects': null,
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
    }), { wrapper });

    await waitFor(() => expect(result.current.presets).toEqual([legacyPreset]));
    expect(fetchMock.mock.calls.some(([input]) => String(input).includes('key=search.presets'))).toBe(true);
  });

  it('saves presets only to global.presets while keeping the hook return shape', async () => {
    const fetchMock = createPreferenceFetch({
      'global.presets': '[]',
      'search.selectedProjects': null,
    });
    vi.stubGlobal('fetch', fetchMock);

    const { result } = renderHook(() => usePresets({
      prefKey: 'search',
      allProjectKeys: ['gateway', 'order-core'],
    }), { wrapper });
    await waitFor(() => expect(fetchMock.mock.calls.some(([input]) => String(input).includes('key=search.selectedProjects'))).toBe(true));

    const presets: Preset[] = [{ id: 'saved', name: 'Saved', projects: ['gateway'] }];
    act(() => result.current.savePresets(presets));

    await waitFor(() => expect(postedPreferences(fetchMock)).toContainEqual({
      key: 'global.presets',
      value: JSON.stringify(presets),
    }));
    expect(postedPreferences(fetchMock).some(({ key }) => key === 'search.presets')).toBe(false);
    await waitFor(() => expect(result.current.presets).toEqual(presets));
  });

  it('keeps shared old presets and exposes the provider error when saving global presets fails', async () => {
    const oldPresets: Preset[] = [{ id: 'old', name: 'Old', projects: ['gateway'] }];
    const newPresets: Preset[] = [{ id: 'new', name: 'New', projects: ['order-core'] }];
    const fetchMock = createPreferenceFetch({
      'global.presets': JSON.stringify(oldPresets),
      'search.selectedProjects': null,
    }, { postError: 'preset write failed' });
    vi.stubGlobal('fetch', fetchMock);
    let firstHook: UsePresetsResult | undefined;

    function PresetConsumer({ name, capture }: { name: string; capture?: (value: UsePresetsResult) => void }) {
      const presetState = usePresets({
        prefKey: 'search',
        allProjectKeys: ['gateway', 'order-core'],
      });
      const workbench = useWorkbenchData();
      capture?.(presetState);
      return (
        <div>
          <output data-testid={`${name}-hook`}>{presetState.presets.map((preset) => preset.id).join(',')}</output>
          <output data-testid={`${name}-shared`}>{workbench.presets.map((preset) => preset.id).join(',')}</output>
          <output data-testid={`${name}-error`}>{workbench.error ?? ''}</output>
        </div>
      );
    }

    render(
      <WorkbenchDataProvider>
        <PresetConsumer name="first" capture={(value) => { firstHook = value; }} />
        <PresetConsumer name="second" />
      </WorkbenchDataProvider>,
    );
    await waitFor(() => expect(screen.getByTestId('first-hook')).toHaveTextContent('old'));
    expect(screen.getByTestId('second-hook')).toHaveTextContent('old');

    act(() => firstHook!.savePresets(newPresets));
    await waitFor(() => expect(screen.getByTestId('first-error')).toHaveTextContent('preset write failed'));
    expect(screen.getByTestId('first-hook')).toHaveTextContent('old');
    expect(screen.getByTestId('second-hook')).toHaveTextContent('old');
    expect(screen.getByTestId('first-shared')).toHaveTextContent('old');
    expect(screen.getByTestId('second-shared')).toHaveTextContent('old');
  });
});
