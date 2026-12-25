'use client';

import { useCallback, useMemo, useState } from 'react';
import type { AnalysisSnapshot } from '@/types/code-logic';
import { mapRuntimeTrace, type ImportedRuntimeTrace, type RuntimeTraceProjection } from '@/lib/code-logic/runtime-trace-projection';

export interface RuntimeTraceOverlayState {
  projection: RuntimeTraceProjection | null;
  stale: boolean;
  error: string | null;
  importTrace: (trace: ImportedRuntimeTrace) => void;
  clear: () => void;
}

export function useRuntimeTraceOverlay(snapshot: AnalysisSnapshot | null, semanticRevision: string): RuntimeTraceOverlayState {
  const [projection, setProjection] = useState<RuntimeTraceProjection | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [importedKey, setImportedKey] = useState<string | null>(null);

  const currentKey = useMemo(() => (snapshot ? `${snapshot.id}@${semanticRevision}` : null), [snapshot, semanticRevision]);
  const stale = projection !== null && importedKey !== null && importedKey !== currentKey;

  const importTrace = useCallback((trace: ImportedRuntimeTrace) => {
    if (!snapshot) {
      setError('no snapshot loaded');
      return;
    }
    try {
      const mapped = mapRuntimeTrace(snapshot, trace, semanticRevision);
      setProjection(mapped);
      setImportedKey(`${snapshot.id}@${semanticRevision}`);
      setError(null);
    } catch (cause) {
      setProjection(null);
      setError(cause instanceof Error ? cause.message : 'trace import failed');
    }
  }, [snapshot, semanticRevision]);

  const clear = useCallback(() => {
    setProjection(null);
    setImportedKey(null);
    setError(null);
  }, []);

  return { projection, stale, error, importTrace, clear };
}
