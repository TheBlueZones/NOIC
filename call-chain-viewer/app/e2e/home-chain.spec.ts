import { test, expect } from './fixtures/test';

const visualRoot = '/tmp/call-chain-viewer-task8-visual';

test('A → B → C → B/A 共用选择、证据意图和单次链路请求', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  let chainRequests = 0;
  page.on('request', (request) => {
    if (new URL(request.url()).pathname === '/api/chain' && request.method() === 'GET') {
      chainRequests += 1;
    }
  });

  await page.goto('/');
  const search = page.getByRole('combobox', { name: '搜索方法、类、URI 或表' });
  await search.fill('OrderController');
  await expect(page.getByRole('button', { name: '搜索' })).toBeEnabled();
  await search.press('Enter');
  await expect(page.getByRole('option', { name: /OrderController\.create/ })).toBeVisible();
  await search.press('ArrowDown');
  const chainResponse = page.waitForResponse((response) => {
    const request = response.request();
    return new URL(response.url()).pathname === '/api/chain' && request.method() === 'GET';
  });
  await search.press('Enter');
  await chainResponse;

  await expect(page).toHaveURL(/\/chain\/fixture-order-create\?.*project=gateway/);
  const tree = page.getByRole('tree', { name: '调用链树' });
  await expect(tree).toBeVisible();
  const paymentTreeItem = tree.getByRole('treeitem', { name: /PaymentFacade#pay/ });
  await paymentTreeItem.click();
  await expect(paymentTreeItem).toHaveAttribute('aria-selected', 'true');
  await expect(page).toHaveURL(/node=r0\.c0/);
  await page.screenshot({ path: `${visualRoot}/1440-tree.png`, fullPage: true });

  await page.getByRole('button', { name: '证据' }).click();
  const evidenceDialog = page.getByRole('dialog', { name: '调用链证据' });
  await expect(evidenceDialog).toContainText('PaymentFacade#pay');
  await evidenceDialog.getByRole('button', { name: '固定证据' }).click();

  await expect(page).toHaveURL(/evidence=pinned/);
  const shell = page.locator('[data-chain-workbench]').first();
  await expect(shell).toHaveAttribute('data-view', 'tree');
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'pinned');
  await expect(shell).toHaveAttribute('data-evidence-width', '360');
  const pinnedEvidence = page.getByRole('complementary', { name: '调用链证据' });
  await expect(pinnedEvidence).toContainText('PaymentFacade#pay');
  expect((await pinnedEvidence.boundingBox())?.width).toBeCloseTo(360, 0);
  await page.screenshot({ path: `${visualRoot}/1440-evidence.png`, fullPage: true });

  const summaryResponse = page.waitForResponse((response) => {
    const request = response.request();
    return new URL(response.url()).pathname === '/api/summary' && request.method() === 'POST';
  });
  await page.getByRole('button', { name: '生成摘要' }).click();
  await summaryResponse;
  const summaryTab = pinnedEvidence.getByRole('tab', { name: '摘要' });
  await expect(summaryTab).toHaveAttribute('aria-selected', 'true');
  await expect(summaryTab).toBeFocused();

  await page.getByRole('button', { name: '拓扑视图' }).click();
  await expect(page).toHaveURL(/view=topology/);
  await expect(page).toHaveURL(/evidence=pinned/);
  const topology = page.getByRole('region', { name: '调用链拓扑' });
  await expect(topology).toBeVisible();
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toHaveCount(0);
  await expect(page.getByRole('complementary', { name: '调用链证据' })).toHaveCount(0);
  await expect(shell).toHaveAttribute('data-view', 'topology');
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');
  await expect(shell).not.toHaveAttribute('data-evidence-width', /.+/);
  const [topologyMainBox, topologyShellBox] = await Promise.all([
    page.getByRole('main', { name: '调用链主工作区' }).boundingBox(),
    shell.boundingBox(),
  ]);
  expect(topologyMainBox?.width).toBeCloseTo(topologyShellBox?.width ?? 0, 0);
  await page.screenshot({ path: `${visualRoot}/1440-topology.png`, fullPage: true });

  const paymentTopologyNode = topology.getByRole('button', {
    name: 'PaymentFacade#pay',
    exact: true,
  });
  await paymentTopologyNode.click();
  await expect(paymentTopologyNode).toHaveAttribute('aria-current', 'true');

  await page.getByRole('button', { name: '树形视图' }).click();
  await expect(page).toHaveURL(/view=tree/);
  await expect(paymentTreeItem).toHaveAttribute('aria-selected', 'true');
  await expect(page.getByRole('complementary', { name: '调用链证据' })).toContainText(
    'PaymentFacade#pay'
  );

  await page.getByRole('button', { name: '取消固定证据' }).click();
  await expect(page).not.toHaveURL(/evidence=/);
  await expect(page.getByRole('complementary', { name: '调用链证据' })).toHaveCount(0);
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toHaveCount(0);
  await expect(page.locator('[data-chain-evidence-backdrop]')).toHaveCount(0);
  const [fullTreeMainBox, fullTreeShellBox] = await Promise.all([
    page.getByRole('main', { name: '调用链主工作区' }).boundingBox(),
    shell.boundingBox(),
  ]);
  expect(fullTreeMainBox?.width).toBeCloseTo(fullTreeShellBox?.width ?? 0, 0);
  await expect.poll(() => chainRequests).toBe(1);
});

test('摘要服务不可用时仍能继续查看调用链证据', async ({ page, apiGuard }) => {
  apiGuard.summaryStatus = 503;
  await page.goto('/chain/fixture-order-create?project=gateway');
  const tree = page.getByRole('tree', { name: '调用链树' });
  await expect(tree).toBeVisible();

  const summaryResponse = page.waitForResponse((response) => {
    const request = response.request();
    return new URL(response.url()).pathname === '/api/summary' && request.method() === 'POST';
  });
  await page.getByRole('button', { name: '生成摘要' }).click();
  await summaryResponse;
  await expect(page.getByText('摘要生成失败：脱敏摘要服务不可用')).toBeVisible();
  await page.getByRole('tab', { name: '证据' }).click();
  await page.getByRole('button', { name: '关闭证据' }).click();
  await tree.getByRole('treeitem', { name: /PaymentFacade#pay/ }).click();
  await page.getByRole('button', { name: '证据' }).click();
  await expect(page.getByRole('dialog', { name: '调用链证据' })).toContainText(
    'PaymentFacade#pay'
  );
});

test('YAML 抽屉同步 URL 并关闭后保留当前树节点', async ({ page }) => {
  await page.goto('/chain/fixture-order-create?project=gateway&node=r0.c0');
  const tree = page.getByRole('tree', { name: '调用链树' });
  await expect(tree).toBeVisible();
  await expect(tree.getByRole('treeitem', { selected: true })).toContainText('PaymentFacade#pay');

  await page.getByRole('button', { name: '更多操作' }).click();
  await page.getByRole('menuitem', { name: '查看 YAML' }).click();
  await expect(page).toHaveURL(/panel=yaml/);
  const drawer = page.getByRole('dialog', { name: '调用链 YAML' });
  await expect(drawer).toContainText('OrderController#create');
  await drawer.getByRole('button', { name: '复制 YAML' }).click();
  await expect(drawer.getByRole('status')).toHaveText('已复制');
  const download = page.waitForEvent('download');
  await drawer.getByRole('button', { name: '下载 YAML' }).click();
  expect((await download).suggestedFilename()).toMatch(/\.ya?ml$/);

  await page.getByRole('button', { name: '关闭 YAML' }).click();
  await expect(page).not.toHaveURL(/panel=yaml/);
  await expect(tree.getByRole('treeitem', { selected: true })).toContainText('PaymentFacade#pay');
});
