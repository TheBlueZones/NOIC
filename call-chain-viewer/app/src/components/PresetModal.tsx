// 预设管理弹窗组件 - 左右分栏：预设列表 + 编辑区

'use client';

import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react';
import type { Preset } from '@/hooks/usePresets';

interface PresetModalProps {
  presets: Preset[];
  allProjects: { key: string; label: string }[];
  onSave: (presets: Preset[]) => Promise<void>;
  onClose: () => void;
}

function focusableElements(dialog: HTMLDialogElement) {
  return Array.from(
    dialog.querySelectorAll<HTMLElement>(
      'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
    )
  ).filter(
    (element) =>
      !element.hasAttribute('hidden') &&
      element.getAttribute('aria-hidden') !== 'true'
  );
}

export function PresetModal({ presets, allProjects, onSave, onClose }: PresetModalProps) {
  const [localPresets, setLocalPresets] = useState<Preset[]>(() => JSON.parse(JSON.stringify(presets)));
  const [selectedId, setSelectedId] = useState<string | null>(localPresets[0]?.id ?? null);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const closeButtonRef = useRef<HTMLButtonElement>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const savingRef = useRef(false);

  const selected = localPresets.find((p) => p.id === selectedId) ?? null;

  const requestClose = () => {
    if (!savingRef.current) onClose();
  };

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    if (!openerRef.current && document.activeElement instanceof HTMLElement) {
      openerRef.current = document.activeElement;
    }
    if (typeof dialog.showModal === 'function' && !dialog.open) {
      dialog.showModal();
    } else if (!dialog.open) {
      dialog.setAttribute('open', '');
    }
    closeButtonRef.current?.focus();

    return () => {
      if (dialog.open && typeof dialog.close === 'function') dialog.close();
      const opener = openerRef.current;
      queueMicrotask(() => {
        if (!dialog.isConnected && opener?.isConnected) opener.focus();
      });
    };
  }, []);

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDialogElement>) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      requestClose();
      return;
    }
    if (event.key !== 'Tab') return;

    const dialog = dialogRef.current;
    if (!dialog) return;
    const focusable = focusableElements(dialog);
    if (focusable.length === 0) {
      event.preventDefault();
      closeButtonRef.current?.focus();
      return;
    }

    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const activeElement = document.activeElement;
    if (
      event.shiftKey &&
      (activeElement === first || !dialog.contains(activeElement))
    ) {
      event.preventDefault();
      last.focus();
    } else if (
      !event.shiftKey &&
      (activeElement === last || !dialog.contains(activeElement))
    ) {
      event.preventDefault();
      first.focus();
    }
  };

  const addPreset = () => {
    const id = `preset_${Date.now()}`;
    const newPreset: Preset = { id, name: '新预设', projects: [] };
    setLocalPresets((prev) => [...prev, newPreset]);
    setSelectedId(id);
  };

  const updatePreset = (id: string, patch: Partial<Preset>) => {
    setLocalPresets((prev) => prev.map((p) => (p.id === id ? { ...p, ...patch } : p)));
  };

  const deletePreset = (id: string) => {
    setLocalPresets((prev) => {
      const next = prev.filter((p) => p.id !== id);
      if (selectedId === id) setSelectedId(next[0]?.id ?? null);
      return next;
    });
  };

  const toggleProjectInPreset = (proj: string) => {
    if (!selected) return;
    const has = selected.projects.includes(proj);
    updatePreset(selected.id, {
      projects: has ? selected.projects.filter((p) => p !== proj) : [...selected.projects, proj],
    });
  };

  const handleSave = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    setSaveError(null);
    try {
      await onSave(localPresets);
    } catch (reason) {
      setSaveError(
        reason instanceof Error && reason.message
          ? reason.message
          : '保存预设失败，请重试'
      );
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  return (
    <dialog
      ref={dialogRef}
      aria-label="预设管理"
      aria-modal="true"
      onCancel={(event) => {
        event.preventDefault();
        requestClose();
      }}
      onKeyDown={handleKeyDown}
      className="fixed inset-0 z-50 m-0 h-full max-h-none w-full max-w-none border-0 bg-transparent p-0 backdrop:bg-transparent"
    >
      <div
        className="flex h-full w-full items-center justify-center p-3"
        style={{ background: 'rgba(0,0,0,0.5)' }}
        onMouseDown={(event) => {
          if (event.currentTarget === event.target) requestClose();
        }}
      >
        <div
          className="flex max-h-[70vh] w-[min(600px,100%)] overflow-hidden rounded-xl shadow-2xl"
          style={{ background: 'var(--card)', border: '1px solid var(--border)' }}
        >
        {/* 左侧：预设列表 */}
        <div className="w-[200px] shrink-0 flex flex-col" style={{ borderRight: '1px solid var(--border)' }}>
          <div className="px-4 py-3 flex items-center justify-between" style={{ borderBottom: '1px solid var(--border)' }}>
            <span className="text-sm font-semibold" style={{ color: 'var(--foreground)' }}>预设列表</span>
            <button
              type="button"
              aria-label="新建预设"
              onClick={addPreset}
              className="text-xs px-2 py-1 rounded transition-colors"
              style={{ color: 'var(--accent)', border: '1px solid var(--border)' }}
            >
              + 新建
            </button>
          </div>
          <div className="flex-1 overflow-y-auto">
            {localPresets.map((p) => (
              <button
                key={p.id}
                type="button"
                aria-pressed={p.id === selectedId}
                onClick={() => setSelectedId(p.id)}
                className="w-full px-4 py-2.5 text-left text-sm transition-colors"
                style={{
                  background: p.id === selectedId ? 'var(--card-hover)' : 'transparent',
                  color: p.id === selectedId ? 'var(--foreground)' : 'var(--muted)',
                  borderBottom: '1px solid var(--border)',
                }}
              >
                <div className="truncate">★ {p.name}</div>
                <div className="text-xs mt-0.5" style={{ color: 'var(--muted)' }}>
                  {p.projects.length} 个项目
                </div>
              </button>
            ))}
          </div>
        </div>

        {/* 右侧：编辑区 */}
        <div className="flex-1 flex flex-col">
          <div className="px-4 py-3 flex items-center justify-between" style={{ borderBottom: '1px solid var(--border)' }}>
            <span className="text-sm font-semibold" style={{ color: 'var(--foreground)' }}>
              {selected ? '编辑预设' : '选择预设'}
            </span>
            <button
              ref={closeButtonRef}
              type="button"
              aria-label="关闭预设管理"
              disabled={saving}
              onClick={requestClose}
              className="text-sm disabled:cursor-not-allowed disabled:opacity-60"
              style={{ color: 'var(--muted)' }}
            >
              ✕
            </button>
          </div>

          {selected ? (
            <div className="flex-1 overflow-y-auto p-4 space-y-4">
              {/* 预设名称 */}
              <div>
                <label className="text-xs mb-1 block" style={{ color: 'var(--muted)' }}>预设名称</label>
                <input
                  type="text"
                  value={selected.name}
                  onChange={(e) => updatePreset(selected.id, { name: e.target.value })}
                  className="w-full px-3 py-2 rounded-lg text-sm focus:outline-none focus:ring-2"
                  style={{
                    background: 'var(--background)',
                    border: '1px solid var(--border)',
                    color: 'var(--foreground)',
                  }}
                />
              </div>

              {/* 项目勾选 */}
              <div>
                <label className="text-xs mb-2 block" style={{ color: 'var(--muted)' }}>
                  包含项目（{selected.projects.length}/{allProjects.length}）
                </label>
                <div className="grid grid-cols-3 gap-2">
                  {allProjects.map((p) => {
                    const checked = selected.projects.includes(p.key);
                    return (
                      <button
                        key={p.key}
                        type="button"
                        onClick={() => toggleProjectInPreset(p.key)}
                        className="px-2.5 py-1.5 text-xs rounded-md transition-all font-mono text-left"
                        style={{
                          background: checked ? 'var(--accent-light)' : 'transparent',
                          color: checked ? 'var(--accent)' : 'var(--muted)',
                          border: '1px solid var(--border)',
                        }}
                      >
                        {checked ? '✓ ' : ''}{p.key}
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* 操作按钮 */}
              {saveError ? (
                <p role="alert" className="text-xs text-red-600 dark:text-red-400">
                  {saveError}
                </p>
              ) : null}
              <div className="flex items-center justify-between pt-2">
                <button
                  type="button"
                  onClick={() => deletePreset(selected.id)}
                  className="text-xs px-3 py-1.5 rounded-lg transition-colors text-red-500 hover:bg-red-50 dark:hover:bg-red-900/20"
                  style={{ border: '1px solid var(--border)' }}
                >
                  删除预设
                </button>
                <button
                  type="button"
                  disabled={saving}
                  aria-busy={saving || undefined}
                  onClick={() => void handleSave()}
                  className="text-xs px-4 py-1.5 rounded-lg transition-all bg-gradient-to-r from-blue-500 to-blue-600 text-white hover:from-blue-600 hover:to-blue-700 shadow-sm disabled:opacity-60"
                >
                  {saving ? '保存中…' : '保存全部'}
                </button>
              </div>
            </div>
          ) : (
            <div className="flex-1 flex items-center justify-center">
              <p className="text-sm" style={{ color: 'var(--muted)' }}>点击左侧预设或新建一个</p>
            </div>
          )}
        </div>
        </div>
      </div>
    </dialog>
  );
}
