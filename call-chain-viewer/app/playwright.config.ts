import { chromium, defineConfig, devices } from '@playwright/test';
import { existsSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const artifactsRoot = path.join(os.tmpdir(), 'call-chain-viewer-playwright');
// Prefer Playwright's pinned browser for reproducible CI; use the local Chrome only
// when the browser download is intentionally unavailable on a developer machine.
const browserChannel =
  process.env.PLAYWRIGHT_CHANNEL ??
  (existsSync(chromium.executablePath()) ? undefined : 'chrome');

export default defineConfig({
  testDir: './e2e',
  fullyParallel: false,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  workers: 1,
  outputDir: path.join(artifactsRoot, 'test-results'),
  reporter: [
    ['list'],
    [
      'html',
      { open: 'never', outputFolder: path.join(artifactsRoot, 'report') },
    ],
  ],
  use: {
    baseURL: 'http://localhost:3101',
    locale: 'zh-CN',
    colorScheme: 'dark',
    permissions: ['clipboard-read', 'clipboard-write'],
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    video: 'retain-on-failure',
  },
  webServer: {
    command:
      'NEXT_DIST_DIR=tmp/call-chain-viewer-playwright-next PORT=3101 fnm exec --using=24 npm run dev',
    url: 'http://localhost:3101',
    reuseExistingServer: !process.env.CI,
    timeout: 120_000,
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'], channel: browserChannel },
    },
  ],
});
