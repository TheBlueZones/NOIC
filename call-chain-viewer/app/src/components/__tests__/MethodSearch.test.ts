// @vitest-environment jsdom

import { act, fireEvent, render, screen } from '@testing-library/react';
import { createElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { buildChainHref, MethodSearch } from '@/components/MethodSearch';

const { routerPush, toggleFavorite } = vi.hoisted(() => ({
  routerPush: vi.fn(),
  toggleFavorite: vi.fn(),
}));

vi.mock('next/navigation', () => ({
  useRouter: () => ({ push: routerPush }),
}));

vi.mock('@/hooks/useFavorites', () => ({
  useFavorites: () => ({
    loaded: true,
    isFavorited: () => false,
    isFavoritePending: () => false,
    toggleFavorite,
  }),
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

function methodResult(
  simpleClassName: string,
  methodName: string,
  project = 'gateway',
  methodHash = `${simpleClassName}-${methodName}`
) {
  return {
    project,
    methodHash,
    simpleClassName,
    methodName,
    className: `com.example.${simpleClassName}`,
    fullMethod: `void ${methodName}()`,
    returnType: 'void',
  };
}

async function advanceSearchDebounce() {
  await act(async () => {
    vi.advanceTimersByTime(300);
  });
}

async function resolveResponse(
  request: ReturnType<typeof deferred<Response>>,
  body: unknown,
  status = 200
) {
  await act(async () => {
    request.resolve(
      new Response(JSON.stringify(body), {
        status,
        headers: { 'Content-Type': 'application/json' },
      })
    );
    await Promise.resolve();
  });
}

describe('buildChainHref', () => {
  it('keeps a hash marker inside the encoded route segment', () => {
    expect(
      buildChainHref({
        methodHash: 'abc==#126',
        project: 'gateway',
        showUri: '/v2/orders/save/{id}',
      })
    ).toBe(
      '/chain/abc%3D%3D%23126?project=gateway&uri=%2Fv2%2Forders%2Fsave%2F%7Bid%7D'
    );
  });
});

describe('MethodSearch request ownership', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    routerPush.mockReset();
    toggleFavorite.mockReset();
  });

  afterEach(() => {
    vi.clearAllTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('keeps the newest results when an earlier request resolves late', async () => {
    const earlier = deferred<Response>();
    const newest = deferred<Response>();
    const fetchMock = vi
      .fn()
      .mockReturnValueOnce(earlier.promise)
      .mockReturnValueOnce(newest.promise);
    vi.stubGlobal('fetch', fetchMock);

    render(createElement(MethodSearch, { showActions: false }));
    const input = screen.getByRole('combobox');

    fireEvent.change(input, { target: { value: 'earlier' } });
    await advanceSearchDebounce();
    fireEvent.change(input, { target: { value: 'newest' } });
    await advanceSearchDebounce();
    expect(fetchMock).toHaveBeenCalledTimes(2);

    await resolveResponse(newest, {
      methods: [methodResult('NewestService', 'latest')],
    });
    expect(
      screen.getByRole('button', { name: /NewestService#latest/ })
    ).toBeInTheDocument();

    await resolveResponse(earlier, {
      methods: [methodResult('StaleService', 'outdated')],
    });
    expect(
      screen.queryByRole('button', { name: /StaleService#outdated/ })
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /NewestService#latest/ })
    ).toBeInTheDocument();
  });

  it('invalidates an in-flight request when the query is cleared', async () => {
    const stale = deferred<Response>();
    const fetchMock = vi.fn().mockReturnValueOnce(stale.promise);
    vi.stubGlobal('fetch', fetchMock);

    const { container } = render(
      createElement(MethodSearch, { showActions: false })
    );
    const input = screen.getByRole('combobox');

    fireEvent.change(input, { target: { value: 'stale' } });
    await advanceSearchDebounce();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(container.querySelector('.animate-spin')).toBeInTheDocument();

    fireEvent.change(input, { target: { value: '' } });
    await advanceSearchDebounce();
    expect(container.querySelector('.animate-spin')).not.toBeInTheDocument();

    await resolveResponse(stale, { error: 'stale request failed' }, 500);
    expect(screen.queryByText('stale request failed')).not.toBeInTheDocument();
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
    expect(container.querySelector('.animate-spin')).not.toBeInTheDocument();
  });

  it('keeps same-hash favorites isolated by project', async () => {
    const request = deferred<Response>();
    vi.stubGlobal('fetch', vi.fn().mockReturnValueOnce(request.promise));

    render(createElement(MethodSearch));
    fireEvent.change(screen.getByRole('combobox'), {
      target: { value: 'shared' },
    });
    await advanceSearchDebounce();
    await resolveResponse(request, {
      methods: [
        methodResult('SharedService', 'run', 'project-a', 'shared#hash'),
        methodResult('SharedService', 'run', 'project-b', 'shared#hash'),
      ],
    });

    const favoriteButtons = screen.getAllByRole('button', { name: '☆ 收藏' });
    fireEvent.click(favoriteButtons[0]);
    fireEvent.click(favoriteButtons[1]);

    expect(toggleFavorite).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        id: 'favorite:method:project-a:shared%23hash',
      })
    );
    expect(toggleFavorite).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({
        id: 'favorite:method:project-b:shared%23hash',
      })
    );
  });

  it('immediately searches the current query when the project filter expands', async () => {
    const initialRequest = deferred<Response>();
    const expandedRequest = deferred<Response>();
    const fetchMock = vi
      .fn()
      .mockReturnValueOnce(initialRequest.promise)
      .mockReturnValueOnce(expandedRequest.promise);
    vi.stubGlobal('fetch', fetchMock);

    const { rerender } = render(
      createElement(MethodSearch, {
        showActions: false,
        projectFilter: ['project-a'],
      })
    );
    fireEvent.change(screen.getByRole('combobox'), {
      target: { value: 'shared' },
    });
    await advanceSearchDebounce();
    await resolveResponse(initialRequest, {
      methods: [
        methodResult('ProjectAService', 'run', 'project-a', 'shared-a'),
      ],
    });

    rerender(
      createElement(MethodSearch, {
        showActions: false,
        projectFilter: ['project-a', 'project-b'],
      })
    );

    expect(fetchMock).toHaveBeenCalledTimes(2);
    expect(fetchMock).toHaveBeenNthCalledWith(
      2,
      '/api/methods?limit=20&q=shared&projects=project-a%2Cproject-b'
    );

    await resolveResponse(expandedRequest, {
      methods: [
        methodResult('ProjectBService', 'run', 'project-b', 'shared-b'),
      ],
    });
    expect(
      screen.getByRole('button', { name: /ProjectBService#run/ })
    ).toBeInTheDocument();
  });

  it('invalidates old results and requests when the project filter narrows', async () => {
    const initialRequest = deferred<Response>();
    const staleRequest = deferred<Response>();
    const narrowedRequest = deferred<Response>();
    const fetchMock = vi
      .fn()
      .mockReturnValueOnce(initialRequest.promise)
      .mockReturnValueOnce(staleRequest.promise)
      .mockReturnValueOnce(narrowedRequest.promise);
    vi.stubGlobal('fetch', fetchMock);
    const onSelect = vi.fn();

    const { rerender } = render(
      createElement(MethodSearch, {
        onSelect,
        showActions: false,
        projectFilter: ['project-a', 'project-b'],
      })
    );
    const input = screen.getByRole('combobox');
    fireEvent.change(input, {
      target: { value: 'shared' },
    });
    await advanceSearchDebounce();
    await resolveResponse(initialRequest, {
      methods: [
        methodResult('ProjectBService', 'run', 'project-b', 'shared-hash'),
      ],
    });
    expect(
      screen.getByRole('button', { name: /ProjectBService#run/ })
    ).toBeInTheDocument();
    fireEvent.keyDown(input, { key: 'ArrowDown' });

    fireEvent.change(input, { target: { value: 'pending' } });
    await advanceSearchDebounce();

    rerender(
      createElement(MethodSearch, {
        onSelect,
        showActions: false,
        projectFilter: ['project-a'],
      })
    );

    expect(
      screen.queryByRole('button', { name: /ProjectBService#run/ })
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onSelect).not.toHaveBeenCalled();

    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(fetchMock).toHaveBeenNthCalledWith(
      3,
      '/api/methods?limit=20&q=pending&projects=project-a'
    );

    await resolveResponse(staleRequest, {
      methods: [
        methodResult('StaleProjectAService', 'run', 'project-a', 'stale-a'),
      ],
    });
    expect(
      screen.queryByRole('button', { name: /StaleProjectAService#run/ })
    ).not.toBeInTheDocument();

    await resolveResponse(narrowedRequest, {
      methods: [
        methodResult('FreshProjectAService', 'run', 'project-a', 'fresh-a'),
      ],
    });
    expect(
      screen.getByRole('button', { name: /FreshProjectAService#run/ })
    ).toBeInTheDocument();
  });
});
