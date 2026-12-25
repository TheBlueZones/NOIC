// 预设管理 Hook - 封装预设加载/保存/项目多选逻辑，供各页面复用

import { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import {
  useWorkbenchData,
  type WorkbenchPreset,
} from '@/components/workbench/WorkbenchDataProvider';
import {
  allProjectsSelection,
  filterProjectList,
  isAllProjectsSelected,
  nextProjectSelection,
  parseProjectSelection,
  projectsParam,
  serializeProjectSelection,
  type AllSelectionMode,
  type SelectionStorageFormat,
} from '@/lib/project-selection';

/** 预设配置 */
export type Preset = WorkbenchPreset;

const DEFAULT_PRESETS: Preset[] = [];

/** preference key 前缀，不同页面可使用不同前缀 */
type PrefKey = 'search' | 'dashboard' | 'tables' | 'impact' | 'global';

// ---- Preferences API helpers ----

async function loadPreference(key: string): Promise<string | null> {
  try {
    const res = await fetch(`/api/preferences?key=${encodeURIComponent(key)}`);
    const data: unknown = await res.json();
    if (!res.ok || typeof data !== 'object' || data === null || !('success' in data) || !data.success) {
      return null;
    }
    const value = 'value' in data ? data.value : null;
    return typeof value === 'string' ? value : null;
  } catch {
    return null;
  }
}

async function savePreference(key: string, value: string): Promise<void> {
  try {
    await fetch('/api/preferences', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ key, value }),
    });
  } catch (e) {
    console.error('savePreference failed:', e);
  }
}

const selectionWriteQueues = new Map<string, Promise<void>>();

function enqueueSelectionWrite(key: string, value: string) {
  const write = () => savePreference(key, value);
  const previous = selectionWriteQueues.get(key);
  const current = previous
    ? previous.catch(() => undefined).then(write)
    : write();
  selectionWriteQueues.set(key, current);

  const release = () => {
    if (selectionWriteQueues.get(key) === current) selectionWriteQueues.delete(key);
  };
  void current.then(release, release);
}

// ---- Hook 选项 ----

export interface UsePresetsOptions {
  /** preference key 前缀，默认 'search' */
  prefKey?: PrefKey;
  /** 选中项目 preference key，默认 `${prefKey}.selectedProjects` */
  selectedProjectsKey?: string;
  /** 预设列表 preference key，默认 `${prefKey}.presets` */
  presetsKey?: string;
  /** 所有可选项目的 key 列表 */
  allProjectKeys: string[];
  /** 全选状态的内存表达：search 页为空集合，其它页面可显式保存全部项目 */
  allSelectionMode?: AllSelectionMode;
  /** selectedProjects 的持久化格式 */
  selectionStorageFormat?: SelectionStorageFormat;
  /** 选中项目变化时的回调 */
  onChange?: (selectedProjects: Set<string>) => void;
}

export interface UsePresetsResult {
  /** 当前预设列表 */
  presets: Preset[];
  /** 当前选中的项目 */
  selectedProjects: Set<string>;
  /** 当前项目集合对应的选中项偏好是否已完成读取 */
  selectionHydrated: boolean;
  /** 是否全选 */
  isAllSelected: boolean;
  /** 切换单个项目 */
  toggleProject: (proj: string) => void;
  /** 全选 */
  toggleAll: () => void;
  /** 应用预设 */
  applyPreset: (preset: Preset) => void;
  /** 判断是否匹配某预设 */
  matchingPreset: (preset: Preset) => boolean;
  /** 保存预设列表 */
  savePresets: (newPresets: Preset[]) => void;
  /** 预设弹窗显示状态 */
  showPresetModal: boolean;
  /** 打开/关闭预设弹窗 */
  setShowPresetModal: (show: boolean) => void;
  /** 获取逗号分隔的项目字符串（用于 API 调用） */
  getProjectsParam: () => string | undefined;
}

export function usePresets(options: UsePresetsOptions): UsePresetsResult {
  const {
    prefKey = 'search',
    selectedProjectsKey = `${prefKey}.selectedProjects`,
    presetsKey = `${prefKey}.presets`,
    allProjectKeys,
    allSelectionMode = 'empty',
    selectionStorageFormat = 'csv',
    onChange,
  } = options;
  const allProjectKeysKey = allProjectKeys.join('\0');
  const projectKeys = useMemo(
    () => allProjectKeysKey.split('\0').filter(Boolean),
    [allProjectKeysKey],
  );
  const {
    presets: globalPresets,
    loading: workbenchLoading,
    getPreference,
    savePresets: saveGlobalPresets,
  } = useWorkbenchData();

  const [presets, setPresets] = useState<Preset[]>(DEFAULT_PRESETS);
  const [selectedProjects, setSelectedProjects] = useState<Set<string>>(new Set());
  const selectedProjectsRef = useRef(selectedProjects);
  const [hydratedSelectionKey, setHydratedSelectionKey] = useState<string | null>(null);
  const [showPresetModal, setShowPresetModal] = useState(false);
  const selectionHydrationKey = `${selectedProjectsKey}\0${allSelectionMode}\0${allProjectKeysKey}`;
  const selectionHydrated = hydratedSelectionKey === selectionHydrationKey;

  // 计算是否全选
  const isAllSelected = isAllProjectsSelected(selectedProjects, projectKeys, allSelectionMode);

  const persistSelection = useCallback((next: Set<string>) => {
    enqueueSelectionWrite(selectedProjectsKey, serializeProjectSelection({
      selectedProjects: next,
      allProjectKeys: projectKeys,
      allSelectionMode,
      format: selectionStorageFormat,
    }));
  }, [allSelectionMode, projectKeys, selectedProjectsKey, selectionStorageFormat]);

  const replaceSelectedProjects = useCallback((next: Set<string>) => {
    selectedProjectsRef.current = next;
    setSelectedProjects(next);
  }, []);

  // 切换单个项目
  const toggleProject = useCallback((proj: string) => {
    const next = nextProjectSelection(proj, {
      current: selectedProjectsRef.current,
      allProjectKeys: projectKeys,
      allSelectionMode,
    });
    replaceSelectedProjects(next);
    persistSelection(next);
    onChange?.(next);
  }, [allSelectionMode, onChange, persistSelection, projectKeys, replaceSelectedProjects]);

  // 全选
  const toggleAll = useCallback(() => {
    const next = allProjectsSelection(projectKeys, allSelectionMode);
    replaceSelectedProjects(next);
    persistSelection(next);
    onChange?.(next);
  }, [allSelectionMode, onChange, persistSelection, projectKeys, replaceSelectedProjects]);

  // 应用预设
  const applyPreset = useCallback((preset: Preset) => {
    const projects = filterProjectList(preset.projects, projectKeys);
    if (projects.length === 0) return;

    const next = new Set(projects);
    replaceSelectedProjects(next);
    persistSelection(next);
    onChange?.(next);
  }, [onChange, persistSelection, projectKeys, replaceSelectedProjects]);

  // 判断是否匹配某预设
  const matchingPreset = useCallback((preset: Preset): boolean => {
    if (isAllSelected) return false;
    const projects = filterProjectList(preset.projects, projectKeys);
    if (selectedProjects.size !== projects.length) return false;
    return projects.every((p) => selectedProjects.has(p));
  }, [isAllSelected, projectKeys, selectedProjects]);

  // 保存预设列表
  const savePresets = useCallback((newPresets: Preset[]) => {
    void saveGlobalPresets(newPresets).catch(() => {
      // Provider 保留可展示的错误；本地状态继续使用最后一次已落盘值。
    });
  }, [saveGlobalPresets]);

  // 获取 API 参数
  const getProjectsParam = useCallback((): string | undefined => {
    return projectsParam(selectedProjects, projectKeys, allSelectionMode);
  }, [allSelectionMode, projectKeys, selectedProjects]);

  // 初始化：项目选择仍使用页面自己的 key 和格式。
  useEffect(() => {
    let cancelled = false;
    (async () => {
      const savedProjects = await loadPreference(selectedProjectsKey);
      if (cancelled) return;
      replaceSelectedProjects(parseProjectSelection(savedProjects, {
        allProjectKeys: projectKeys,
        allSelectionMode,
      }));
      setHydratedSelectionKey(selectionHydrationKey);
    })();
    return () => { cancelled = true; };
  }, [allSelectionMode, projectKeys, replaceSelectedProjects, selectedProjectsKey, selectionHydrationKey]);

  // 全局预设优先；只有全局值不存在时才读取页面旧 key。
  useEffect(() => {
    if (workbenchLoading) return;
    let cancelled = false;
    const globalRaw = getPreference('global.presets');

    if (globalRaw !== null) {
      setPresets(globalPresets.map((preset) => ({
        ...preset,
        projects: filterProjectList(preset.projects, projectKeys),
      })));
      return;
    }

    if (presetsKey === 'global.presets') {
      setPresets(DEFAULT_PRESETS);
      return;
    }

    (async () => {
      const savedPresets = await loadPreference(presetsKey);
      if (cancelled) return;
      if (savedPresets !== null) {
        try {
          const parsed = JSON.parse(savedPresets) as Preset[];
          if (Array.isArray(parsed)) {
            setPresets(parsed.map(p => ({
              ...p,
              projects: filterProjectList(p.projects, projectKeys),
            })));
            return;
          }
        } catch { /* ignore */ }
      }
      setPresets(DEFAULT_PRESETS);
    })();
    return () => { cancelled = true; };
  }, [getPreference, globalPresets, presetsKey, projectKeys, workbenchLoading]);

  return {
    presets,
    selectedProjects,
    selectionHydrated,
    isAllSelected,
    toggleProject,
    toggleAll,
    applyPreset,
    matchingPreset,
    savePresets,
    showPresetModal,
    setShowPresetModal,
    getProjectsParam,
  };
}
