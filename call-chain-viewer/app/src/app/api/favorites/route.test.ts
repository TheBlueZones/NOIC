import Database from 'better-sqlite3';
import { afterAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { NextRequest } from 'next/server';
import { buildFavoriteId } from '@/lib/favorite-id';

let database: Database.Database;

vi.mock('@/lib/jacg-db', () => ({
  getSemanticsDb: () => database,
  normalizeProjectKey: (project: string) => project.trim(),
  withSemanticsDb: <T,>(run: (db: Database.Database) => T) => run(database),
}));

import { DELETE, GET, POST } from './route';

interface StoredFavorite {
  id: string;
  type: string;
  title: string;
  subtitle: string | null;
  href: string;
  created_at: number;
}

function createFavoriteTable() {
  database.exec(`
    CREATE TABLE IF NOT EXISTS favorites (
      id TEXT PRIMARY KEY,
      type TEXT NOT NULL,
      title TEXT NOT NULL,
      subtitle TEXT,
      href TEXT NOT NULL,
      created_at INTEGER NOT NULL
    )
  `);
}

function insertFavorite(favorite: StoredFavorite) {
  database.prepare(`
    INSERT INTO favorites (id, type, title, subtitle, href, created_at)
    VALUES (@id, @type, @title, @subtitle, @href, @created_at)
  `).run(favorite);
}

function postFavorite(body: Record<string, unknown>) {
  return POST(new NextRequest('http://localhost/api/favorites', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }));
}

describe('/api/favorites project-scoped identity', () => {
  beforeEach(() => {
    database ??= new Database(':memory:');
    createFavoriteTable();
    database.prepare('DELETE FROM favorites').run();
  });

  afterAll(() => {
    database.close();
  });

  it('physically migrates legacy ids and preserves an existing canonical row on conflict', async () => {
    insertFavorite({
      id: 'method-shared#hash',
      type: 'method',
      title: 'Legacy method',
      subtitle: ' project-a ',
      href: '/chain/shared%23hash?project=%20project-a%20',
      created_at: 10,
    });
    insertFavorite({
      id: 'chain-shared#hash',
      type: 'chain',
      title: 'Legacy chain',
      subtitle: 'project-b',
      href: '/chain/shared%23hash?project=project-b&view=tree',
      created_at: 20,
    });
    const existingCanonicalId = buildFavoriteId(
      'method',
      'existing#hash',
      'project-c'
    );
    insertFavorite({
      id: existingCanonicalId,
      type: 'method',
      title: 'Canonical copy',
      subtitle: 'project-c',
      href: '/chain/existing%23hash?project=project-c',
      created_at: 30,
    });
    insertFavorite({
      id: 'method-existing#hash',
      type: 'method',
      title: 'Legacy copy',
      subtitle: 'project-c',
      href: '/chain/existing%23hash?project=project-c',
      created_at: 40,
    });

    const response = await GET(
      new NextRequest('http://localhost/api/favorites')
    );

    expect(response.status).toBe(200);
    const rows = database.prepare(
      'SELECT * FROM favorites ORDER BY created_at ASC'
    ).all() as StoredFavorite[];
    expect(rows).toEqual([
      expect.objectContaining({
        id: buildFavoriteId('method', 'shared#hash', 'project-a'),
        subtitle: 'project-a',
        href: '/chain/shared%23hash?project=project-a',
      }),
      expect.objectContaining({
        id: buildFavoriteId('chain', 'shared#hash', 'project-b'),
        href: '/chain/shared%23hash?project=project-b&view=tree',
      }),
      expect.objectContaining({
        id: existingCanonicalId,
        title: 'Canonical copy',
        created_at: 30,
      }),
    ]);
  });

  it('canonicalizes POST ids, reports actual inserts, and keeps the same hash in two projects', async () => {
    const baseFavorite = {
      id: 'method-shared#hash',
      type: 'method',
      title: 'Shared method',
      subtitle: 'project-a',
    };

    const projectA = await postFavorite({
      ...baseFavorite,
      href: '/chain/shared%23hash?project=project-a',
    });
    const projectB = await postFavorite({
      ...baseFavorite,
      subtitle: 'project-b',
      href: '/chain/shared%23hash?project=project-b',
    });
    const duplicateA = await postFavorite({
      ...baseFavorite,
      href: '/chain/shared%23hash?project=project-a',
    });

    await expect(projectA.json()).resolves.toMatchObject({
      success: true,
      id: buildFavoriteId('method', 'shared#hash', 'project-a'),
      added: true,
    });
    await expect(projectB.json()).resolves.toMatchObject({
      success: true,
      id: buildFavoriteId('method', 'shared#hash', 'project-b'),
      added: true,
    });
    await expect(duplicateA.json()).resolves.toMatchObject({
      success: true,
      id: buildFavoriteId('method', 'shared#hash', 'project-a'),
      added: false,
    });

    const ids = database.prepare(
      'SELECT id FROM favorites ORDER BY id ASC'
    ).all() as Array<{ id: string }>;
    expect(ids.map(({ id }) => id)).toEqual([
      buildFavoriteId('method', 'shared#hash', 'project-a'),
      buildFavoriteId('method', 'shared#hash', 'project-b'),
    ]);
  });

  it('reports actual DELETE changes and removes project-scoped ids independently', async () => {
    const projectAId = buildFavoriteId('method', 'shared#hash', 'project-a');
    const projectBId = buildFavoriteId('method', 'shared#hash', 'project-b');
    for (const [id, project] of [
      [projectAId, 'project-a'],
      [projectBId, 'project-b'],
    ]) {
      insertFavorite({
        id,
        type: 'method',
        title: 'Shared method',
        subtitle: project,
        href: `/chain/shared%23hash?project=${project}`,
        created_at: 10,
      });
    }

    const deletedA = await DELETE(new NextRequest(
      `http://localhost/api/favorites?id=${encodeURIComponent(projectAId)}`
    ));
    const missingA = await DELETE(new NextRequest(
      `http://localhost/api/favorites?id=${encodeURIComponent(projectAId)}`
    ));
    const deletedB = await DELETE(new NextRequest(
      `http://localhost/api/favorites?id=${encodeURIComponent(projectBId)}`
    ));

    await expect(deletedA.json()).resolves.toMatchObject({
      success: true,
      deleted: true,
    });
    await expect(missingA.json()).resolves.toMatchObject({
      success: true,
      deleted: false,
    });
    await expect(deletedB.json()).resolves.toMatchObject({
      success: true,
      deleted: true,
    });
    expect(database.prepare('SELECT id FROM favorites').all()).toEqual([]);
  });
});
