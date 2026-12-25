// 大盘统计 API
import { NextResponse } from 'next/server';
import { createLogger } from '@/lib/logger';
import { getDashboardData } from './dashboard-data';

export const dynamic = 'force-dynamic';

const log = createLogger('dashboard');

export async function GET() {
  try {
    return NextResponse.json(getDashboardData());
  } catch (error) {
    log.error('Dashboard error:', error);
    return NextResponse.json(
      { success: false, error: error instanceof Error ? error.message : String(error) },
      { status: 500 }
    );
  }
}
