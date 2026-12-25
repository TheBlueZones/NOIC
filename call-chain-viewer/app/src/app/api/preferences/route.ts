import { NextRequest } from 'next/server';
import { getPreference, setPreference } from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';

/** GET /api/preferences?key=xxx */
export async function GET(request: NextRequest) {
  try {
    const key = request.nextUrl.searchParams.get('key');
    if (!key) return badRequest('Missing key');
    const value = getPreference(key);
    return ok({ key, value });
  } catch (e) {
    return fail(e instanceof Error ? e.message : 'Unknown error');
  }
}

/** POST /api/preferences { key, value } */
export async function POST(request: NextRequest) {
  try {
    const { key, value } = await request.json();
    if (!key || value === undefined) return badRequest('Missing key or value');
    setPreference(key, typeof value === 'string' ? value : JSON.stringify(value));
    return ok({ key, value });
  } catch (e) {
    return fail(e instanceof Error ? e.message : 'Unknown error');
  }
}
