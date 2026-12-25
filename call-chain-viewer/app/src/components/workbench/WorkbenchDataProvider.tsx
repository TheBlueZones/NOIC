'use client';

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';

export interface WorkbenchProject {
  key: string;
  label: string;
}

export interface WorkbenchStats {
  controllers: number;
  methods: number;
  calls: number;
}

export interface WorkbenchPreset {
  id: string;
  name: string;
  projects: string[];
}

export interface WorkbenchDataValue {
  projects: WorkbenchProject[];
  stats: WorkbenchStats | null;
  presets: WorkbenchPreset[];
  loading: boolean;
  error: string | null;
  getPreference: (key: string) => string | null;
  setPreference: (key: string, value: string) => Promise<void>;
  savePresets: (presets: WorkbenchPreset[]) => Promise<void>;
  refresh: () => Promise<void>;
}

const WORKBENCH_PREFERENCE_KEYS = [
  'global.presets',
  'ui.theme',
  'ui.workbench.defaultChainView',
  'ui.workbench.contextCollapsed',
  'ui.workbench.evidenceCollapsed',
  'call-chain.keyNodeTags',
] as const;

type PreferenceCache = Record<string, string | null>;

const WorkbenchDataContext = createContext<WorkbenchDataValue | null>(null);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function errorMessage(payload: unknown, fallback: string) {
  return isRecord(payload) && typeof payload.error === 'string' ? payload.error : fallback;
}

async function readSuccessfulJson(response: Response, fallback: string) {
  const payload: unknown = await response.json();
  if (!response.ok || !isRecord(payload) || payload.success !== true) {
    throw new Error(errorMessage(payload, fallback));
  }
  return payload;
}

function parseProjects(value: unknown): WorkbenchProject[] {
  if (!Array.isArray(value)) throw new Error('Projects payload is malformed');
  return value.filter((project): project is WorkbenchProject => (
    isRecord(project)
    && typeof project.key === 'string'
    && typeof project.label === 'string'
  ));
}

function parseStats(value: unknown): WorkbenchStats {
  if (
    !isRecord(value)
    || typeof value.controllers !== 'number'
    || typeof value.methods !== 'number'
    || typeof value.calls !== 'number'
  ) {
    throw new Error('Statistics payload is malformed');
  }
  return {
    controllers: value.controllers,
    methods: value.methods,
    calls: value.calls,
  };
}

function parsePresets(raw: string | null): WorkbenchPreset[] {
  if (raw === null) return [];
  try {
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return [];
    return value.filter((preset): preset is WorkbenchPreset => (
      isRecord(preset)
      && typeof preset.id === 'string'
      && typeof preset.name === 'string'
      && Array.isArray(preset.projects)
      && preset.projects.every((project) => typeof project === 'string')
    ));
  } catch {
    return [];
  }
}

function isAbortError(error: unknown) {
  return error instanceof DOMException && error.name === 'AbortError';
}

export function WorkbenchDataProvider({ children }: { children: ReactNode }) {
  const [projects, setProjects] = useState<WorkbenchProject[]>([]);
  const [stats, setStats] = useState<WorkbenchStats | null>(null);
  const [preferences, setPreferences] = useState<PreferenceCache>({});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const preferencesRef = useRef<PreferenceCache>({});
  const persistedPreferencesRef = useRef<PreferenceCache>({});
  const preferenceWriteVersionsRef = useRef<Record<string, number>>({});
  const preferencePersistVersionsRef = useRef<Record<string, number>>({});
  const preferenceWriteQueuesRef = useRef<Record<string, Promise<void>>>({});
  const sequenceRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);

  const replacePreferences = useCallback((next: PreferenceCache) => {
    preferencesRef.current = next;
    setPreferences(next);
  }, []);

  const refresh = useCallback(async () => {
    const sequence = sequenceRef.current + 1;
    sequenceRef.current = sequence;
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const writeVersionsAtStart = { ...preferenceWriteVersionsRef.current };
    const persistVersionsAtStart = { ...preferencePersistVersionsRef.current };
    setLoading(true);

    const methodsRequest = (async () => {
      try {
        const response = await fetch('/api/methods', { signal: controller.signal });
        const payload = await readSuccessfulJson(response, 'Failed to load projects and statistics');
        return { projects: parseProjects(payload.projects), stats: parseStats(payload.stats), error: null };
      } catch (requestError) {
        return {
          projects: null,
          stats: null,
          error: isAbortError(requestError)
            ? null
            : requestError instanceof Error ? requestError.message : 'Failed to load projects and statistics',
        };
      }
    })();

    const preferenceRequests = WORKBENCH_PREFERENCE_KEYS.map(async (key) => {
      try {
        const response = await fetch(`/api/preferences?key=${encodeURIComponent(key)}`, {
          signal: controller.signal,
        });
        const payload = await readSuccessfulJson(response, `Failed to load preference ${key}`);
        if (payload.value !== null && payload.value !== undefined && typeof payload.value !== 'string') {
          throw new Error(`Preference ${key} is malformed`);
        }
        return { key, value: typeof payload.value === 'string' ? payload.value : null, error: null };
      } catch (requestError) {
        return {
          key,
          value: null,
          error: isAbortError(requestError)
            ? null
            : requestError instanceof Error ? requestError.message : `Failed to load preference ${key}`,
        };
      }
    });

    const [methodsResult, ...preferenceResults] = await Promise.all([
      methodsRequest,
      ...preferenceRequests,
    ]);
    if (sequence !== sequenceRef.current || controller.signal.aborted) return;

    if (methodsResult.projects && methodsResult.stats) {
      setProjects(methodsResult.projects);
      setStats(methodsResult.stats);
    }
    const nextPreferences = { ...preferencesRef.current };
    const nextPersistedPreferences = { ...persistedPreferencesRef.current };
    for (const { key, value, error: preferenceError } of preferenceResults) {
      const startVersion = writeVersionsAtStart[key] ?? 0;
      const currentVersion = preferenceWriteVersionsRef.current[key] ?? 0;
      const startPersistVersion = persistVersionsAtStart[key] ?? 0;
      const currentPersistVersion = preferencePersistVersionsRef.current[key] ?? 0;
      if (
        startVersion === currentVersion
        && startPersistVersion === currentPersistVersion
        && preferenceError === null
      ) {
        nextPreferences[key] = value;
        nextPersistedPreferences[key] = value;
      }
    }
    persistedPreferencesRef.current = nextPersistedPreferences;
    replacePreferences(nextPreferences);
    const errors = [methodsResult.error, ...preferenceResults.map((result) => result.error)].filter(Boolean);
    setError(errors.length > 0 ? errors.join('; ') : null);
    setLoading(false);
  }, [replacePreferences]);

  useEffect(() => {
    void refresh();
    return () => {
      sequenceRef.current += 1;
      abortRef.current?.abort();
    };
  }, [refresh]);

  const getPreference = useCallback((key: string) => preferencesRef.current[key] ?? null, []);

  const setPreference = useCallback((key: string, value: string): Promise<void> => {
    const writeVersion = (preferenceWriteVersionsRef.current[key] ?? 0) + 1;
    preferenceWriteVersionsRef.current[key] = writeVersion;
    const executeWrite = async () => {
      try {
        const response = await fetch('/api/preferences', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ key, value }),
        });
        await readSuccessfulJson(response, `Failed to save preference ${key}`);
        preferencePersistVersionsRef.current[key] = (
          preferencePersistVersionsRef.current[key] ?? 0
        ) + 1;
        persistedPreferencesRef.current = {
          ...persistedPreferencesRef.current,
          [key]: value,
        };
        if (preferenceWriteVersionsRef.current[key] === writeVersion) {
          replacePreferences({ ...preferencesRef.current, [key]: value });
        }
      } catch (saveError) {
        const normalizedError = saveError instanceof Error
          ? saveError
          : new Error(`Failed to save preference ${key}`);
        if (preferenceWriteVersionsRef.current[key] === writeVersion) {
          setError(normalizedError.message);
          if (Object.hasOwn(persistedPreferencesRef.current, key)) {
            replacePreferences({
              ...preferencesRef.current,
              [key]: persistedPreferencesRef.current[key],
            });
          }
        }
        throw normalizedError;
      }
    };
    const previousWrite = preferenceWriteQueuesRef.current[key];
    const currentWrite = previousWrite
      ? previousWrite.catch(() => undefined).then(executeWrite)
      : executeWrite();
    preferenceWriteQueuesRef.current[key] = currentWrite;
    void currentWrite.then(
      () => {
        if (preferenceWriteQueuesRef.current[key] === currentWrite) {
          delete preferenceWriteQueuesRef.current[key];
        }
      },
      () => {
        if (preferenceWriteQueuesRef.current[key] === currentWrite) {
          delete preferenceWriteQueuesRef.current[key];
        }
      },
    );
    return currentWrite;
  }, [replacePreferences]);

  const savePresets = useCallback(async (nextPresets: WorkbenchPreset[]) => {
    await setPreference('global.presets', JSON.stringify(nextPresets));
  }, [setPreference]);

  const presets = useMemo(
    () => parsePresets(preferences['global.presets'] ?? null),
    [preferences],
  );

  const value = useMemo<WorkbenchDataValue>(() => ({
    projects,
    stats,
    presets,
    loading,
    error,
    getPreference,
    setPreference,
    savePresets,
    refresh,
  }), [error, getPreference, loading, presets, projects, refresh, savePresets, setPreference, stats]);

  return <WorkbenchDataContext.Provider value={value}>{children}</WorkbenchDataContext.Provider>;
}

export function useWorkbenchData(): WorkbenchDataValue {
  const value = useContext(WorkbenchDataContext);
  if (!value) throw new Error('useWorkbenchData must be used within WorkbenchDataProvider');
  return value;
}
