import { describe, expect, it } from 'vitest';
import {
  buildFavoriteId,
  favoriteIdFromHref,
} from '@/lib/favorite-id';

describe('favorite identity', () => {
  it('includes project and resource identity without delimiter collisions', () => {
    expect(buildFavoriteId('method', 'shared#hash', 'project-a')).toBe(
      'favorite:method:project-a:shared%23hash'
    );
    expect(buildFavoriteId('method', 'shared#hash', 'project-b')).not.toBe(
      buildFavoriteId('method', 'shared#hash', 'project-a')
    );
  });

  it('maps legacy chain and method rows from their href project', () => {
    expect(
      favoriteIdFromHref(
        'method',
        'method-shared#hash',
        '/chain/shared%23hash?project=project-a'
      )
    ).toBe('favorite:method:project-a:shared%23hash');
    expect(
      favoriteIdFromHref(
        'chain',
        'chain-shared#hash',
        '/chain/shared%23hash?project=project-b&view=tree'
      )
    ).toBe('favorite:chain:project-b:shared%23hash');
  });

  it('keeps legacy ids when the project cannot be established', () => {
    expect(
      favoriteIdFromHref('method', 'method-unknown', '/chain/unknown')
    ).toBe('method-unknown');
    expect(favoriteIdFromHref('table', 'table-order', '/tables')).toBe(
      'table-order'
    );
  });
});
