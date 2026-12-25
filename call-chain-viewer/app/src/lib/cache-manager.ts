// 统一缓存管理 — LRU + TTL + 文件 mtime 失效

import fs from 'fs';
import { CONFIG } from './config';

interface CacheEntry<T> {
  data: T;
  timestamp: number;
}

export class CacheManager<T> {
  private cache = new Map<string, CacheEntry<T>>();
  private maxSize: number;
  private ttlMs: number;
  /** 可选：关联文件路径，文件 mtime 变化时清空缓存 */
  private watchFilePath?: string;
  private lastMtime = 0;

  constructor(options?: {
    maxSize?: number;
    ttlMs?: number;
    watchFilePath?: string;
  }) {
    this.maxSize = options?.maxSize ?? CONFIG.cache.maxSize;
    this.ttlMs = options?.ttlMs ?? CONFIG.cache.ttlMs;
    this.watchFilePath = options?.watchFilePath;
    if (this.watchFilePath) {
      this.lastMtime = this.getFileMtime();
    }
  }

  private getFileMtime(): number {
    if (!this.watchFilePath) return 0;
    try {
      return fs.statSync(this.watchFilePath).mtimeMs;
    } catch {
      return 0;
    }
  }

  /** 检查关联文件是否变化，变化则清空缓存 */
  private checkFileInvalidation(): void {
    if (!this.watchFilePath) return;
    const currentMtime = this.getFileMtime();
    if (currentMtime !== this.lastMtime) {
      this.cache.clear();
      this.lastMtime = currentMtime;
    }
  }

  get(key: string): T | null {
    this.checkFileInvalidation();

    const entry = this.cache.get(key);
    if (!entry) return null;

    // TTL 过期
    if (Date.now() - entry.timestamp > this.ttlMs) {
      this.cache.delete(key);
      return null;
    }

    // LRU：移到末尾
    this.cache.delete(key);
    this.cache.set(key, entry);
    return entry.data;
  }

  set(key: string, data: T): void {
    // 淘汰最早的
    if (this.cache.size >= this.maxSize) {
      const firstKey = this.cache.keys().next().value;
      if (firstKey !== undefined) this.cache.delete(firstKey);
    }
    this.cache.set(key, { data, timestamp: Date.now() });
  }

  clear(): void {
    this.cache.clear();
  }

  get size(): number {
    return this.cache.size;
  }
}
