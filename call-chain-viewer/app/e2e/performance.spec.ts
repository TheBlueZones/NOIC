import { test, expect } from './fixtures/test';

test('10,000-node chain keeps the mounted tree bounded', async ({ page }) => {
  await page.goto('/chain/fixture-large-chain?project=gateway');
  const tree = page.getByRole('tree', { name: '调用链树' });
  await expect(tree).toBeVisible();
  await expect.poll(() => tree.getByRole('treeitem').count()).toBeGreaterThan(0);
  expect(await tree.getByRole('treeitem').count()).toBeLessThanOrEqual(200);
  expect(await page.locator('body *').count()).toBeLessThan(2_500);

  await page.getByRole('button', { name: '证据' }).click();
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toBeVisible();
  expect(await page.locator('[role="treeitem"]').count()).toBeLessThanOrEqual(200);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toHaveCount(0);
  expect(await tree.getByRole('treeitem').count()).toBeLessThanOrEqual(200);
});

test('topology never renders beyond 300 nodes and 600 edges', async ({ page }) => {
  await page.goto('/chain/fixture-large-chain?project=gateway&view=topology');
  const topology = page.getByRole('region', { name: '调用链拓扑' });
  await expect(topology).toBeVisible();
  expect(await topology.locator('.react-flow__node').count()).toBeLessThanOrEqual(300);
  expect(await topology.locator('.react-flow__edge').count()).toBeLessThanOrEqual(600);
  await expect(page.getByText(/已省略 \d+ 个节点/)).toBeVisible();
});

test('warm A/C switching retains selection and scroll with one deliberate locate', async ({ page }) => {
  let chainRequests = 0;
  page.on('request', (request) => {
    if (
      new URL(request.url()).pathname === '/api/chain' &&
      request.method() === 'GET'
    ) {
      chainRequests += 1;
    }
  });

  await page.goto('/chain/fixture-large-chain?project=gateway');
  const tree = page.getByRole('tree', { name: '调用链树' });
  await expect(tree).toBeVisible();
  const navigationMs = await page.evaluate(() => {
    const entry = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming;
    return entry.domContentLoadedEventEnd - entry.startTime;
  });
  expect(navigationMs).toBeLessThan(3_500);

  await page.getByRole('button', { name: '拓扑视图' }).click();
  await expect(page.getByRole('region', { name: '调用链拓扑' })).toBeVisible();
  await page.getByRole('button', { name: '树形视图', exact: true }).click();
  await expect(tree).toBeVisible();

  await tree.evaluate((element) => {
    element.scrollTop = 1_920;
    element.dispatchEvent(new Event('scroll'));
  });
  const selectedTreeItem = tree.getByRole('treeitem', {
    name: /SyntheticService#step60/,
  });
  await expect(selectedTreeItem).toBeVisible();
  await selectedTreeItem.click();
  await expect(selectedTreeItem).toHaveAttribute('aria-selected', 'true');
  await expect(page).toHaveURL(/node=/);
  const retainedScrollTop = await tree.evaluate((element) => {
    element.scrollTop = 1_920;
    element.dispatchEvent(new Event('scroll'));
    return element.scrollTop;
  });
  expect(retainedScrollTop).toBe(1_920);
  await tree.evaluate((element) => {
    const state = window as Window & { __task8TreeScrollEvents?: number };
    state.__task8TreeScrollEvents = 0;
    element.addEventListener('scroll', () => {
      state.__task8TreeScrollEvents = (state.__task8TreeScrollEvents ?? 0) + 1;
    });
  });

  let startedAt = Date.now();
  await page.getByRole('button', { name: '拓扑视图' }).click();
  const topology = page.getByRole('region', { name: '调用链拓扑' });
  await expect(topology).toBeVisible();
  expect(Date.now() - startedAt).toBeLessThan(1_200);
  await expect(
    topology.getByRole('button', {
      name: 'SyntheticService#step60',
      exact: true,
    })
  ).toHaveAttribute('aria-current', 'true');

  startedAt = Date.now();
  await page.getByRole('button', { name: '树形视图', exact: true }).click();
  await expect(tree).toBeVisible();
  expect(Date.now() - startedAt).toBeLessThan(1_200);
  expect(await tree.evaluate((element) => element.scrollTop)).toBe(retainedScrollTop);
  expect(
    await page.evaluate(
      () =>
        (window as Window & { __task8TreeScrollEvents?: number })
          .__task8TreeScrollEvents ?? 0
    )
  ).toBe(0);
  await expect(selectedTreeItem).toHaveAttribute('aria-selected', 'true');

  startedAt = Date.now();
  await page.getByRole('button', { name: '拓扑视图' }).click();
  await expect(topology).toBeVisible();
  expect(Date.now() - startedAt).toBeLessThan(1_200);
  const differentTopologyNode = topology.getByRole('button', {
    name: 'SyntheticService#step250',
    exact: true,
  });
  await differentTopologyNode.click();
  await expect(differentTopologyNode).toHaveAttribute('aria-current', 'true');

  startedAt = Date.now();
  await page.getByRole('button', { name: '树形视图', exact: true }).click();
  await expect(tree).toBeVisible();
  expect(Date.now() - startedAt).toBeLessThan(1_200);
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as Window & { __task8TreeScrollEvents?: number })
            .__task8TreeScrollEvents ?? 0
      )
    )
    .toBe(1);
  await expect(
    tree.getByRole('treeitem', { name: /SyntheticService#step250/ })
  ).toHaveAttribute('aria-selected', 'true');

  expect(await tree.getByRole('treeitem').count()).toBeLessThanOrEqual(200);
  await page.getByRole('button', { name: '证据' }).click();
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toBeVisible();
  expect(await page.locator('[role="treeitem"]').count()).toBeLessThanOrEqual(200);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toHaveCount(0);
  expect(await tree.getByRole('treeitem').count()).toBeLessThanOrEqual(200);
  expect(
    await page.evaluate(
      () =>
        (window as Window & { __task8TreeScrollEvents?: number })
          .__task8TreeScrollEvents ?? 0
    )
  ).toBe(1);
  await expect.poll(() => chainRequests).toBe(1);
});
