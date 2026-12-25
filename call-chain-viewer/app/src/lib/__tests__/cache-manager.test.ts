import { describe, it, expect, vi, beforeEach } from 'vitest';
import { CacheManager } from '@/lib/cache-manager';

// Mock CONFIG
vi.mock('@/lib/config', () => ({
  CONFIG: {
    cache: { maxSize: 5, ttlMs: 1000 },
  },
}));

// Mock fs
vi.mock('fs', () => ({
  default: {
    statSync: vi.fn(() => ({ mtimeMs: 100 })),
  },
}));

describe('CacheManager', () => {
  let cache: CacheManager<string>;

  beforeEach(() => {
    cache = new CacheManager<string>({ maxSize: 5, ttlMs: 1000 });
  });

  it('should store and retrieve values', () => {
    cache.set('key1', 'value1');
    expect(cache.get('key1')).toBe('value1');
  });

  it('should return null for missing keys', () => {
    expect(cache.get('nonexistent')).toBeNull();
  });

  it('should evict oldest entry when maxSize exceeded', () => {
    for (let i = 0; i < 6; i++) {
      cache.set(`key${i}`, `value${i}`);
    }
    // key0 should be evicted (oldest)
    expect(cache.get('key0')).toBeNull();
    expect(cache.get('key5')).toBe('value5');
    expect(cache.size).toBe(5);
  });

  it('should expire entries after TTL', () => {
    cache.set('key1', 'value1');
    expect(cache.get('key1')).toBe('value1');

    // Advance time past TTL
    vi.useFakeTimers();
    vi.advanceTimersByTime(1500);
    expect(cache.get('key1')).toBeNull();
    vi.useRealTimers();
  });

  it('should promote accessed entries (LRU)', () => {
    cache.set('a', '1');
    cache.set('b', '2');
    cache.set('c', '3');
    cache.set('d', '4');
    cache.set('e', '5');

    // Access 'a' to promote it
    cache.get('a');

    // Add one more to trigger eviction
    cache.set('f', '6');

    // 'b' should be evicted (oldest non-accessed), 'a' should survive
    expect(cache.get('b')).toBeNull();
    expect(cache.get('a')).toBe('1');
  });

  it('should clear all entries', () => {
    cache.set('key1', 'value1');
    cache.set('key2', 'value2');
    cache.clear();
    expect(cache.size).toBe(0);
    expect(cache.get('key1')).toBeNull();
  });

  it('should track size correctly', () => {
    expect(cache.size).toBe(0);
    cache.set('a', '1');
    expect(cache.size).toBe(1);
    cache.set('b', '2');
    expect(cache.size).toBe(2);
  });

  it('should invalidate cache when watched file mtime changes', async () => {
    const fs = await import('fs');
    const statSync = vi.mocked(fs.default.statSync);
    const fileStats = (mtimeMs: number) => ({ mtimeMs }) as ReturnType<typeof fs.default.statSync>;

    statSync.mockReturnValue(fileStats(100));
    const watchedCache = new CacheManager<string>({ watchFilePath: '/tmp/test.db' });

    watchedCache.set('key1', 'value1');
    expect(watchedCache.get('key1')).toBe('value1');

    // Simulate file change
    statSync.mockReturnValue(fileStats(200));
    expect(watchedCache.get('key1')).toBeNull();
  });
});
