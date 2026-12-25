// 调用链详情页：路由身份、一次数据加载与工作台状态外壳。

'use client';

import { use, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { usePathname, useRouter, useSearchParams } from 'next/navigation';
import { AppLayout } from '@/components/AppLayout';
import { ChainWorkspace, type CodeLogicProjectionPayload } from '@/components/chain/ChainWorkspace';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';
import { useWorkbenchData } from '@/components/workbench/WorkbenchDataProvider';
import {
  parseChainUrlState,
  updateChainSearchParams,
  type ChainEvidenceMode,
  type ChainUrlPatch,
  type ChainView,
} from '@/lib/chain-url-state';
import {
  DEFAULT_KEY_NODE_TAGS,
  KEY_NODE_TAGS_PREF_KEY,
} from '@/lib/tag-utils';
import type { CallChainDoc } from '@/types/dsl';

interface ChainResponse {
  success: boolean;
  chain?: CallChainDoc;
  error?: string;
}

interface ChainFetchResult {
  response: Response;
  payload: ChainResponse;
}

interface ChainRequestEntry {
  controller: AbortController;
  promise: Promise<ChainFetchResult>;
  subscribers: number;
  abortScheduled: boolean;
}

interface ChainLoadState {
  identity: string;
  chainDoc: CallChainDoc | null;
  error: string | null;
  loading: boolean;
}

interface PageProps {
  params: Promise<{ id: string }>;
}

const inFlightChainRequests = new Map<string, ChainRequestEntry>();

const DEMO_CODE_LOGIC_SNAPSHOT_ID = 'order-processing';

function preferredView(value: string | null): ChainView {
  return value === 'topology' || value === 'tree' || value === 'pseudocode' ? value : 'tree';
}

function preferredKeyNodeTags(value: string | null): ReadonlySet<string> {
  if (!value) return new Set(DEFAULT_KEY_NODE_TAGS);
  try {
    const parsed: unknown = JSON.parse(value);
    if (!Array.isArray(parsed)) return new Set(DEFAULT_KEY_NODE_TAGS);
    return new Set(parsed.filter((tag): tag is string => typeof tag === 'string'));
  } catch {
    return new Set(DEFAULT_KEY_NODE_TAGS);
  }
}

function preferredEvidence(value: string | null): ChainEvidenceMode | undefined {
  return value === 'false' ? 'pinned' : undefined;
}

function buildHref(pathname: string, query: string): string {
  return query ? `${pathname}?${query}` : pathname;
}

function buildChainRequestUrl(id: string, project?: string, uri?: string): string {
  const requestParams = new URLSearchParams();
  if (project) requestParams.set('project', project);
  if (uri) requestParams.set('uri', uri);
  else requestParams.set('methodHash', id);
  return `/api/chain?${requestParams.toString()}`;
}

function buildRequestIdentity(
  id: string,
  project: string | undefined,
  uri: string | undefined,
  requestAttempt: number,
): string {
  return JSON.stringify([id, project ?? null, uri ?? null, requestAttempt]);
}

function createLoadingChainState(identity: string): ChainLoadState {
  return {
    identity,
    chainDoc: null,
    error: null,
    loading: true,
  };
}

function acquireChainRequest(requestIdentity: string, requestUrl: string): ChainRequestEntry {
  let entry = inFlightChainRequests.get(requestIdentity);
  if (!entry) {
    const controller = new AbortController();
    const promise = (async () => {
      const response = await fetch(requestUrl, { signal: controller.signal });
      return {
        response,
        payload: await response.json().catch(() => ({ success: false })),
      };
    })();
    const createdEntry: ChainRequestEntry = {
      controller,
      promise,
      subscribers: 0,
      abortScheduled: false,
    };
    inFlightChainRequests.set(requestIdentity, createdEntry);
    void promise.finally(() => {
      if (inFlightChainRequests.get(requestIdentity) === createdEntry) {
        inFlightChainRequests.delete(requestIdentity);
      }
    }).catch(() => undefined);
    entry = createdEntry;
  }
  entry.subscribers += 1;
  return entry;
}

function releaseChainRequest(requestIdentity: string, entry: ChainRequestEntry): void {
  entry.subscribers = Math.max(0, entry.subscribers - 1);
  if (entry.subscribers > 0 || entry.abortScheduled) return;

  entry.abortScheduled = true;
  queueMicrotask(() => {
    entry.abortScheduled = false;
    if (entry.subscribers > 0 || inFlightChainRequests.get(requestIdentity) !== entry) return;
    entry.controller.abort();
    inFlightChainRequests.delete(requestIdentity);
  });
}

export default function ChainDetailPage({ params }: PageProps) {
  const { id: rawId } = use(params);
  const id = decodeURIComponent(rawId);
  const router = useRouter();
  const pathname = usePathname();
  const searchParams = useSearchParams();
  const queryString = searchParams.toString();
  const project = searchParams.get('project') || undefined;
  const uri = searchParams.get('uri') || undefined;
  const urlState = useMemo(
    () => parseChainUrlState(new URLSearchParams(queryString)),
    [queryString],
  );
  const {
    loading: workbenchLoading,
    error: workbenchError,
    getPreference,
    setPreference,
  } = useWorkbenchData();
  const [requestAttempt, setRequestAttempt] = useState(0);
  const requestIdentity = buildRequestIdentity(id, project, uri, requestAttempt);
  const [chainLoadState, setChainLoadState] = useState<ChainLoadState>(() => (
    createLoadingChainState(requestIdentity)
  ));
  const [codeLogicProjection, setCodeLogicProjection] =
    useState<CodeLogicProjectionPayload | null>(null);
  const [currentHref, setCurrentHref] = useState(() => buildHref(pathname, queryString));
  const requestSequenceRef = useRef(0);
  const latestQueryStringRef = useRef(queryString);
  const stateMatchesCurrentRequest = chainLoadState.identity === requestIdentity;
  const loading = !stateMatchesCurrentRequest || chainLoadState.loading;
  const error = stateMatchesCurrentRequest ? chainLoadState.error : null;
  const chainDoc = stateMatchesCurrentRequest ? chainLoadState.chainDoc : null;

  useEffect(() => {
    if (typeof window === 'undefined') return;
    setCurrentHref(`${window.location.pathname}${window.location.search}`);
  }, [pathname, queryString]);

  useEffect(() => {
    latestQueryStringRef.current = queryString;
  }, [queryString]);

  useEffect(() => {
    const requestSequence = requestSequenceRef.current + 1;
    requestSequenceRef.current = requestSequence;
    const request = acquireChainRequest(
      requestIdentity,
      buildChainRequestUrl(id, project, uri),
    );
    let active = true;

    const fetchChain = async () => {
      setChainLoadState(createLoadingChainState(requestIdentity));
      try {
        const { response, payload } = await request.promise;
        if (!response.ok || !payload.success || !payload.chain) {
          throw new Error(payload.error || '调用链加载失败');
        }
        if (!active || request.controller.signal.aborted || requestSequence !== requestSequenceRef.current) return;
        setChainLoadState({
          identity: requestIdentity,
          chainDoc: payload.chain,
          error: null,
          loading: false,
        });
      } catch (fetchError) {
        if (!active || request.controller.signal.aborted || requestSequence !== requestSequenceRef.current) return;
        setChainLoadState({
          identity: requestIdentity,
          chainDoc: null,
          error: fetchError instanceof Error ? fetchError.message : '调用链加载失败',
          loading: false,
        });
      }
    };

    void fetchChain();
    return () => {
      active = false;
      releaseChainRequest(requestIdentity, request);
    };
  }, [id, project, requestAttempt, requestIdentity, uri]);

  // The code-logic projection is fetched once per page load; it never joins
  // the chain request identity, so view/URL switches cannot retrigger it.
  useEffect(() => {
    let active = true;
    const loadProjection = async () => {
      let response: Response | null = null;
      try {
        response = await fetch(
          `/api/code-logic?snapshot=${encodeURIComponent(DEMO_CODE_LOGIC_SNAPSHOT_ID)}`
        );
      } catch {
        response = null;
      }
      if (!active || !response || !response.ok) return;
      try {
        const payload: unknown = await response.json().catch(() => null);
        if (!active || payload === null || typeof payload !== 'object') return;
        setCodeLogicProjection(payload as CodeLogicProjectionPayload);
      } catch {
        // The code-logic stage is additive; chain views stay usable without it.
      }
    };
    void loadProjection();
    return () => {
      active = false;
    };
  }, []);

  const onUrlPatch = useCallback((patch: ChainUrlPatch) => {
    const next = updateChainSearchParams(
      new URLSearchParams(latestQueryStringRef.current),
      patch,
    );
    const nextQueryString = next.toString();
    latestQueryStringRef.current = nextQueryString;
    setCurrentHref(buildHref(pathname, nextQueryString));
    router.replace(buildHref(pathname, nextQueryString), { scroll: false });
  }, [pathname, router]);
  const persistPreference = useCallback((key: string, value: string) => {
    void setPreference(key, value).catch(() => {
      // The provider retains and exposes the persistence error without rolling back session state.
    });
  }, [setPreference]);

  const defaultView = preferredView(getPreference('ui.workbench.defaultChainView'));
  const defaultEvidence = preferredEvidence(getPreference('ui.workbench.evidenceCollapsed'));
  const initialKeyNodeTags = preferredKeyNodeTags(getPreference(KEY_NODE_TAGS_PREF_KEY));

  return (
    <AppLayout>
      <div className="h-full min-h-0">
        {loading ? <LoadingState label="正在加载调用链" /> : null}
        {error ? (
          <ErrorState
            title="链路加载失败"
            description={error}
            retryLabel="重试加载链路"
            onRetry={() => setRequestAttempt((attempt) => attempt + 1)}
          />
        ) : null}
        {workbenchError ? (
          <p role="status" className="m-3 text-xs text-[var(--risk)]">
            偏好保存失败：{workbenchError}
          </p>
        ) : null}
        {chainDoc && !loading && !error && !workbenchLoading ? (
          <ChainWorkspace
            chainId={id}
            document={chainDoc}
            project={project}
            uri={uri}
            urlState={urlState}
            defaultView={defaultView}
            defaultEvidence={defaultEvidence}
            initialKeyNodeTags={initialKeyNodeTags}
            currentHref={currentHref}
            onUrlPatch={onUrlPatch}
            onDefaultViewChange={(view) => persistPreference('ui.workbench.defaultChainView', view)}
            onDefaultEvidenceChange={(evidence) => persistPreference(
              'ui.workbench.evidenceCollapsed',
              String(evidence !== 'pinned'),
            )}
            onKeyNodeTagsChange={(tags) => persistPreference(KEY_NODE_TAGS_PREF_KEY, JSON.stringify(Array.from(tags)))}
            codeLogicProjection={codeLogicProjection}
          />
        ) : null}
      </div>
    </AppLayout>
  );
}
