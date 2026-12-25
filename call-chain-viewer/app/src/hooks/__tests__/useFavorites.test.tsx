// @vitest-environment jsdom

import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useFavorites, type FavoriteItem } from '@/hooks/useFavorites';

const favorite: Omit<FavoriteItem, 'created_at'> = {
  id: 'fav-order-create',
  type: 'method',
  title: 'OrderController#create',
  subtitle: 'gateway',
  href: '/chain/order-create?project=gateway',
};

function jsonResponse(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), { status });
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((resolvePromise) => {
    resolve = resolvePromise;
  });
  return { promise, resolve };
}

describe('useFavorites', () => {
  const fetchMock = vi.fn();

  beforeEach(() => {
    fetchMock.mockReset();
    vi.stubGlobal('fetch', fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('exposes an initial GET 500 instead of treating it as an empty collection', async () => {
    fetchMock.mockResolvedValue(
      jsonResponse({ error: 'fixture failure' }, 500)
    );
    const { result } = renderHook(() => useFavorites());

    await waitFor(() =>
      expect(result.current.loadError).toBe('加载收藏失败：HTTP 500')
    );

    expect(result.current.loaded).toBe(false);
    expect(result.current.favorites).toEqual([]);
  });

  it('exposes an initial GET network failure instead of treating it as an empty collection', async () => {
    fetchMock.mockRejectedValue(new Error('网络不可用'));
    const { result } = renderHook(() => useFavorites());

    await waitFor(() =>
      expect(result.current.loadError).toBe('加载收藏失败：网络不可用')
    );

    expect(result.current.loaded).toBe(false);
    expect(result.current.favorites).toEqual([]);
  });

  it('becomes loaded only after a retry successfully reloads favorites', async () => {
    const reloadRequest = deferred<Response>();
    fetchMock
      .mockResolvedValueOnce(jsonResponse({ error: 'fixture failure' }, 500))
      .mockReturnValueOnce(reloadRequest.promise);
    const { result } = renderHook(() => useFavorites());

    await waitFor(() =>
      expect(result.current.loadError).toBe('加载收藏失败：HTTP 500')
    );

    expect(result.current.loaded).toBe(false);
    expect(result.current.reload).toBeTypeOf('function');
    act(() => result.current.reload());
    expect(result.current.loaded).toBe(false);

    await act(async () => {
      reloadRequest.resolve(
        jsonResponse({ favorites: [{ ...favorite, created_at: 1 }] })
      );
      await Promise.resolve();
    });

    await waitFor(() => expect(result.current.loaded).toBe(true));
    expect(result.current.loadError).toBeNull();
    expect(result.current.favorites).toEqual([
      { ...favorite, created_at: 1 },
    ]);
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it('rolls back an optimistic add when the API returns a non-ok response', async () => {
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/favorites' && !init?.method)
          return Promise.resolve(jsonResponse({ favorites: [] }));
        if (String(input) === '/api/favorites' && init?.method === 'POST')
          return Promise.resolve(
            jsonResponse({ error: 'fixture failure' }, 500)
          );
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const { result } = renderHook(() => useFavorites());
    await waitFor(() => expect(result.current.loaded).toBe(true));

    await act(async () => {
      await expect(result.current.addFavorite(favorite)).rejects.toThrow(
        '添加收藏失败'
      );
    });

    expect(result.current.favorites).toEqual([]);
  });

  it('rolls back an optimistic add after a network failure', async () => {
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/favorites' && !init?.method)
          return Promise.resolve(jsonResponse({ favorites: [] }));
        if (String(input) === '/api/favorites' && init?.method === 'POST')
          return Promise.reject(new Error('网络不可用'));
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const { result } = renderHook(() => useFavorites());
    await waitFor(() => expect(result.current.loaded).toBe(true));

    await act(async () => {
      await expect(result.current.addFavorite(favorite)).rejects.toThrow(
        '添加收藏失败'
      );
    });

    expect(result.current.favorites).toEqual([]);
  });

  it.each([
    [
      'a non-ok response',
      () => Promise.resolve(jsonResponse({ error: 'fixture failure' }, 500)),
    ],
    ['a network failure', () => Promise.reject(new Error('网络不可用'))],
  ])(
    'rolls back an optimistic deletion after %s',
    async (_description, deleteRequest) => {
      fetchMock.mockImplementation(
        (input: RequestInfo | URL, init?: RequestInit) => {
          if (String(input) === '/api/favorites' && !init?.method)
            return Promise.resolve(
              jsonResponse({ favorites: [{ ...favorite, created_at: 1 }] })
            );
          if (
            String(input).startsWith('/api/favorites?') &&
            init?.method === 'DELETE'
          )
            return deleteRequest();
          throw new Error(`Unexpected request: ${String(input)}`);
        }
      );
      const { result } = renderHook(() => useFavorites());
      await waitFor(() => expect(result.current.loaded).toBe(true));

      await act(async () => {
        await expect(
          result.current.removeFavorite(favorite.id)
        ).rejects.toThrow('删除收藏失败');
      });

      expect(result.current.favorites).toEqual([
        { ...favorite, created_at: 1 },
      ]);
    }
  );

  it('does not let a stale initial load overwrite a completed optimistic add', async () => {
    const initialLoad = deferred<Response>();
    const addRequest = deferred<Response>();
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/favorites' && !init?.method) {
          return initialLoad.promise;
        }
        if (String(input) === '/api/favorites' && init?.method === 'POST') {
          return addRequest.promise;
        }
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const { result } = renderHook(() => useFavorites());
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith('/api/favorites')
    );

    let add: Promise<void>;
    act(() => {
      add = result.current.addFavorite(favorite);
    });
    expect(result.current.favorites).toHaveLength(1);

    await act(async () => {
      addRequest.resolve(jsonResponse({ added: true }));
      await add!;
    });
    await act(async () => {
      initialLoad.resolve(jsonResponse({ favorites: [] }));
      await Promise.resolve();
    });

    expect(result.current.favorites).toHaveLength(1);
    expect(result.current.isFavorited(favorite.id)).toBe(true);
  });

  it('serializes a remove followed by an add for the same favorite', async () => {
    const deleteRequest = deferred<Response>();
    const addRequest = deferred<Response>();
    fetchMock.mockImplementation(
      (input: RequestInfo | URL, init?: RequestInit) => {
        if (String(input) === '/api/favorites' && !init?.method) {
          return Promise.resolve(
            jsonResponse({ favorites: [{ ...favorite, created_at: 1 }] })
          );
        }
        if (
          String(input).startsWith('/api/favorites?') &&
          init?.method === 'DELETE'
        ) {
          return deleteRequest.promise;
        }
        if (String(input) === '/api/favorites' && init?.method === 'POST') {
          return addRequest.promise;
        }
        throw new Error(`Unexpected request: ${String(input)}`);
      }
    );
    const { result } = renderHook(() => useFavorites());
    await waitFor(() => expect(result.current.loaded).toBe(true));

    let remove: Promise<void>;
    let add: Promise<void>;
    act(() => {
      remove = result.current.removeFavorite(favorite.id);
      add = result.current.addFavorite(favorite);
    });

    expect(result.current.isFavoritePending(favorite.id)).toBe(true);
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        expect.stringContaining('/api/favorites?id='),
        expect.objectContaining({ method: 'DELETE' })
      )
    );
    expect(
      fetchMock.mock.calls.some(
        ([input, init]) =>
          String(input) === '/api/favorites' &&
          (init as RequestInit | undefined)?.method === 'POST'
      )
    ).toBe(false);

    await act(async () => {
      deleteRequest.resolve(jsonResponse({ deleted: true }));
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(fetchMock).toHaveBeenCalledWith(
        '/api/favorites',
        expect.objectContaining({ method: 'POST' })
      )
    );
    await act(async () => {
      addRequest.resolve(jsonResponse({ added: true }));
      await Promise.all([remove!, add!]);
    });

    expect(result.current.isFavorited(favorite.id)).toBe(true);
    expect(result.current.isFavoritePending(favorite.id)).toBe(false);
  });
});
