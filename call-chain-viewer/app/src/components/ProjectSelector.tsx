// 项目筛选按钮组件 - 预设 + 项目按钮

'use client';

import type { Preset } from '@/hooks/usePresets';

interface Project {
  key: string;
  label: string;
}

interface ProjectSelectorProps {
  /** 所有项目列表 */
  projects: Project[];
  /** 预设列表 */
  presets: Preset[];
  /** 当前选中的项目 */
  selectedProjects: Set<string>;
  /** 是否全选 */
  isAllSelected: boolean;
  /** 切换项目 */
  toggleProject: (proj: string) => void;
  /** 全选 */
  toggleAll: () => void;
  /** 应用预设 */
  applyPreset: (preset: Preset) => void;
  /** 判断是否匹配预设 */
  matchingPreset: (preset: Preset) => boolean;
  /** 打开预设管理弹窗（可选，不传则不显示管理按钮） */
  openPresetModal?: () => void;
}

export function ProjectSelector({
  projects,
  presets,
  selectedProjects,
  isAllSelected,
  toggleProject,
  toggleAll,
  applyPreset,
  matchingPreset,
  openPresetModal,
}: ProjectSelectorProps) {
  if (projects.length === 0) return null;

  return (
    <div className="flex flex-wrap items-center gap-1.5 mb-4 animate-fade-in" style={{ animationDelay: '0.12s' }}>
      {/* 全部 */}
      <button
        onClick={toggleAll}
        className="px-2.5 py-1 text-xs rounded-md transition-all font-medium"
        style={{
          background: isAllSelected ? 'var(--accent-light)' : 'transparent',
          color: isAllSelected ? 'var(--accent)' : 'var(--muted)',
          border: '1px solid var(--border)',
        }}
      >
        全部
      </button>

      {/* 预设按钮 */}
      {presets.map((preset) => {
        const active = matchingPreset(preset);
        return (
          <button
            key={preset.id}
            onClick={() => applyPreset(preset)}
            className="px-2.5 py-1 text-xs rounded-md transition-all font-medium"
            style={{
              background: active ? 'var(--accent-light)' : 'transparent',
              color: active ? 'var(--accent)' : 'var(--muted)',
              border: '1px solid var(--border)',
            }}
            title={`预设: ${preset.projects.join(', ')}`}
          >
            ★{preset.name}
          </button>
        );
      })}

      {/* 分隔线 */}
      <span className="mx-1 text-xs" style={{ color: 'var(--border)' }}>│</span>

      {/* 各项目按钮 */}
      {projects.map((p) => {
        const active = !isAllSelected && selectedProjects.has(p.key);
        return (
          <button
            key={p.key}
            onClick={() => toggleProject(p.key)}
            className="px-2.5 py-1 text-xs rounded-md transition-all font-mono"
            style={{
              background: active ? 'var(--accent-light)' : 'transparent',
              color: active ? 'var(--accent)' : 'var(--muted)',
              border: '1px solid var(--border)',
            }}
            title={p.label}
          >
            {p.key}
          </button>
        );
      })}

      {/* 管理预设（仅在传入 openPresetModal 时显示） */}
      {openPresetModal && (
        <button
          onClick={openPresetModal}
          className="px-2 py-1 text-xs rounded-md transition-all"
          style={{
            background: 'transparent',
            color: 'var(--muted)',
            border: '1px solid var(--border)',
          }}
          title="管理预设"
        >
          ⚙️
        </button>
      )}
    </div>
  );
}
