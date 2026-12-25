
import { NextRequest } from 'next/server';

import { getPromptData, resetPromptData, setPromptData, type PromptData } from '@/lib/prompts';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('prompts');
const MAX_BODY_SIZE = 100 * 1024; // 100KB

export async function GET() {
  try {
    const data = await getPromptData();
    return ok({ data });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get prompts:', error);
    return fail(`Failed to get prompts: ${message}`);
  }
}

export async function POST(req: NextRequest) {
  try {
    const { searchParams } = new URL(req.url);
    if (searchParams.get('reset')) {
      const data = await resetPromptData();
      return ok({ data });
    }

    let body: Record<string, unknown>;
    try {
      body = await req.json();
    } catch {
      return badRequest('Invalid JSON body');
    }

    const bodyStr = JSON.stringify(body);
    if (bodyStr.length > MAX_BODY_SIZE) {
      return badRequest(`Request body too large (max ${MAX_BODY_SIZE / 1024}KB)`);
    }

    const current = await getPromptData();

    const newData: PromptData = {
        systemPrompt: typeof body.systemPrompt === 'string' ? body.systemPrompt : current.systemPrompt,
        snippets: Array.isArray(body.snippets) ? body.snippets : current.snippets,
    };

    const data = await setPromptData(newData);
    return ok({ data });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to save prompts:', error);
    return fail(`Failed to save prompts: ${message}`);
  }
}
