'use client';

import type { ChainSplitView, ChainView } from '@/lib/chain-url-state';

export interface ChainViewSwitchProps {
  value: ChainView;
  onChange: (view: ChainView) => void;
  disabled?: boolean;
  split?: ChainSplitView | undefined;
  onSplitChange?: (split: ChainSplitView | undefined) => void;
}

const VIEWS: readonly (readonly [ChainView, string])[] = [
  ['pseudocode', '伪代码视图'],
  ['tree', '树形视图'],
  ['topology', '拓扑视图'],
];

const SPLITS: readonly (readonly [ChainSplitView, string])[] = [
  ['pseudocode-tree', '伪代码 + 树形'],
  ['pseudocode-topology', '伪代码 + 拓扑'],
];

export function ChainViewSwitch({
  value,
  onChange,
  disabled = false,
  split,
  onSplitChange,
}: ChainViewSwitchProps) {
  return (
    <div
      role="group"
      aria-label="调用链视图"
      className="trace-view-switch inline-flex"
    >
      {VIEWS.map(([view, label]) => (
        <button
          key={view}
          type="button"
          aria-pressed={value === view && !split}
          disabled={disabled}
          onClick={() => {
            if (view !== value || split) onChange(view);
          }}
          className="trace-view-switch__button min-h-8 px-3 text-xs focus-visible:outline-2 focus-visible:outline-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
        >
          {label}
        </button>
      ))}
      {SPLITS.map(([splitValue, label]) => (
        <button
          key={splitValue}
          type="button"
          aria-pressed={split === splitValue}
          disabled={disabled}
          onClick={() => {
            if (split === splitValue) onSplitChange?.(undefined);
            else onSplitChange?.(splitValue);
          }}
          className="trace-view-switch__button min-h-8 px-3 text-xs focus-visible:outline-2 focus-visible:outline-offset-2 disabled:cursor-not-allowed disabled:opacity-50"
        >
          {label}
        </button>
      ))}
    </div>
  );
}
