// 收藏夹 Hook — semantics.db 持久化

'use client';

import { useCallback, useEffect, useRef, useState } from 'react';

export interface FavoriteItem {
  /** 唯一标识 */
  id: string;
  /** 类型 */
  type: 'chain' | 'method' | 'table' | 'impact';
  /** 显示标题 */
  title: string;
  /** 副标题（如项目名、URI 等） */
  subtitle?: string;
  /** 跳转路径 */
  href: string;
  /** 收藏时间 */
  created_at?: number;
}

function operationError(action: string, reason: unknown): Error {
  const detail =
    reason instanceof Error && reason.message ? reason.message : '请求失败';
  return new Error(`${action}失败：${detail}`);
}

async function ensureSuccessfulMutation(
  request: Promise<Response>,
  action: string
): Promise<void> {
  try {
    const response = await request;
    if (!response.ok) {
      throw new Error(`HTTP ${response.status}`);
    }
  } catch (reason) {
    throw operationError(action, reason);
  }
}

export function useFavorites() {
  const [favorites, setFavorites] = useState<FavoriteItem[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [loadAttempt, setLoadAttempt] = useState(0);
  const [pendingFavoriteIds, setPendingFavoriteIds] = useState<Set<string>>(
    () => new Set()
  );
  const favoritesRef = useRef<FavoriteItem[]>([]);
  const mutationSequenceRef = useRef(0);
  const mutationVersionsRef = useRef(new Map<string, number>());
  const mutationQueuesRef = useRef(new Map<string, Promise<void>>());
  const pendingCountsRef = useRef(new Map<string, number>());

  const replaceFavorites = useCallback((next: FavoriteItem[]) => {
    favoritesRef.current = next;
    setFavorites(next);
  }, []);

  const beginPending = useCallback((id: string) => {
    const nextCount = (pendingCountsRef.current.get(id) ?? 0) + 1;
    pendingCountsRef.current.set(id, nextCount);
    setPendingFavoriteIds((current) => {
      if (current.has(id)) return current;
      return new Set(current).add(id);
    });
  }, []);

  const endPending = useCallback((id: string) => {
    const remaining = (pendingCountsRef.current.get(id) ?? 1) - 1;
    if (remaining > 0) {
      pendingCountsRef.current.set(id, remaining);
      return;
    }
    pendingCountsRef.current.delete(id);
    setPendingFavoriteIds((current) => {
      if (!current.has(id)) return current;
      const next = new Set(current);
      next.delete(id);
      return next;
    });
  }, []);

  const nextMutationVersion = useCallback((id: string) => {
    mutationSequenceRef.current += 1;
    const version = mutationSequenceRef.current;
    mutationVersionsRef.current.set(id, version);
    return version;
  }, []);

  const enqueueMutation = useCallback(
    (id: string, run: () => Promise<void>): Promise<void> => {
      const previous = mutationQueuesRef.current.get(id) ?? Promise.resolve();
      const request = previous.then(run);
      const tail = request.catch(() => undefined);
      mutationQueuesRef.current.set(id, tail);
      void tail.finally(() => {
        if (mutationQueuesRef.current.get(id) === tail) {
          mutationQueuesRef.current.delete(id);
        }
      });
      return request;
    },
    []
  );

  const reload = useCallback(() => {
    setLoadAttempt((attempt) => attempt + 1);
  }, []);

  useEffect(() => {
    let active = true;
    const readVersion = mutationSequenceRef.current;
    setLoaded(false);
    setLoadError(null);

    void fetch('/api/favorites')
      .then(async (response) => {
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        return response.json() as Promise<{ favorites?: FavoriteItem[] }>;
      })
      .then((data) => {
        if (!active) return;
        const protectedIds = new Set(
          Array.from(mutationVersionsRef.current.entries())
            .filter(([, version]) => version > readVersion)
            .map(([id]) => id)
        );
        if (protectedIds.size === 0) {
          replaceFavorites(data.favorites || []);
        } else {
          const localById = new Map(
            favoritesRef.current.map((favorite) => [favorite.id, favorite])
          );
          const serverFavorites = (data.favorites || []).filter(
            (favorite) => !protectedIds.has(favorite.id)
          );
          const localFavorites = Array.from(protectedIds)
            .map((id) => localById.get(id))
            .filter((favorite): favorite is FavoriteItem => Boolean(favorite));
          replaceFavorites([...localFavorites, ...serverFavorites]);
        }
        setLoaded(true);
      })
      .catch((reason) => {
        if (active) {
          setLoadError(operationError('加载收藏', reason).message);
        }
      });

    return () => {
      active = false;
    };
  }, [loadAttempt, replaceFavorites]);

  const addFavorite = useCallback(
    async (item: Omit<FavoriteItem, 'created_at'>) => {
      if (favoritesRef.current.some((favorite) => favorite.id === item.id)) {
        return;
      }
      const version = nextMutationVersion(item.id);
      const optimisticItem: FavoriteItem = { ...item, created_at: Date.now() };
      beginPending(item.id);
      replaceFavorites([optimisticItem, ...favoritesRef.current]);

      try {
        await enqueueMutation(item.id, () =>
          ensureSuccessfulMutation(
            fetch('/api/favorites', {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify(item),
            }),
            '添加收藏'
          )
        );
      } catch (reason) {
        if (mutationVersionsRef.current.get(item.id) === version) {
          replaceFavorites(
            favoritesRef.current.filter((favorite) => favorite.id !== item.id)
          );
        }
        throw reason;
      } finally {
        endPending(item.id);
      }
    },
    [
      beginPending,
      endPending,
      enqueueMutation,
      nextMutationVersion,
      replaceFavorites,
    ]
  );

  const removeFavorite = useCallback(
    async (id: string) => {
      const current = favoritesRef.current;
      const removedIndex = current.findIndex((favorite) => favorite.id === id);
      if (removedIndex === -1) return;

      const version = nextMutationVersion(id);
      const removed = current[removedIndex];
      beginPending(id);
      replaceFavorites(current.filter((favorite) => favorite.id !== id));

      try {
        await enqueueMutation(id, () =>
          ensureSuccessfulMutation(
            fetch(`/api/favorites?id=${encodeURIComponent(id)}`, {
              method: 'DELETE',
            }),
            '删除收藏'
          )
        );
      } catch (reason) {
        if (
          mutationVersionsRef.current.get(id) === version &&
          !favoritesRef.current.some((favorite) => favorite.id === id)
        ) {
          const restored = [...favoritesRef.current];
          restored.splice(Math.min(removedIndex, restored.length), 0, removed);
          replaceFavorites(restored);
        }
        throw reason;
      } finally {
        endPending(id);
      }
    },
    [
      beginPending,
      endPending,
      enqueueMutation,
      nextMutationVersion,
      replaceFavorites,
    ]
  );

  const isFavorited = useCallback(
    (id: string) => favorites.some((favorite) => favorite.id === id),
    [favorites]
  );

  const isFavoritePending = useCallback(
    (id: string) => pendingFavoriteIds.has(id),
    [pendingFavoriteIds]
  );

  const toggleFavorite = useCallback(
    async (item: Omit<FavoriteItem, 'created_at'>) => {
      if (favoritesRef.current.some((favorite) => favorite.id === item.id)) {
        await removeFavorite(item.id);
      } else {
        await addFavorite(item);
      }
    },
    [addFavorite, removeFavorite]
  );

  return {
    favorites,
    loaded,
    loadError,
    reload,
    addFavorite,
    removeFavorite,
    isFavorited,
    isFavoritePending,
    toggleFavorite,
  };
}
