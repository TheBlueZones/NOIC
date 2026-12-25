'use client';

import { useState } from 'react';
import { AppLayout } from '@/components/AppLayout';
import { FavoritesWorkspace } from '@/components/favorites/FavoritesWorkspace';
import { useFavorites, type FavoriteItem } from '@/hooks/useFavorites';

export default function FavoritesPage() {
  const { favorites, loaded, loadError, reload, removeFavorite } =
    useFavorites();
  const [filter, setFilter] = useState<'' | FavoriteItem['type']>('');
  return (
    <AppLayout>
      <FavoritesWorkspace
        favorites={favorites}
        loaded={loaded}
        loadError={loadError}
        filter={filter}
        onFilterChange={setFilter}
        onRemove={removeFavorite}
        reload={reload}
      />
    </AppLayout>
  );
}
