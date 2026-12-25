import type { AnalysisSnapshot, StableId } from '@/types/code-logic';

export interface ImportedRuntimeEvent {
  methodName: string;
  callSiteHint?: string;
  ownerHint?: string;
}

export interface ImportedRuntimeTrace {
  snapshotId: StableId;
  semanticRevision: string;
  events: ImportedRuntimeEvent[];
}

export type TraceMappingStatus = 'exact_callsite' | 'unique_method' | 'ambiguous_method' | 'unmapped';

export interface TraceMapping {
  index: number;
  status: TraceMappingStatus;
  callSiteId?: StableId;
  methodId?: StableId;
  candidateMethodIds?: StableId[];
}

export interface RuntimeTraceProjection {
  origin: 'IMPORTED_RUNTIME';
  mappings: TraceMapping[];
}

export function mapRuntimeTrace(snapshot: AnalysisSnapshot, trace: ImportedRuntimeTrace, expectedRevision = 'BASE'): RuntimeTraceProjection {
  if (trace.snapshotId !== snapshot.id) {
    throw new Error(`stale imported trace: snapshot ${trace.snapshotId} does not match ${snapshot.id}`);
  }
  if (trace.semanticRevision !== expectedRevision) {
    throw new Error(`stale imported trace: semantic revision ${trace.semanticRevision} does not match ${expectedRevision}`);
  }
  const mappings: TraceMapping[] = trace.events.map((event, index) => {
    if (event.callSiteHint) {
      const callSite = snapshot.callSites.find(site => site.id === event.callSiteHint);
      if (callSite) return { index, status: 'exact_callsite', callSiteId: callSite.id, methodId: callSite.callerMethodId };
    }
    const byName = snapshot.methods.filter(method => method.methodName === event.methodName);
    const narrowed = event.ownerHint ? byName.filter(method => method.ownerClassFqn === event.ownerHint || method.ownerClassFqn.endsWith(`.${event.ownerHint}`)) : byName;
    if (narrowed.length === 1) return { index, status: 'unique_method', methodId: narrowed[0].id };
    if (narrowed.length > 1) return { index, status: 'ambiguous_method', candidateMethodIds: narrowed.map(method => method.id) };
    if (byName.length > 1) return { index, status: 'ambiguous_method', candidateMethodIds: byName.map(method => method.id) };
    return { index, status: 'unmapped' };
  });
  return { origin: 'IMPORTED_RUNTIME', mappings };
}
