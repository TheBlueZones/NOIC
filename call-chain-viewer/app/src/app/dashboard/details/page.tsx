'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { AppLayout } from '@/components/AppLayout';
import { DashboardDetailsWorkspace } from '@/components/dashboard/DashboardDetailsWorkspace';

function DashboardDetailsRoute() {
  const searchParams = useSearchParams();
  return <DashboardDetailsWorkspace searchParams={new URLSearchParams(searchParams.toString())} />;
}

export default function DashboardDetailsPage() {
  return <AppLayout><Suspense fallback={null}><DashboardDetailsRoute /></Suspense></AppLayout>;
}
