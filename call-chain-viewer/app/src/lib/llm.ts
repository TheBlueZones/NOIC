// T031: Claude Code CLI 集成

import { execSync, spawn } from 'child_process';
import type { CallChainDoc } from '@/types/dsl';
import { toYaml } from './dsl';
import { buildSummaryPrompt } from './prompts';

let claudeCliAvailable: boolean | null = null;

/**
 * 检查 claude CLI 是否可用
 */
export function isLLMConfigured(): boolean {
  if (claudeCliAvailable !== null) {
    return claudeCliAvailable;
  }

  try {
    const cmd = process.platform === 'win32' ? 'where claude' : 'which claude';
    execSync(cmd, { stdio: 'ignore' });
    claudeCliAvailable = true;
  } catch {
    claudeCliAvailable = false;
  }

  return claudeCliAvailable;
}

/**
 * 使用 claude CLI 生成摘要
 */
export async function generateSummary(doc: CallChainDoc): Promise<string> {
  if (!isLLMConfigured()) {
    throw new Error('claude CLI is not available. Please install Claude Code first.');
  }

  const yamlContent = toYaml(doc);
  const prompt = await buildSummaryPrompt(yamlContent);

  const TIMEOUT_MS = 120_000;

  return new Promise((resolve, reject) => {
    // 使用 -p 参数进入 print 模式，通过 stdin 传递 prompt
    const claude = spawn('claude', ['-p', '--output-format', 'text'], {
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...process.env },
    });

    let stdout = '';
    let stderr = '';
    let killed = false;

    const timer = setTimeout(() => {
      killed = true;
      try {
        claude.kill();
      } catch (e) {
        console.error('[generateSummary] Failed to kill claude process:', e);
      }
      claude.stdout.removeAllListeners();
      claude.stderr.removeAllListeners();
      claude.removeAllListeners();
      reject(new Error(`claude CLI timed out after ${TIMEOUT_MS / 1000}s`));
    }, TIMEOUT_MS);

    claude.stdout.on('data', (data) => {
      stdout += data.toString();
    });

    claude.stderr.on('data', (data) => {
      stderr += data.toString();
    });

    claude.on('close', (code) => {
      clearTimeout(timer);
      if (killed) return;
      if (code === 0) {
        resolve(stdout.trim());
      } else {
        reject(new Error(`claude CLI exited with code ${code}: ${stderr || stdout}`));
      }
    });

    claude.on('error', (err) => {
      clearTimeout(timer);
      if (killed) return;
      reject(new Error(`Failed to spawn claude CLI: ${err.message}`));
    });

    // 通过 stdin 传递 prompt
    claude.stdin.write(prompt);
    claude.stdin.end();
  });
}
