// T033: 摘要生成 API

import { NextRequest } from 'next/server';
import { generateSummary, isLLMConfigured } from '@/lib/llm';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';
import type { CallChainDoc } from '@/types/dsl';

const log = createLogger('summary');

export async function POST(request: NextRequest) {
  try {
    if (!isLLMConfigured()) {
      return fail(
        'Claude CLI not found. Please install Claude Code first: npm install -g @anthropic-ai/claude-code',
        503
      );
    }

    const body = (await request.json()) as { chain?: CallChainDoc };

    if (!body.chain) {
      return badRequest('chain is required in request body');
    }

    const summary = await generateSummary(body.chain);
    return ok({ summary });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to generate summary:', error);
    return fail(`Failed to generate summary: ${message}`);
  }
}
