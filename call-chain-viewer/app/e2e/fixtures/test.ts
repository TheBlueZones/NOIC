import { test as base, expect } from '@playwright/test';
import { resolveApiFixture } from './api-router';

export interface ApiGuard { unhandled: string[]; allowUnknown: boolean; summaryStatus: number; }

export const test = base.extend<{ apiGuard: ApiGuard }>({
  apiGuard: [async ({ page }, use) => {
    const guard: ApiGuard = { unhandled: [], allowUnknown: false, summaryStatus: 200 };
    await page.route('**/api/**', async (route) => {
      const request = route.request();
      const url = new URL(request.url());
      let body: unknown;
      try { body = request.postData() ? request.postDataJSON() : undefined; } catch { body = undefined; }
      const resolved = resolveApiFixture({ method: request.method(), url, body }, { summaryStatus: guard.summaryStatus });
      if (!resolved) {
        const key = `${request.method()} ${url.pathname}`;
        guard.unhandled.push(key);
        await route.fulfill({ status: 501, contentType: 'application/json', body: JSON.stringify({ success: false, error: 'Unmocked API request', request: key }) });
        return;
      }
      await route.fulfill({ status: resolved.status ?? 200, contentType: resolved.contentType ?? 'application/json', body: typeof resolved.body === 'string' ? resolved.body : JSON.stringify(resolved.body) });
    });
    await use(guard);
    if (!guard.allowUnknown) expect(guard.unhandled, 'Every browser API request must have an explicit synthetic fixture').toEqual([]);
  }, { auto: true }],
});

export { expect };
