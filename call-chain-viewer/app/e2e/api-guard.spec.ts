import { test, expect } from './fixtures/test';

test('unknown paths and methods fail closed with HTTP 501', async ({ page, apiGuard }) => {
  apiGuard.allowUnknown = true;
  await page.goto('/');
  const result = await page.evaluate(async () => {
    const unknownPath = await fetch('/api/not-declared');
    const unknownMethod = await fetch('/api/preferences', { method: 'PATCH' });
    return { path: { status: unknownPath.status, body: await unknownPath.json() }, method: { status: unknownMethod.status, body: await unknownMethod.json() } };
  });
  expect(result.path.status).toBe(501);
  expect(result.method.status).toBe(501);
  expect(result.path.body).toMatchObject({ error: 'Unmocked API request' });
  expect(result.method.body).toMatchObject({ error: 'Unmocked API request' });
  expect(apiGuard.unhandled).toEqual(['GET /api/not-declared', 'PATCH /api/preferences']);
});
