'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { AppLayout } from '@/components/AppLayout';
import { TablesWorkspace } from '@/components/tables/TablesWorkspace';

function TablesRouteContent() {
  const searchParams = useSearchParams();
  return <TablesWorkspace initialTable={searchParams.get('table')} />;
}

export default function TablesPage() {
  return (
    <AppLayout>
      <Suspense fallback={null}>
        <TablesRouteContent />
      </Suspense>
    </AppLayout>
  );
}
