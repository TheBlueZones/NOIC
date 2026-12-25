import { test, expect } from './fixtures/test';

test('影响面分析筛选入口、同步跨项目证据并保留分析深度 URL 状态', async ({
  page,
}) => {
  await page.goto(
    '/impact?methodHash=fixture-order-submit&project=order-core&maxDepth=15'
  );

  const main = page.getByRole('main', { name: '影响面主工作区' });
  const inspector = page.getByRole('complementary', { name: '证据检查器' });
  await expect(main).toContainText('OrderController#create');

  await page.getByRole('combobox', { name: '分析深度' }).selectOption('10');
  await expect(page).toHaveURL(/\/impact\?.*maxDepth=10/);

  await page.getByRole('button', { name: 'PaymentFacade#pay' }).click();
  await inspector.getByRole('tab', { name: '详情' }).click();
  await expect(inspector).toContainText('payment -> order-core');

  await page.getByRole('button', { name: 'Job', exact: true }).click();
  await expect(main.getByText('OrderRetryJob#execute')).toBeHidden();
});

test('表分析从 URL 选择表后可切换流向和关联证据', async ({ page }) => {
  await page.goto('/tables?table=t_order');

  const main = page.getByRole('main', { name: '表分析主工作区' });
  await expect(
    page.getByRole('heading', { level: 1, name: 't_order' })
  ).toBeVisible();
  await expect(
    main.getByRole('table', { name: 't_order 字段信息' })
  ).toContainText('order_id');

  await page.getByRole('tab', { name: /^数据流向/ }).click();
  await expect(main.getByRole('tabpanel', { name: /^数据流向/ })).toContainText(
    'OrderMapper#insert'
  );

  await page.getByRole('tab', { name: /^关联表/ }).click();
  await expect(main.getByRole('tabpanel', { name: /^关联表/ })).toContainText(
    't_order_item'
  );
  await expect(
    page.getByRole('complementary', { name: '证据检查器' })
  ).toContainText('order-core');
});

test('数据健康指标进入详情并将搜索条件写入 URL', async ({ page }) => {
  await page.goto('/dashboard');

  const main = page.getByRole('main', { name: '数据健康主工作区' });
  await expect(main.getByRole('link', { name: /^方法 120$/ })).toBeVisible();
  await main.getByRole('link', { name: /^方法 120$/ }).click();
  await expect(page).toHaveURL(/\/dashboard\/details\?.*type=methods/);

  await page.getByRole('searchbox', { name: '筛选详情' }).fill('submit');
  await page.getByRole('button', { name: '搜索详情' }).click();
  await expect(page).toHaveURL(/\/dashboard\/details\?.*q=submit/);
  await expect(
    page.getByRole('link', { name: 'OrderService#submit' })
  ).toBeVisible();
});

test('收藏按类型筛选并可删除单项调查入口', async ({ page }) => {
  await page.goto('/favorites');

  const main = page.getByRole('main', { name: '收藏主工作区' });
  await expect(
    main.getByRole('link', { name: 'OrderController#create' })
  ).toBeVisible();

  await page.getByRole('button', { name: '表', exact: true }).click();
  await expect(main.getByRole('link', { name: 't_order' })).toBeVisible();
  await expect(
    main.getByRole('link', { name: 'OrderController#create' })
  ).toHaveCount(0);

  await page.getByRole('button', { name: '全部', exact: true }).click();
  await main
    .getByRole('button', { name: '删除收藏 OrderController#create' })
    .click();
  await expect(
    main.getByRole('link', { name: 'OrderController#create' })
  ).toHaveCount(0);
});

test('提示词保存和确认恢复默认值都反馈持久状态', async ({ page }) => {
  await page.goto('/prompts');

  const main = page.getByRole('main', { name: '提示词主工作区' });
  const editor = main.getByRole('textbox', { name: '系统提示词' });
  await expect(editor).toHaveValue('Summarize only supplied fixture evidence.');

  await editor.fill('Use only supplied evidence.');
  await expect(main.getByText('有未保存更改')).toBeVisible();
  await main.getByRole('button', { name: '保存提示词' }).click();
  await expect(main.getByRole('status')).toHaveText('保存成功');

  await main.getByRole('button', { name: '恢复默认提示词' }).click();
  const dialog = page.getByRole('dialog', { name: '确认恢复默认提示词' });
  await dialog.getByRole('button', { name: '确认恢复' }).click();
  await expect(editor).toHaveValue('Summarize only supplied fixture evidence.');
});

test('提示词恢复确认框 Esc 后回到触发按钮', async ({ page }) => {
  await page.goto('/prompts');

  const reset = page.getByRole('button', { name: '恢复默认提示词' });
  await expect(reset).toBeVisible();
  await reset.click();
  await expect(
    page.getByRole('dialog', { name: '确认恢复默认提示词' })
  ).toBeVisible();

  await page.keyboard.press('Escape');

  await expect(
    page.getByRole('dialog', { name: '确认恢复默认提示词' })
  ).toBeHidden();
  await expect(reset).toBeFocused();
});
