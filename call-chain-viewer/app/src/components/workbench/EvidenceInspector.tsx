'use client';

import {
  useId,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
} from 'react';

export type EvidenceInspectorTab = 'evidence' | 'details' | 'summary';

export interface EvidenceInspectorProps {
  title: string;
  subtitle?: string;
  activeTab: EvidenceInspectorTab;
  collapsed: boolean;
  showCollapseAction?: boolean;
  onTabChange: (tab: EvidenceInspectorTab) => void;
  onCollapsedChange: (collapsed: boolean) => void;
  evidence: ReactNode;
  details: ReactNode;
  summary: ReactNode;
}

const TABS: readonly { id: EvidenceInspectorTab; label: string }[] = [
  { id: 'evidence', label: '证据' },
  { id: 'details', label: '详情' },
  { id: 'summary', label: '摘要' },
];

export function EvidenceInspector({
  title,
  subtitle,
  activeTab,
  collapsed,
  showCollapseAction = true,
  onTabChange,
  onCollapsedChange,
  evidence,
  details,
  summary,
}: EvidenceInspectorProps) {
  const id = useId();

  if (collapsed) {
    return (
      <aside
        aria-label="证据检查器"
        className="border-l border-[var(--line)] bg-[var(--panel)] p-1"
      >
        <button
          type="button"
          onClick={() => onCollapsedChange(false)}
          className="w-full rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 text-xs font-semibold text-[var(--text)]"
        >
          展开证据检查器
        </button>
      </aside>
    );
  }

  const content = { evidence, details, summary }[activeTab];
  const panelId = `${id}-panel`;

  const handleTabKeyDown = (
    event: ReactKeyboardEvent<HTMLButtonElement>,
    currentIndex: number
  ) => {
    let nextIndex: number;
    if (event.key === 'ArrowRight') {
      nextIndex = (currentIndex + 1) % TABS.length;
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (currentIndex - 1 + TABS.length) % TABS.length;
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = TABS.length - 1;
    } else {
      return;
    }

    event.preventDefault();
    const nextTab = TABS[nextIndex];
    document.getElementById(`${id}-tab-${nextTab.id}`)?.focus();
    onTabChange(nextTab.id);
  };

  return (
    <aside
      aria-label="证据检查器"
      className="flex min-h-0 flex-col bg-[var(--panel)] text-[var(--text)]"
    >
      <header className="flex items-start justify-between gap-3 border-b border-[var(--line)] p-3">
        <div className="min-w-0">
          <h2 className="break-words text-sm font-semibold">{title}</h2>
          {subtitle ? (
            <p className="mt-1 break-words text-xs text-[var(--text-muted)]">
              {subtitle}
            </p>
          ) : null}
        </div>
        {showCollapseAction ? (
          <button
            type="button"
            onClick={() => onCollapsedChange(true)}
            className="shrink-0 rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 text-xs font-semibold text-[var(--text)]"
          >
            收起证据检查器
          </button>
        ) : null}
      </header>

      <div
        role="tablist"
        aria-label="证据检查器视图"
        className="grid grid-cols-3 border-b border-[var(--line)] p-1"
      >
        {TABS.map((tab, index) => {
          const selected = tab.id === activeTab;
          return (
            <button
              key={tab.id}
              id={`${id}-tab-${tab.id}`}
              type="button"
              role="tab"
              aria-selected={selected}
              aria-controls={panelId}
              tabIndex={selected ? 0 : -1}
              onClick={() => onTabChange(tab.id)}
              onKeyDown={(event) => handleTabKeyDown(event, index)}
              className={`rounded-md px-2 text-xs font-semibold ${selected ? 'bg-[var(--accent-light)] text-[var(--accent-hover)]' : 'text-[var(--text-muted)] hover:bg-[var(--panel-raised)]'}`}
            >
              {tab.label}
            </button>
          );
        })}
      </div>

      <div
        id={panelId}
        role="tabpanel"
        aria-labelledby={`${id}-tab-${activeTab}`}
        className="min-h-0 flex-1 overflow-y-auto p-3"
      >
        {content}
      </div>
    </aside>
  );
}
