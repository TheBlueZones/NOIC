import { test, expect } from './fixtures/test';
import type { Locator, Page } from '@playwright/test';

const visualRoot = '/tmp/call-chain-viewer-task8-visual';

async function expectNoDocumentOverflow(page: Page) {
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          document.documentElement.scrollWidth -
          document.documentElement.clientWidth
      )
    )
    .toBeLessThanOrEqual(1);
}

async function expectTreeControls(page: Page) {
  await expect(page.locator('[role="tree"][aria-label="调用链树"]')).toBeVisible();
  await expect(
    page.getByRole('button', {
      name: '树形视图',
      exact: true,
      includeHidden: true,
    })
  ).toHaveAttribute('aria-pressed', 'true');
  await expect(
    page.getByRole('button', { name: '拓扑视图', includeHidden: true })
  ).toBeVisible();
  await expect(
    page.getByRole('button', { name: '筛选调用链', includeHidden: true })
  ).toBeVisible();
  await expect(
    page.getByRole('button', {
      name: '证据',
      exact: true,
      includeHidden: true,
    })
  ).toBeVisible();
  await expectNoDocumentOverflow(page);
}

async function expectWidth(locator: Locator, expected: number) {
  expect((await locator.boundingBox())?.width).toBeCloseTo(expected, 0);
}

async function expectReachable(page: Page, locator: Locator) {
  await expect(locator).toBeVisible();
  await expect(locator).toBeEnabled();
  const [box, viewport] = await Promise.all([
    locator.boundingBox(),
    page.evaluate(() => ({ width: innerWidth, height: innerHeight })),
  ]);
  expect(box).not.toBeNull();
  expect(box?.x).toBeGreaterThanOrEqual(0);
  expect(box?.y).toBeGreaterThanOrEqual(0);
  expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(
    viewport.width
  );
  expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(
    viewport.height
  );
  await locator.focus();
  await expect(locator).toBeFocused();
}

for (const contract of [
  { width: 1440, evidenceWidth: 360 },
  { width: 1280, evidenceWidth: 320 },
] as const) {
  test(`${contract.width}×900 pins evidence at ${contract.evidenceWidth}px and restores full-width A`, async ({
    page,
  }) => {
    await page.setViewportSize({ width: contract.width, height: 900 });
    await page.goto(
      '/chain/fixture-order-create?project=gateway&view=tree&evidence=pinned'
    );
    await expectTreeControls(page);

    const shell = page.locator('[data-chain-workbench]').first();
    const main = page.locator('[data-chain-workbench-region="main"]');
    const evidence = page.getByRole('complementary', { name: '调用链证据' });
    await expect(shell).toHaveAttribute('data-evidence-presentation', 'pinned');
    await expect(shell).toHaveAttribute(
      'data-evidence-width',
      String(contract.evidenceWidth)
    );
    await expectWidth(evidence, contract.evidenceWidth);

    if (contract.width === 1440) {
      const title = page.getByRole('heading', { level: 1 });
      await expect(title).toBeVisible();
      const titleWidth = await title.evaluate((element) => ({
        clientWidth: element.clientWidth,
        scrollWidth: element.scrollWidth,
      }));
      expect(titleWidth.scrollWidth).toBeLessThanOrEqual(titleWidth.clientWidth);
      for (const control of [
        page.getByRole('button', { name: '树形视图', exact: true }),
        page.getByRole('button', { name: '拓扑视图' }),
        page.getByRole('button', { name: '筛选调用链' }),
        page.getByRole('button', { name: '证据', exact: true }),
        page.getByRole('button', { name: '更多操作' }),
      ]) {
        await expectReachable(page, control);
      }
    }

    await page.keyboard.press('Escape');
    await expect(evidence).toBeVisible();

    await evidence.getByRole('button', { name: '取消固定证据' }).click();
    await expect(page).not.toHaveURL(/evidence=/);
    await expect(evidence).toHaveCount(0);
    const [mainBox, shellBox] = await Promise.all([
      main.boundingBox(),
      shell.boundingBox(),
    ]);
    expect(mainBox?.width).toBeCloseTo(shellBox?.width ?? 0, 0);

    const evidenceTrigger = page.getByRole('button', { name: '证据' });
    await evidenceTrigger.click();
    const dialog = page.getByRole('dialog', { name: '调用链证据' });
    await expect(dialog).toHaveAttribute('data-chain-evidence-presentation', 'overlay');
    await expect(dialog.getByRole('button', { name: '关闭证据' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(evidenceTrigger).toBeFocused();
    await expectTreeControls(page);
  });
}

test('1180×800 suspends pin as overlay and resize restores it without writes', async ({
  page,
}) => {
  let preferenceWrites = 0;
  page.on('request', (request) => {
    if (
      new URL(request.url()).pathname === '/api/preferences' &&
      request.method() === 'POST'
    ) {
      preferenceWrites += 1;
    }
  });

  await page.setViewportSize({ width: 1180, height: 800 });
  await page.goto(
    '/chain/fixture-order-create?project=gateway&view=tree&evidence=pinned'
  );
  await expectTreeControls(page);

  const shell = page.locator('[data-chain-workbench]').first();
  const main = page.locator('[data-chain-workbench-region="main"]');
  const overlay = page.getByRole('dialog', { name: '调用链证据' });
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');
  await expectWidth(overlay, 400);
  const [overlayMainBox, overlayShellBox] = await Promise.all([
    main.boundingBox(),
    shell.boundingBox(),
  ]);
  expect(overlayMainBox?.width).toBeCloseTo(overlayShellBox?.width ?? 0, 0);
  await expect(overlay.getByRole('button', { name: '关闭证据' })).toBeFocused();

  const beforeResizeUrl = page.url();
  await page.setViewportSize({ width: 1440, height: 900 });
  const pinned = page.getByRole('complementary', { name: '调用链证据' });
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'pinned');
  await expect(shell).toHaveAttribute('data-evidence-width', '360');
  await expectWidth(pinned, 360);
  expect(page.url()).toBe(beforeResizeUrl);
  expect(preferenceWrites).toBe(0);

  await page.setViewportSize({ width: 1180, height: 800 });
  await expect(overlay).toBeVisible();
  await expect(overlay.getByRole('button', { name: '关闭证据' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(overlay).toHaveCount(0);
  await expect(page).not.toHaveURL(/evidence=/);
  await expect(page.getByRole('button', { name: '证据' })).toBeFocused();
  await expectTreeControls(page);
});

test('1024×800 opens evidence as a non-shrinking overlay and restores focus', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await page.goto('/chain/fixture-order-create?project=gateway&view=tree');
  await expectTreeControls(page);

  const shell = page.locator('[data-chain-workbench]').first();
  const main = page.locator('[data-chain-workbench-region="main"]');
  const mainWidth = (await main.boundingBox())?.width;
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'overlay');

  const evidenceTrigger = page.getByRole('button', { name: '证据' });
  await evidenceTrigger.click();
  const overlay = page.getByRole('dialog', { name: '调用链证据' });
  await expectWidth(overlay, 400);
  expect((await main.boundingBox())?.width).toBeCloseTo(mainWidth ?? 0, 0);
  await expect(overlay.getByRole('button', { name: '关闭证据' })).toBeFocused();
  await expectNoDocumentOverflow(page);

  await page.keyboard.press('Escape');
  await expect(overlay).toHaveCount(0);
  await expect(evidenceTrigger).toBeFocused();
  await expectTreeControls(page);

  await evidenceTrigger.click();
  await page.locator('[data-chain-evidence-backdrop]').click({
    position: { x: 16, y: 16 },
  });
  await expect(overlay).toHaveCount(0);
  await expect(evidenceTrigger).toBeFocused();
});

test('820×900 uses accessible evidence and filter drawers without overflow', async ({
  page,
}) => {
  await page.setViewportSize({ width: 820, height: 900 });
  await page.goto('/chain/fixture-order-create?project=gateway&view=tree');
  await expectTreeControls(page);

  const shell = page.locator('[data-chain-workbench]').first();
  const main = page.locator('[data-chain-workbench-region="main"]');
  const mainWidth = (await main.boundingBox())?.width;
  await expect(shell).toHaveAttribute('data-evidence-presentation', 'drawer');

  const evidenceTrigger = page.getByRole('button', { name: '证据' });
  await evidenceTrigger.click();
  const evidenceDrawer = page.getByRole('dialog', { name: '调用链证据' });
  const evidenceBox = await evidenceDrawer.boundingBox();
  expect(evidenceBox?.width).toBeCloseTo(400, 0);
  expect(evidenceBox?.height).toBeCloseTo(900, 0);
  expect(evidenceBox?.y).toBeCloseTo(0, 0);
  expect((await main.boundingBox())?.width).toBeCloseTo(mainWidth ?? 0, 0);
  await expect(
    evidenceDrawer.getByRole('button', { name: '关闭证据' })
  ).toBeFocused();
  await expectNoDocumentOverflow(page);
  await page.screenshot({
    path: `${visualRoot}/820-evidence-drawer.png`,
    fullPage: true,
  });
  await page.keyboard.press('Escape');
  await expect(evidenceDrawer).toHaveCount(0);
  await expect(evidenceTrigger).toBeFocused();

  const filterTrigger = page.getByRole('button', { name: '筛选调用链' });
  await filterTrigger.click();
  const filterDialog = page.getByRole('dialog', { name: '调用链筛选' });
  const filterBackdrop = page.locator('[data-chain-filter-backdrop]');
  const filterDrawer = filterDialog.locator('.chain-filter-drawer');
  const [backdropBox, filterBox] = await Promise.all([
    filterBackdrop.boundingBox(),
    filterDrawer.boundingBox(),
  ]);
  expect(backdropBox?.width).toBeCloseTo(820, 0);
  expect(backdropBox?.height).toBeCloseTo(900, 0);
  expect(filterBox?.width).toBeCloseTo(448, 0);
  expect(filterBox?.height).toBeCloseTo(900, 0);
  await expectNoDocumentOverflow(page);

  const closeFilter = filterDialog.getByRole('button', { name: '关闭筛选' });
  const clearFilters = filterDialog.getByRole('button', {
    name: '清除全部筛选',
  });
  await expect(closeFilter).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(clearFilters).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(closeFilter).toBeFocused();

  const keyNodeOnly = filterDialog.getByRole('button', { name: '仅关键节点' });
  await keyNodeOnly.click();
  await expect(keyNodeOnly).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('Escape');
  await expect(filterDialog).toHaveCount(0);
  await expect(filterTrigger).toBeFocused();
  await expect(page.getByRole('button', { name: '移除仅关键节点' })).toBeVisible();

  await filterTrigger.click();
  await expect(filterDialog.getByRole('button', { name: '仅关键节点' })).toHaveAttribute(
    'aria-pressed',
    'true'
  );
  await filterBackdrop.click({ position: { x: 4, y: 4 } });
  await expect(filterDialog).toHaveCount(0);
  await expect(filterTrigger).toBeFocused();
  await expect(page.getByRole('button', { name: '移除仅关键节点' })).toBeVisible();

  await filterTrigger.click();
  await filterDialog.getByRole('button', { name: '关闭筛选' }).click();
  await expect(filterDialog).toHaveCount(0);
  await expect(filterTrigger).toBeFocused();
  await expectTreeControls(page);
});

test('desktop command surfaces escape the actions clipping context', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/chain/fixture-order-create?project=gateway');

  const commandBar = page.getByRole('banner', { name: '调用链命令栏' });
  const commandBox = await commandBar.boundingBox();
  expect(commandBox?.height).toBeGreaterThanOrEqual(52);
  expect(commandBox?.height).toBeLessThanOrEqual(56);

  const expectInsideViewport = async (locator: ReturnType<typeof page.locator>) => {
    const box = await locator.boundingBox();
    expect(box).not.toBeNull();
    expect(box?.x).toBeGreaterThanOrEqual(0);
    expect(box?.y).toBeGreaterThanOrEqual(0);
    expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(1280);
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(900);
  };

  const filterTrigger = page.getByRole('button', { name: '筛选调用链' });
  await filterTrigger.click();
  const filterDialog = page.getByRole('dialog', { name: '调用链筛选' });
  await expect(filterDialog).toBeVisible();
  expect(await filterDialog.evaluate((element) => element.parentElement === document.body)).toBe(true);
  await expectInsideViewport(filterDialog);
  const keyNodeOnly = filterDialog.getByRole('button', {
    name: '仅关键节点',
  });
  await keyNodeOnly.click();
  await expect(keyNodeOnly).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('Escape');
  await expect(filterDialog).toBeHidden();
  await expect(filterTrigger).toBeFocused();

  const moreTrigger = page.getByRole('button', { name: '更多操作' });
  await moreTrigger.click();
  const moreMenu = page.getByRole('menu', { name: '更多操作' });
  await expect(moreMenu).toBeVisible();
  expect(await moreMenu.evaluate((element) => element.parentElement === document.body)).toBe(true);
  await expectInsideViewport(moreMenu);
  await moreMenu.getByRole('menuitem', { name: '复制链接' }).click();
  await expect(moreMenu).toBeHidden();
  await expect(moreTrigger).toBeFocused();
});

test('desktop minimap overlays the full-width tree canvas', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/chain/fixture-order-create?project=gateway');

  const treeSurface = page.getByTestId('chain-tree-surface');
  const treeCanvas = treeSurface.locator(':scope > div').first();
  const minimapWrapper = treeSurface.locator(':scope > div').last();
  const [surfaceBox, canvasBox, wrapperBox, wrapperStyle] = await Promise.all([
    treeSurface.boundingBox(),
    treeCanvas.boundingBox(),
    minimapWrapper.boundingBox(),
    minimapWrapper.evaluate((element) => {
      const styles = getComputedStyle(element);
      return { position: styles.position, width: styles.width };
    }),
  ]);

  expect(wrapperStyle).toEqual({ position: 'absolute', width: '16px' });
  const [trackWidth, fullRangeViewport] = await Promise.all([
    page
      .getByTestId('trace-minimap-track')
      .evaluate((element) => getComputedStyle(element).width),
    page.getByTestId('trace-minimap-viewport').evaluate((element) => ({
      fullRange: element.getAttribute('data-full-range'),
      visibility: getComputedStyle(element).visibility,
    })),
  ]);
  expect(trackWidth).toBe('6px');
  expect(fullRangeViewport).toEqual({
    fullRange: 'true',
    visibility: 'hidden',
  });
  expect(canvasBox?.width).toBeCloseTo(surfaceBox?.width ?? 0, 0);
  expect((wrapperBox?.x ?? 0) + (wrapperBox?.width ?? 0)).toBeCloseTo(
    (surfaceBox?.x ?? 0) + (surfaceBox?.width ?? 0),
    0
  );

  const minimapHitTest = await page.locator('.trace-minimap').evaluate((minimap) => {
    const minimapBox = minimap.getBoundingClientRect();
    const markerBoxes = Array.from(
      minimap.querySelectorAll('.trace-minimap__marker')
    ).map((marker) => marker.getBoundingClientRect());
    const x = minimapBox.left + minimapBox.width / 2;
    let y = minimapBox.top + 4;
    while (
      y < minimapBox.bottom - 4 &&
      markerBoxes.some(
        (markerBox) => y >= markerBox.top - 2 && y <= markerBox.bottom + 2
      )
    ) {
      y += 5;
    }
    const hit = document.elementFromPoint(x, y);
    return {
      pointerEvents: getComputedStyle(minimap).pointerEvents,
      hitInsideMinimap: hit ? minimap.contains(hit) : false,
    };
  });
  expect(minimapHitTest).toEqual({
    pointerEvents: 'none',
    hitInsideMinimap: false,
  });

  const databaseMarker = page.locator(
    '.trace-minimap__marker[data-trace-marker-kind="database"]'
  );
  await databaseMarker.click();
  await expect(databaseMarker).toHaveAttribute('aria-current', 'true');
});

test('reduced motion and theme switching preserve keyboard focus', async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto('/chain/fixture-order-create?project=gateway');

  const chainRoot = page.locator('[data-chain-workbench]').first();
  const darkTheme = page.getByRole('button', { name: '切换亮色模式' });
  await expect(darkTheme).toBeVisible();
  await expect(chainRoot).toBeVisible();
  const darkTokens = await chainRoot.evaluate((element) => {
    const styles = getComputedStyle(element);
    return Object.fromEntries(
      [
        '--canvas',
        '--panel',
        '--panel-raised',
        '--line',
        '--text',
        '--text-muted',
        '--path',
        '--evidence',
        '--risk',
      ].map((property) => [property, styles.getPropertyValue(property).trim()])
    );
  });
  expect(darkTokens).toEqual({
    '--canvas': '#0c0f1a',
    '--panel': '#151929',
    '--panel-raised': '#1c2237',
    '--line': '#253047',
    '--text': '#e6edf6',
    '--text-muted': '#8e9bb0',
    '--path': '#60a5fa',
    '--evidence': '#5ed6b3',
    '--risk': '#f3b45b',
  });

  const reducedTransition = async (selector: string) => {
    const transition = await page.locator(selector).first().evaluate((element) => {
      const styles = getComputedStyle(element);
      return {
        duration: styles.transitionDuration,
        property: styles.transitionProperty,
      };
    });
    expect(transition).toEqual({ duration: '0s', property: 'none' });
  };

  await reducedTransition('.chain-mode-surface');
  await reducedTransition('.trace-minimap__viewport');
  await page.getByRole('button', { name: '证据' }).click();
  await reducedTransition('.chain-evidence-panel');
  await page.getByRole('button', { name: '关闭证据' }).click();
  await page.getByRole('button', { name: '筛选调用链' }).click();
  await reducedTransition('.chain-filter-popover');
  await page.getByRole('button', { name: '筛选调用链' }).click();

  await darkTheme.click();
  const lightTheme = page.getByRole('button', { name: '切换暗色模式' });
  await expect(lightTheme).toBeVisible();
  const lightColors = await chainRoot.evaluate((element) => {
    const styles = getComputedStyle(element);
    return {
      background: styles.backgroundColor,
      foreground: styles.color,
    };
  });
  expect(lightColors.background).not.toBe('rgba(0, 0, 0, 0)');
  expect(lightColors.foreground).not.toBe('rgba(0, 0, 0, 0)');
  expect(lightColors.background).not.toBe(lightColors.foreground);
  expect(lightColors.background).not.toBe('rgb(12, 15, 26)');
  expect(lightColors.foreground).not.toBe('rgb(230, 237, 246)');

  const topology = page.getByRole('button', { name: '拓扑视图' });
  await topology.focus();
  await expect(topology).toBeFocused();
});
