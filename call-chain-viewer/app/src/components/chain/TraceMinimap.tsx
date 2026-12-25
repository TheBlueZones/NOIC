'use client';

import { useMemo } from 'react';
import type {
  ChainInstance,
  ChainInstanceId,
  ChainProjection,
  NormalizedChain,
} from '@/types/chain-workspace';
import type { ChainVisibleRange } from './ChainTreeView';

export type TraceMinimapMarkerKind =
  | 'entry'
  | 'rpc'
  | 'database'
  | 'termination'
  | 'match'
  | 'selected';

export interface TraceMinimapMarker {
  instanceId: ChainInstanceId;
  kind: TraceMinimapMarkerKind;
  label: string;
  rowIndex: number;
  selected: boolean;
  inViewport: boolean;
}

export interface TraceMinimapMarkerResult {
  markers: TraceMinimapMarker[];
  omittedCount: number;
}

export const MAX_TRACE_MINIMAP_MARKERS = 160;

export interface TraceMinimapProps {
  model: NormalizedChain;
  projection: ChainProjection;
  selectedInstanceId: ChainInstanceId | null;
  visibleRange: ChainVisibleRange;
  onLocate: (instanceId: ChainInstanceId) => void;
}

function normalizedRange(
  visibleRange: ChainVisibleRange,
  rowCount: number
): ChainVisibleRange {
  if (rowCount === 0) return { startIndex: 0, endIndex: -1 };
  const startIndex = Math.max(
    0,
    Math.min(rowCount - 1, visibleRange.startIndex)
  );
  const endIndex = Math.max(
    startIndex,
    Math.min(rowCount - 1, visibleRange.endIndex)
  );
  return { startIndex, endIndex };
}

function markerLabel(instance: ChainInstance): string {
  return instance.kind === 'entry'
    ? instance.entry.handler
    : instance.node.call || instance.node.fullMethod || instance.instanceId;
}

function markerKind(
  instance: ChainInstance,
  matched: boolean,
  selected: boolean
): TraceMinimapMarkerKind | null {
  if (instance.kind === 'entry') return 'entry';
  if (instance.evidence.termination.status === 'available') {
    return 'termination';
  }
  if (instance.evidence.table.status === 'available') return 'database';
  if (instance.evidence.rpc.status === 'available') return 'rpc';
  if (matched) return 'match';
  if (selected) return 'selected';
  return null;
}

function evenlySample<T>(items: readonly T[], count: number): T[] {
  if (count <= 0 || items.length === 0) return [];
  if (count >= items.length) return [...items];
  if (count === 1) return [items[Math.floor((items.length - 1) / 2)]];

  return Array.from({ length: count }, (_, index) => {
    const sourceIndex = Math.floor((index * (items.length - 1)) / (count - 1));
    return items[sourceIndex];
  });
}

function addMarkers(
  retained: Map<ChainInstanceId, TraceMinimapMarker>,
  markers: readonly TraceMinimapMarker[]
): void {
  for (const marker of markers) retained.set(marker.instanceId, marker);
}

function boundedMarkers(
  candidates: readonly TraceMinimapMarker[]
): TraceMinimapMarker[] {
  if (candidates.length <= MAX_TRACE_MINIMAP_MARKERS) return [...candidates];

  const endpoints = [candidates[0], candidates.at(-1)].filter(
    (marker): marker is TraceMinimapMarker => marker !== undefined
  );
  const primary = candidates.filter(
    (marker) => marker.kind === 'entry' || marker.selected
  );
  const viewport = candidates.filter((marker) => marker.inViewport);
  const mandatory = new Map<ChainInstanceId, TraceMinimapMarker>();
  addMarkers(mandatory, primary);
  addMarkers(mandatory, endpoints);
  addMarkers(mandatory, viewport);

  const retained = new Map<ChainInstanceId, TraceMinimapMarker>();
  if (mandatory.size <= MAX_TRACE_MINIMAP_MARKERS) {
    addMarkers(retained, [...mandatory.values()]);
  } else {
    addMarkers(retained, primary);
    addMarkers(retained, endpoints);
    const viewportPool = viewport.filter(
      (marker) => !retained.has(marker.instanceId)
    );
    addMarkers(
      retained,
      evenlySample(viewportPool, MAX_TRACE_MINIMAP_MARKERS - retained.size)
    );
  }

  const remaining = candidates.filter(
    (marker) => !retained.has(marker.instanceId)
  );
  addMarkers(
    retained,
    evenlySample(remaining, MAX_TRACE_MINIMAP_MARKERS - retained.size)
  );

  return [...retained.values()]
    .sort((left, right) => left.rowIndex - right.rowIndex)
    .slice(0, MAX_TRACE_MINIMAP_MARKERS);
}

export function deriveTraceMinimapMarkers(
  model: NormalizedChain,
  projection: ChainProjection,
  selectedInstanceId: ChainInstanceId | null,
  visibleRange: ChainVisibleRange
): TraceMinimapMarkerResult {
  const range = normalizedRange(visibleRange, projection.rows.length);
  const candidates: TraceMinimapMarker[] = [];

  projection.rows.forEach((row, rowIndex) => {
    const instance = model.instancesById.get(row.instanceId);
    if (!instance) return;
    const selected = row.instanceId === selectedInstanceId;
    const kind = markerKind(instance, row.matched, selected);
    if (!kind) return;
    candidates.push({
      instanceId: row.instanceId,
      kind,
      label: markerLabel(instance),
      rowIndex,
      selected,
      inViewport: rowIndex >= range.startIndex && rowIndex <= range.endIndex,
    });
  });

  const markers = boundedMarkers(candidates);
  return { markers, omittedCount: candidates.length - markers.length };
}

function terminationValue(
  model: NormalizedChain,
  instanceId: ChainInstanceId
): 'cycle' | 'truncated' | null {
  const evidence = model.instancesById.get(instanceId)?.evidence.termination;
  return evidence?.status === 'available' ? evidence.value : null;
}

function accessibleName(
  model: NormalizedChain,
  marker: TraceMinimapMarker
): string {
  switch (marker.kind) {
    case 'entry':
      return `定位${marker.selected ? '当前' : ''}入口 ${marker.label}`;
    case 'rpc':
      return `定位${marker.selected ? '当前 ' : ' '}RPC ${marker.label}`;
    case 'database':
      return `定位${marker.selected ? '当前' : ''}数据库 ${marker.label}`;
    case 'termination':
      return `定位${marker.selected ? '当前' : ''}${terminationValue(model, marker.instanceId) === 'cycle' ? '循环' : '截断'} ${marker.label}`;
    case 'match':
      return `${marker.selected ? '当前' : ''}搜索命中 ${marker.label}`;
    case 'selected':
      return `定位当前方法 ${marker.label}`;
  }
}

export function TraceMinimap({
  model,
  projection,
  selectedInstanceId,
  visibleRange,
  onLocate,
}: TraceMinimapProps) {
  const result = useMemo(
    () =>
      deriveTraceMinimapMarkers(
        model,
        projection,
        selectedInstanceId,
        visibleRange
      ),
    [model, projection, selectedInstanceId, visibleRange]
  );
  const rowCount = projection.rows.length;
  const range = normalizedRange(visibleRange, rowCount);
  const fullRange =
    rowCount > 0 && range.startIndex === 0 && range.endIndex === rowCount - 1;
  const denominator = Math.max(rowCount - 1, 1);
  const viewportTop =
    rowCount === 0 ? 0 : (range.startIndex / rowCount) * 100;
  const viewportHeight =
    rowCount === 0
      ? 0
      : (Math.max(range.endIndex - range.startIndex + 1, 1) / rowCount) * 100;
  const viewportText =
    rowCount === 0
      ? '当前视口 0–0 / 0'
      : `当前视口 ${range.startIndex + 1}–${range.endIndex + 1} / ${rowCount}`;

  return (
    <nav
      aria-label="调用链缩略轨道"
      className="trace-minimap flex min-h-0 w-4 flex-col"
    >
      <span className="sr-only">{viewportText}</span>
      <div
        className="trace-minimap__track relative min-h-48 flex-1 rounded-full bg-[var(--surface-muted)]"
        data-testid="trace-minimap-track"
      >
        <div
          aria-hidden="true"
          className="trace-minimap__viewport pointer-events-none absolute inset-x-0 rounded-full border border-[var(--accent)] bg-[var(--accent)]/10 motion-reduce:transition-none"
          data-full-range={fullRange}
          data-testid="trace-minimap-viewport"
          style={{ top: `${viewportTop}%`, height: `${viewportHeight}%` }}
        />
        {result.markers.map((marker) => (
          <button
            key={marker.instanceId}
            type="button"
            aria-label={accessibleName(model, marker)}
            aria-current={marker.selected ? 'true' : undefined}
            title={marker.label}
            data-trace-marker-kind={marker.kind}
            data-trace-marker-in-viewport={marker.inViewport || undefined}
            className={`trace-minimap__marker trace-minimap__marker--${marker.kind} absolute left-1/2 flex h-3 w-3 -translate-x-1/2 -translate-y-1/2 items-center justify-center p-0 motion-reduce:transition-none${marker.selected ? ' trace-minimap__marker--selected' : ''}`}
            style={{
              top: `${(marker.rowIndex / denominator) * 100}%`,
              minHeight: 0,
            }}
            onClick={() => onLocate(marker.instanceId)}
          >
            <span
              aria-hidden="true"
              data-trace-minimap-shape={
                marker.selected || marker.kind === 'termination'
                  ? 'line'
                  : 'dot'
              }
              className={`trace-minimap__marker-shape block${marker.selected || marker.kind === 'termination' ? ' h-0.5 w-3 rounded-full bg-current' : ' h-1.5 w-1.5 rounded-full border border-current'}`}
            />
          </button>
        ))}
      </div>
      {result.omittedCount > 0 ? (
        <span className="sr-only">已聚合 {result.omittedCount} 个标记</span>
      ) : null}
    </nav>
  );
}
