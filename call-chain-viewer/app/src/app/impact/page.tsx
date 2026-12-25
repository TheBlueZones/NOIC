'use client';

import { Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useRouter, useSearchParams } from 'next/navigation';
import { AppLayout } from '@/components/AppLayout';
import { ImpactWorkspace } from '@/components/impact/ImpactWorkspace';
import { MethodSearch } from '@/components/MethodSearch';
import { ProjectSelector } from '@/components/ProjectSelector';
import { useWorkbenchData } from '@/components/workbench/WorkbenchDataProvider';
import { usePresets } from '@/hooks/usePresets';
import type { ImpactData } from '@/types/impact-workspace';

const DEFAULT_MAX_DEPTH = 15;
const MIN_MAX_DEPTH = 1;
const MAX_MAX_DEPTH = 30;

interface ImpactTarget {
  methodHash: string;
  project: string;
}

function normalizeMaxDepth(value: string | null) {
  if (value === null || value.trim() === '') return DEFAULT_MAX_DEPTH;
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return DEFAULT_MAX_DEPTH;
  return Math.min(MAX_MAX_DEPTH, Math.max(MIN_MAX_DEPTH, Math.round(parsed)));
}

function analysisKey(methodHash: string | null, project: string | null, maxDepth: number) {
  return `${methodHash ?? ''}\u0000${project ?? ''}\u0000${maxDepth}`;
}

function impactTarget(methodHash: string | null, project: string | null): ImpactTarget | null {
  if (!methodHash || !project) return null;
  return { methodHash, project };
}

function impactHref(searchParams: URLSearchParams, target: ImpactTarget | null, maxDepth: number) {
  const nextSearchParams = new URLSearchParams(searchParams.toString());
  if (target) {
    nextSearchParams.set('methodHash', target.methodHash);
    nextSearchParams.set('project', target.project);
  }
  nextSearchParams.set('maxDepth', String(maxDepth));
  return `/impact?${nextSearchParams.toString()}`;
}

function ImpactContent() {
  const router = useRouter();
  const searchParams = useSearchParams();
  const { projects } = useWorkbenchData();
  const methodHash = searchParams.get('methodHash');
  const project = searchParams.get('project');
  const urlMaxDepth = normalizeMaxDepth(searchParams.get('maxDepth'));
  const urlTarget = useMemo(() => impactTarget(methodHash, project), [methodHash, project]);
  const [maxDepth, setMaxDepth] = useState(urlMaxDepth);
  const [activeTarget, setActiveTarget] = useState<ImpactTarget | null>(urlTarget);
  const [loading, setLoading] = useState(false);
  const [data, setData] = useState<ImpactData | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [filterTypes, setFilterTypes] = useState<Set<'http' | 'dubbo' | 'job'>>(
    new Set(['http', 'dubbo', 'job']),
  );
  const fetchedAnalysisRef = useRef<string | null>(null);
  const requestSequenceRef = useRef(0);
  const requestAbortControllerRef = useRef<AbortController | null>(null);

  const presetState = usePresets({
    prefKey: 'impact',
    allProjectKeys: projects.map((item) => item.key),
    presetsKey: 'global.presets',
    allSelectionMode: 'explicit',
    selectionStorageFormat: 'json',
  });

  const selectedProjects = presetState.selectedProjects.size > 0
    ? presetState.selectedProjects
    : new Set(projects.map((item) => item.key));
  const isAllSelected = selectedProjects.size === projects.length && projects.length > 0;

  const fetchImpact = useCallback(async (params: URLSearchParams) => {
    const sequence = requestSequenceRef.current + 1;
    requestSequenceRef.current = sequence;
    requestAbortControllerRef.current?.abort();
    const abortController = new AbortController();
    requestAbortControllerRef.current = abortController;
    setLoading(true);
    setError(null);
    setData(null);
    try {
      const response = await fetch(`/api/impact?${params.toString()}`, { signal: abortController.signal });
      const result: ImpactData = await response.json();
      if (sequence !== requestSequenceRef.current) return;
      if (!response.ok || !result.success) {
        setError(result.error || '分析失败');
      } else {
        setData(result);
      }
    } catch (requestError) {
      if (sequence !== requestSequenceRef.current || abortController.signal.aborted) return;
      setError(requestError instanceof Error ? requestError.message : '请求失败');
    } finally {
      if (sequence === requestSequenceRef.current) {
        requestAbortControllerRef.current = null;
        setLoading(false);
      }
    }
  }, []);

  const invalidateImpact = useCallback(() => {
    requestSequenceRef.current += 1;
    requestAbortControllerRef.current?.abort();
    requestAbortControllerRef.current = null;
    fetchedAnalysisRef.current = null;
    setLoading(false);
    setError(null);
    setData(null);
  }, []);

  useEffect(() => () => {
    requestSequenceRef.current += 1;
    requestAbortControllerRef.current?.abort();
  }, []);

  useEffect(() => {
    setMaxDepth(urlMaxDepth);
    if (!urlTarget) {
      setActiveTarget(null);
      invalidateImpact();
      return;
    }

    setActiveTarget((current) => (
      current?.methodHash === urlTarget.methodHash && current.project === urlTarget.project
        ? current
        : urlTarget
    ));
    const key = analysisKey(urlTarget.methodHash, urlTarget.project, urlMaxDepth);
    if (fetchedAnalysisRef.current === key) return;
    fetchedAnalysisRef.current = key;
    void fetchImpact(new URLSearchParams({
      methodHash: urlTarget.methodHash,
      project: urlTarget.project,
      maxDepth: String(urlMaxDepth),
    }));
  }, [fetchImpact, invalidateImpact, methodHash, project, urlMaxDepth, urlTarget]);

  const requestFor = useCallback((target: ImpactTarget, nextDepth: number) => {
    setActiveTarget(target);
    fetchedAnalysisRef.current = analysisKey(target.methodHash, target.project, nextDepth);
    void fetchImpact(new URLSearchParams({
      methodHash: target.methodHash,
      project: target.project,
      maxDepth: String(nextDepth),
    }));
  }, [fetchImpact]);

  const handleMethodSelect = (method: { methodHash: string; project: string }) => {
    const target = { methodHash: method.methodHash, project: method.project };
    router.push(impactHref(searchParams, target, maxDepth), { scroll: false });
    requestFor(target, maxDepth);
  };

  const toggleFilterType = (type: 'http' | 'dubbo' | 'job') => {
    setFilterTypes((current) => {
      const next = new Set(current);
      if (next.has(type)) next.delete(type); else next.add(type);
      return next;
    });
  };

  const handleMaxDepthChange = (nextDepth: number) => {
    const normalizedDepth = normalizeMaxDepth(String(nextDepth));
    setMaxDepth(normalizedDepth);
    const target = activeTarget ?? urlTarget;
    router.replace(impactHref(searchParams, target, normalizedDepth), { scroll: false });
    if (target) requestFor(target, normalizedDepth);
  };

  const retryImpact = () => {
    const target = activeTarget ?? urlTarget;
    if (target) requestFor(target, maxDepth);
  };

  return (
    <ImpactWorkspace
      data={data}
      loading={loading}
      error={error}
      projectControls={(
        <ProjectSelector
          projects={projects}
          presets={presetState.presets}
          selectedProjects={selectedProjects}
          isAllSelected={isAllSelected}
          toggleProject={presetState.toggleProject}
          toggleAll={presetState.toggleAll}
          applyPreset={presetState.applyPreset}
          matchingPreset={presetState.matchingPreset}
        />
      )}
      methodSearch={<MethodSearch onSelect={handleMethodSelect} showActions={false} projectFilter={[...selectedProjects]} />}
      activeTypes={filterTypes}
      onToggleType={toggleFilterType}
      maxDepth={maxDepth}
      onMaxDepthChange={handleMaxDepthChange}
      onRetry={retryImpact}
    />
  );
}

export default function ImpactPage() {
  return (
    <AppLayout>
      <Suspense fallback={null}>
        <ImpactContent />
      </Suspense>
    </AppLayout>
  );
}
