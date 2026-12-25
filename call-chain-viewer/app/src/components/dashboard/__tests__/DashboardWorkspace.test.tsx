// @vitest-environment jsdom

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DashboardWorkspace } from '@/components/dashboard/DashboardWorkspace';

const usePresetsMock = vi.hoisted(() => vi.fn());

vi.mock('@/hooks/usePresets', () => ({
  usePresets: () => usePresetsMock(),
}));

const fetchMock = vi.fn();

describe('DashboardWorkspace', () => {
  beforeEach(() => {
    fetchMock.mockReset();
    usePresetsMock.mockReset();
    usePresetsMock.mockReturnValue({
      presets: [], selectedProjects: new Set(), isAllSelected: true,
      toggleProject: vi.fn(), toggleAll: vi.fn(), applyPreset: vi.fn(), matchingPreset: vi.fn(),
    });
    fetchMock.mockResolvedValue(new Response(JSON.stringify({
      success: true,
      projects: [{ project: 'order-core', controllers: 4, methods: 120, calls: 360, tables: 8, jobTasks: 2, dubboProviders: 3, dubboConsumers: 5 }],
      totals: { controllers: 4, methods: 120, calls: 360, tables: 8, jobTasks: 2, dubboProviders: 3, dubboConsumers: 5, mapperMethods: 20 },
      dependencies: [], tableHotspots: [], deepestChains: [],
    })));
    vi.stubGlobal('fetch', fetchMock);
  });

  it('renders data-health metrics as accessible detail links', async () => {
    render(<DashboardWorkspace />);
    expect(await screen.findByRole('heading', { name: '数据集健康度' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /方法.*120/ })).toHaveAttribute('href', expect.stringContaining('type=methods'));
    expect(screen.getByRole('table', { name: '项目数据集统计' })).toBeInTheDocument();
  });

  it('keeps Mapper metrics and details explicitly global when a project filter applies', async () => {
    const user = userEvent.setup();
    usePresetsMock.mockReturnValue({
      presets: [], selectedProjects: new Set(['order-core']), isAllSelected: false,
      toggleProject: vi.fn(), toggleAll: vi.fn(), applyPreset: vi.fn(), matchingPreset: vi.fn(),
    });
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(JSON.stringify({
      success: true,
      projects: [
        { project: 'order-core', controllers: 4, methods: 120, calls: 360, tables: 8, jobTasks: 2, dubboProviders: 3, dubboConsumers: 5 },
        { project: 'payment-core', controllers: 2, methods: 80, calls: 240, tables: 5, jobTasks: 1, dubboProviders: 2, dubboConsumers: 4 },
      ],
      totals: { controllers: 6, methods: 200, calls: 600, tables: 13, jobTasks: 3, dubboProviders: 5, dubboConsumers: 9, mapperMethods: 20 },
    }))));

    render(<DashboardWorkspace />);

    const mapperMetric = await screen.findByRole('link', { name: 'Mapper 方法（全局） 20' });
    expect(mapperMetric).toHaveAttribute('href', '/dashboard/details?type=mapper-methods');
    await user.click(screen.getByRole('button', { name: '打开调查上下文' }));
    expect(await screen.findByText('选择项目与预设；除 Mapper 方法（全局）外，指标和明细链接会保留项目范围')).toBeInTheDocument();
  });
});
