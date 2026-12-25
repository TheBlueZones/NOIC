'use client';

import { useState } from 'react';
import { LoadingState } from '@/components/ui/LoadingState';
import type { FlowData, MapperOpWithEntries } from '@/types/table-workspace';

const OP_CONFIG = {
  insert: {
    label: '写入',
    color: 'emerald',
    icon: '↘',
    bgClass: 'bg-emerald-50 dark:bg-emerald-900/20',
    textClass: 'text-emerald-600 dark:text-emerald-400',
    borderClass: 'border-emerald-200 dark:border-emerald-800',
    badgeClass:
      'bg-emerald-100 dark:bg-emerald-900/30 text-emerald-700 dark:text-emerald-300',
  },
  select: {
    label: '读取',
    color: 'blue',
    icon: '↗',
    bgClass: 'bg-blue-50 dark:bg-blue-900/20',
    textClass: 'text-blue-600 dark:text-blue-400',
    borderClass: 'border-blue-200 dark:border-blue-800',
    badgeClass:
      'bg-blue-100 dark:bg-blue-900/30 text-blue-700 dark:text-blue-300',
  },
  update: {
    label: '修改',
    color: 'amber',
    icon: '↔',
    bgClass: 'bg-amber-50 dark:bg-amber-900/20',
    textClass: 'text-amber-600 dark:text-amber-400',
    borderClass: 'border-amber-200 dark:border-amber-800',
    badgeClass:
      'bg-amber-100 dark:bg-amber-900/30 text-amber-700 dark:text-amber-300',
  },
  delete: {
    label: '删除',
    color: 'red',
    icon: '✕',
    bgClass: 'bg-red-50 dark:bg-red-900/20',
    textClass: 'text-red-600 dark:text-red-400',
    borderClass: 'border-red-200 dark:border-red-800',
    badgeClass: 'bg-red-100 dark:bg-red-900/30 text-red-700 dark:text-red-300',
  },
} as const;

export function TableFlowView({
  data,
  loading,
  tableName,
}: {
  data: FlowData | null;
  loading: boolean;
  tableName: string;
}) {
  const [expandedOps, setExpandedOps] = useState<Set<string>>(
    new Set(['select', 'insert', 'update', 'delete'])
  );

  const toggleOp = (op: string) => {
    setExpandedOps((prev) => {
      const next = new Set(prev);
      if (next.has(op)) next.delete(op);
      else next.add(op);
      return next;
    });
  };

  if (loading) {
    return <LoadingState label="正在分析数据流向" />;
  }

  if (!data) return null;

  const { operations, stats } = data;
  const hasAnyData =
    stats.totalEntries > 0 ||
    Object.values(operations).some((ops) => ops.length > 0);

  if (!hasAnyData) {
    return (
      <div className="flex items-center justify-center h-64 text-gray-400">
        <div className="flex flex-col items-center gap-3">
          <svg
            className="w-12 h-12 opacity-30"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
          >
            <path
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeWidth={1.5}
              d="M20 12H4m0 0l4-4m-4 4l4 4"
            />
          </svg>
          <span className="text-sm">未找到该表的数据流向信息</span>
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-4 gap-3">
        {(['select', 'insert', 'update', 'delete'] as const).map((op) => {
          const cfg = OP_CONFIG[op];
          const count = stats[`${op}Count` as keyof typeof stats] as number;
          const mapperCount = operations[op].length;
          return (
            <div
              key={op}
              className={`rounded-lg border ${cfg.borderClass} ${cfg.bgClass} px-4 py-3`}
            >
              <div className={`text-lg font-bold ${cfg.textClass}`}>
                {count}
              </div>
              <div className="text-xs text-gray-500 dark:text-gray-400">
                {cfg.label}接口 · {mapperCount} 个 Mapper
              </div>
            </div>
          );
        })}
      </div>

      <div className="relative border rounded-lg border-gray-200 dark:border-gray-800 p-6">
        <div className="flex justify-center mb-6">
          <div className="px-6 py-3 rounded-lg bg-gray-900 dark:bg-gray-100 text-white dark:text-gray-900 font-mono font-bold text-sm shadow-lg">
            {tableName}
          </div>
        </div>

        <div className="grid grid-cols-2 gap-4">
          {(['insert', 'select', 'update', 'delete'] as const).map((op) => {
            const cfg = OP_CONFIG[op];
            const mappers = operations[op];
            const isExpanded = expandedOps.has(op);

            return (
              <div
                key={op}
                className={`rounded-lg border ${cfg.borderClass} overflow-hidden`}
              >
                <button
                  onClick={() => toggleOp(op)}
                  className={`w-full flex items-center justify-between px-4 py-2.5 ${cfg.bgClass} transition-colors hover:opacity-80`}
                >
                  <div className="flex items-center gap-2">
                    <span className={`text-sm font-medium ${cfg.textClass}`}>
                      {cfg.icon} {cfg.label}
                    </span>
                    <span
                      className={`text-[10px] px-1.5 py-0.5 rounded-full ${cfg.badgeClass}`}
                    >
                      {mappers.length}
                    </span>
                  </div>
                  <svg
                    className={`w-4 h-4 text-gray-400 transition-transform ${isExpanded ? 'rotate-180' : ''}`}
                    fill="none"
                    viewBox="0 0 24 24"
                    stroke="currentColor"
                  >
                    <path
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      strokeWidth={2}
                      d="M19 9l-7 7-7-7"
                    />
                  </svg>
                </button>

                {isExpanded && mappers.length > 0 && (
                  <div className="divide-y divide-gray-100 dark:divide-gray-800">
                    {mappers.map((mapper, idx) => (
                      <MapperEntryItem
                        key={idx}
                        mapper={mapper}
                        opConfig={cfg}
                      />
                    ))}
                  </div>
                )}

                {isExpanded && mappers.length === 0 && (
                  <div className="px-4 py-3 text-xs text-gray-400 text-center">
                    无
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

function MapperEntryItem({
  mapper,
  opConfig,
}: {
  mapper: MapperOpWithEntries;
  opConfig: (typeof OP_CONFIG)[keyof typeof OP_CONFIG];
}) {
  const [expanded, setExpanded] = useState(false);

  return (
    <div className="bg-white dark:bg-[#0d1117]">
      <button
        onClick={() => setExpanded(!expanded)}
        className="w-full flex items-center gap-2 px-4 py-2 text-left hover:bg-gray-50 dark:hover:bg-gray-800/50 transition-colors"
      >
        <svg
          className={`w-3 h-3 text-gray-400 transition-transform flex-shrink-0 ${expanded ? 'rotate-90' : ''}`}
          fill="none"
          viewBox="0 0 24 24"
          stroke="currentColor"
        >
          <path
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth={2}
            d="M9 5l7 7-7 7"
          />
        </svg>
        <span className="text-xs font-mono text-gray-700 dark:text-gray-300 truncate">
          {mapper.mapperClassName}#{mapper.mapperMethodName}
        </span>
        {mapper.entries.length > 0 && (
          <span
            className={`text-[10px] px-1.5 py-0.5 rounded-full flex-shrink-0 ${opConfig.badgeClass}`}
          >
            {mapper.entries.length}
          </span>
        )}
      </button>

      {expanded && mapper.entries.length > 0 && (
        <div className="pl-9 pr-4 pb-2 space-y-1">
          {mapper.entries.map((entry, idx) => (
            <div key={idx} className="flex items-center gap-2 text-xs py-1">
              <span
                className={`px-1.5 py-0.5 rounded text-[10px] font-medium ${
                  entry.entryType === 'http'
                    ? 'bg-green-100 dark:bg-green-900/30 text-green-700 dark:text-green-300'
                    : entry.entryType === 'dubbo'
                      ? 'bg-purple-100 dark:bg-purple-900/30 text-purple-700 dark:text-purple-300'
                      : 'bg-orange-100 dark:bg-orange-900/30 text-orange-700 dark:text-orange-300'
                }`}
              >
                {entry.entryType.toUpperCase()}
              </span>
              <span
                className="text-gray-600 dark:text-gray-400 truncate font-mono"
                title={entry.fullMethod}
              >
                {entry.showUri ||
                  entry.jobName ||
                  `${entry.simpleClassName}#${entry.methodName}`}
              </span>
            </div>
          ))}
        </div>
      )}

      {expanded && mapper.entries.length === 0 && (
        <div className="pl-9 pr-4 pb-2 text-[11px] text-gray-400">
          未追溯到入口接口
        </div>
      )}
    </div>
  );
}
