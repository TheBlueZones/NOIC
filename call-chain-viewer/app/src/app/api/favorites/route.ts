// 收藏 API — CRUD，数据存 semantics.db

import { NextRequest } from 'next/server';
import { getSemanticsDb, normalizeProjectKey, withSemanticsDb } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { favoriteIdFromHref } from '@/lib/favorite-id';

interface FavoriteRow {
  id: string;
  type: string;
  title: string;
  subtitle: string | null;
  href: string;
  created_at: number;
}

function normalizeFavoriteHref(href: string): string {
  try {
    const url = new URL(href, 'http://local');
    const project = url.searchParams.get('project');
    if (project) {
      url.searchParams.set('project', normalizeProjectKey(project));
    }
    return `${url.pathname}${url.search}${url.hash}`;
  } catch {
    return href;
  }
}

function normalizeFavoriteSubtitle(subtitle: string | null): string | null {
  if (!subtitle) return subtitle;
  return normalizeProjectKey(subtitle);
}

function normalizeFavorite(row: FavoriteRow): FavoriteRow {
  return {
    ...row,
    subtitle: normalizeFavoriteSubtitle(row.subtitle),
    href: normalizeFavoriteHref(row.href),
  };
}

// 确保表存在
function ensureTable() {
  withSemanticsDb(db => {
    db.prepare(`
      CREATE TABLE IF NOT EXISTS favorites (
        id TEXT PRIMARY KEY,
        type TEXT NOT NULL,
        title TEXT NOT NULL,
        subtitle TEXT,
        href TEXT NOT NULL,
        created_at INTEGER NOT NULL
      )
    `).run();
  });
}

function migrateProjectScopedFavoriteIds() {
  withSemanticsDb(db => {
    const rows = db.prepare(`
      SELECT * FROM favorites
      WHERE type IN ('method', 'chain')
      ORDER BY created_at DESC
    `).all() as FavoriteRow[];
    const findById = db.prepare('SELECT id FROM favorites WHERE id = ?');
    const updateRow = db.prepare(`
      UPDATE favorites
      SET id = ?, subtitle = ?, href = ?
      WHERE id = ?
    `);
    const deleteRow = db.prepare('DELETE FROM favorites WHERE id = ?');

    db.transaction(() => {
      for (const row of rows) {
        const normalized = normalizeFavorite(row);
        const canonicalId = favoriteIdFromHref(
          normalized.type,
          normalized.id,
          normalized.href
        );

        if (canonicalId !== row.id && findById.get(canonicalId)) {
          deleteRow.run(row.id);
          continue;
        }

        updateRow.run(
          canonicalId,
          normalized.subtitle,
          normalized.href,
          row.id
        );
      }
    })();
  });
}

let tableReady = false;

function init() {
  if (!tableReady) {
    ensureTable();
    migrateProjectScopedFavoriteIds();
    tableReady = true;
  }
}

/** GET — 查询收藏列表 */
export async function GET(request: NextRequest) {
  try {
    init();
    const type = request.nextUrl.searchParams.get('type');
    const db = getSemanticsDb();

    let rows: FavoriteRow[];
    if (type) {
      rows = db.prepare('SELECT * FROM favorites WHERE type = ? ORDER BY created_at DESC').all(type) as FavoriteRow[];
    } else {
      rows = db.prepare('SELECT * FROM favorites ORDER BY created_at DESC').all() as FavoriteRow[];
    }

    return ok({ favorites: rows.map(normalizeFavorite) });
  } catch (e) {
    return fail(e instanceof Error ? e.message : 'Failed to fetch favorites');
  }
}

/** POST — 添加收藏 */
export async function POST(request: NextRequest) {
  try {
    init();
    const body = await request.json();
    const { id, type, title, subtitle, href } = body;

    if (!id || !type || !title || !href) {
      return badRequest('id, type, title, href are required');
    }

    const normalizedHref = normalizeFavoriteHref(href);
    const canonicalId = favoriteIdFromHref(type, id, normalizedHref);
    const result = withSemanticsDb(db =>
      db.prepare(`
        INSERT OR IGNORE INTO favorites (id, type, title, subtitle, href, created_at)
        VALUES (?, ?, ?, ?, ?, ?)
      `).run(
        canonicalId,
        type,
        title,
        normalizeFavoriteSubtitle(subtitle || null),
        normalizedHref,
        Date.now()
      )
    );

    return ok({ id: canonicalId, added: result.changes > 0 });
  } catch (e) {
    return fail(e instanceof Error ? e.message : 'Failed to add favorite');
  }
}

/** DELETE — 删除收藏 */
export async function DELETE(request: NextRequest) {
  try {
    init();
    const id = request.nextUrl.searchParams.get('id');
    if (!id) return badRequest('id is required');

    const result = withSemanticsDb(db =>
      db.prepare('DELETE FROM favorites WHERE id = ?').run(id)
    );

    return ok({ deleted: result.changes > 0 });
  } catch (e) {
    return fail(e instanceof Error ? e.message : 'Failed to delete favorite');
  }
}
