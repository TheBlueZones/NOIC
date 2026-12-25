'use client';

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import { TablesSidebar } from '@/app/tables/TablesSidebar';
import { TableFlowView } from '@/app/tables/TableFlowView';
import { TableRelationsView } from '@/app/tables/TableRelationsView';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import {
  EvidenceInspector,
  type EvidenceInspectorTab,
} from '@/components/workbench/EvidenceInspector';
import { useWorkbenchData } from '@/components/workbench/WorkbenchDataProvider';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { EmptyState } from '@/components/ui/EmptyState';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';
import { Panel } from '@/components/ui/Panel';
import { usePresets } from '@/hooks/usePresets';
import type {
  BusinessColumn,
  BusinessTable,
  FlowData,
  RelationsData,
  SearchResult,
  TableRelation,
  TableWorkspaceTab,
} from '@/types/table-workspace';

export interface TablesWorkspaceProps {
  initialTable?: string | null;
}

type SaveStatus = 'idle' | 'saving' | 'success' | 'error';

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function responseError(payload: unknown, fallback: string) {
  return isRecord(payload) && typeof payload.error === 'string'
    ? payload.error
    : fallback;
}

async function readPayload(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch {
    return null;
  }
}

function responseWasSuccessful(response: Response, payload: unknown) {
  return response.ok && isRecord(payload) && payload.success === true;
}

function arrayValue<T>(payload: unknown, key: string): T[] {
  return isRecord(payload) && Array.isArray(payload[key])
    ? (payload[key] as T[])
    : [];
}

function selectionIdentity(table: BusinessTable | null) {
  return table ? `${table.project}\u0000${table.tableName}` : null;
}

function SaveStatusLabel({ status }: { status: SaveStatus }) {
  if (status === 'saving') return <span aria-live="polite">保存中...</span>;
  if (status === 'success') return <span aria-live="polite">保存成功</span>;
  if (status === 'error')
    return <span aria-live="polite">保存失败，请重试</span>;
  return null;
}

interface TextEditorProps {
  editLabel: string;
  inputLabel: string;
  saveLabel: string;
  value: string;
  placeholder: string;
  saving: boolean;
  onEditStart: () => void;
  onSave: (value: string) => Promise<boolean>;
}

function TextEditor({
  editLabel,
  inputLabel,
  saveLabel,
  value,
  placeholder,
  saving,
  onEditStart,
  onSave,
}: TextEditorProps) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);

  const startEditing = () => {
    onEditStart();
    setDraft(value);
    setEditing(true);
  };

  const save = async () => {
    const saved = await onSave(draft.trim());
    if (saved) setEditing(false);
  };

  if (!editing) {
    return (
      <button
        type="button"
        aria-label={editLabel}
        onClick={startEditing}
        className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-medium text-[var(--text)] hover:bg-[var(--accent-light)]"
      >
        {value || placeholder}
      </button>
    );
  }

  return (
    <div className="flex min-w-0 flex-wrap items-center gap-2">
      <input
        aria-label={inputLabel}
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        className="min-w-[12rem] flex-1 rounded-md border border-[var(--line)] bg-[var(--canvas)] px-2 py-1 text-sm text-[var(--text)]"
      />
      <button
        type="button"
        onClick={() => void save()}
        disabled={saving}
        className="rounded-md bg-[var(--accent)] px-2 py-1 text-xs font-semibold text-white disabled:cursor-not-allowed disabled:opacity-60"
      >
        {saveLabel}
      </button>
      <button
        type="button"
        aria-label={`取消${inputLabel}`}
        disabled={saving}
        onClick={() => {
          setDraft(value);
          setEditing(false);
        }}
        className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs text-[var(--text-muted)]"
      >
        取消
      </button>
    </div>
  );
}

function TableTabs({
  activeTab,
  disabled,
  flowCount,
  relationCount,
  onChange,
}: {
  activeTab: TableWorkspaceTab;
  disabled: boolean;
  flowCount: number | null;
  relationCount: number | null;
  onChange: (tab: TableWorkspaceTab) => void;
}) {
  const tabs: Array<{
    id: TableWorkspaceTab;
    label: string;
    count: number | null;
  }> = [
    { id: 'columns', label: '字段信息', count: null },
    { id: 'flow', label: '数据流向', count: flowCount },
    { id: 'relations', label: '关联表', count: relationCount },
  ];

  return (
    <div
      role="tablist"
      aria-label="表分析视图"
      className="flex flex-wrap gap-1"
    >
      {tabs.map((tab) => {
        const selected = activeTab === tab.id;
        return (
          <button
            key={tab.id}
            id={`table-workspace-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={selected}
            aria-controls={`table-workspace-panel-${tab.id}`}
            disabled={disabled}
            tabIndex={selected ? 0 : -1}
            onClick={() => onChange(tab.id)}
            className={`rounded-md px-2 py-1 text-xs font-semibold disabled:cursor-not-allowed disabled:opacity-50 ${
              selected
                ? 'bg-[var(--accent-light)] text-[var(--accent-hover)]'
                : 'text-[var(--text-muted)] hover:bg-[var(--panel-raised)]'
            }`}
          >
            {tab.label}
            {tab.count !== null && tab.count > 0 ? ` (${tab.count})` : ''}
          </button>
        );
      })}
    </div>
  );
}

function TableInspectorContent({
  table,
  relation,
}: {
  table: BusinessTable | null;
  relation: TableRelation | null;
}) {
  if (!table) {
    return (
      <p className="text-sm text-[var(--text-muted)]">
        选择一张表后查看可追溯证据。
      </p>
    );
  }

  return (
    <ul aria-label="表证据" className="space-y-3 text-sm">
      <li>
        <span className="text-[var(--text-muted)]">表：</span>
        {table.tableName}
      </li>
      <li>
        <span className="text-[var(--text-muted)]">项目：</span>
        {table.project}
      </li>
      <li>
        <span className="text-[var(--text-muted)]">实体：</span>
        {table.entityClass || '当前数据未提供实体类'}
      </li>
      <li>
        <span className="text-[var(--text-muted)]">Mapper：</span>
        {table.mapperClass || '当前数据未提供 Mapper'}
      </li>
      <li>
        <span className="text-[var(--text-muted)]">关联：</span>
        {relation
          ? `${relation.relatedTable} · ${relation.detail}`
          : '当前未选择关联表'}
      </li>
      <li className="text-[var(--text-muted)]">当前数据未提供 SQL 文本</li>
    </ul>
  );
}

function TableInspectorDetails({
  table,
  relation,
}: {
  table: BusinessTable | null;
  relation: TableRelation | null;
}) {
  if (!table)
    return <p className="text-sm text-[var(--text-muted)]">暂无表详情。</p>;
  return (
    <dl className="space-y-3 text-sm">
      <div>
        <dt className="text-xs text-[var(--text-muted)]">表说明</dt>
        <dd>{table.description || '未填写'}</dd>
      </div>
      <div>
        <dt className="text-xs text-[var(--text-muted)]">Entity</dt>
        <dd>{table.entityClass || '未提供'}</dd>
      </div>
      <div>
        <dt className="text-xs text-[var(--text-muted)]">Mapper</dt>
        <dd>{table.mapperClass || '未提供'}</dd>
      </div>
      <div>
        <dt className="text-xs text-[var(--text-muted)]">选中关联</dt>
        <dd>{relation?.relatedTable || '未选择'}</dd>
      </div>
    </dl>
  );
}

export function TablesWorkspace({ initialTable = null }: TablesWorkspaceProps) {
  const { projects } = useWorkbenchData();
  const [tables, setTables] = useState<BusinessTable[]>([]);
  const [selectedTable, setSelectedTable] = useState<BusinessTable | null>(
    null
  );
  const [columns, setColumns] = useState<BusinessColumn[]>([]);
  const [tableListLoading, setTableListLoading] = useState(false);
  const [tableListError, setTableListError] = useState<string | null>(null);
  const [columnsLoading, setColumnsLoading] = useState(false);
  const [columnsError, setColumnsError] = useState<string | null>(null);
  const [activeTab, setActiveTab] = useState<TableWorkspaceTab>('columns');
  const [flowData, setFlowData] = useState<FlowData | null>(null);
  const [flowLoading, setFlowLoading] = useState(false);
  const [flowError, setFlowError] = useState<string | null>(null);
  const [relationsData, setRelationsData] = useState<RelationsData | null>(
    null
  );
  const [relationsLoading, setRelationsLoading] = useState(false);
  const [relationsError, setRelationsError] = useState<string | null>(null);
  const [selectedRelation, setSelectedRelation] =
    useState<TableRelation | null>(null);
  const [tableSearch, setTableSearch] = useState('');
  const [searchResult, setSearchResult] = useState<SearchResult | null>(null);
  const [searchLoading, setSearchLoading] = useState(false);
  const [saveStatus, setSaveStatus] = useState<SaveStatus>('idle');
  const [inspectorTab, setInspectorTab] =
    useState<EvidenceInspectorTab>('evidence');
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const [columnsReload, setColumnsReload] = useState(0);
  const [flowReload, setFlowReload] = useState(0);
  const [relationsReload, setRelationsReload] = useState(0);
  const [tablesReload, setTablesReload] = useState(0);
  const searchTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const searchSequenceRef = useRef(0);
  const selectedTableIdentityRef = useRef<string | null>(null);
  const saveSequenceRef = useRef(0);
  const latestSaveVersionRef = useRef(new Map<string, number>());
  const saveQueuesRef = useRef(new Map<string, Promise<void>>());

  const clearTableSearch = useCallback(() => {
    searchSequenceRef.current += 1;
    if (searchTimerRef.current) {
      clearTimeout(searchTimerRef.current);
      searchTimerRef.current = null;
    }
    setTableSearch('');
    setSearchResult(null);
    setSearchLoading(false);
  }, []);

  const presetState = usePresets({
    prefKey: 'tables',
    allProjectKeys: projects.map((project) => project.key),
    presetsKey: 'global.presets',
    allSelectionMode: 'explicit',
    selectionStorageFormat: 'json',
    onChange: clearTableSearch,
  });
  const selectedProjects = presetState.selectedProjects;
  const selectedProjectsKey = useMemo(
    () => [...selectedProjects].join(','),
    [selectedProjects]
  );
  const selectedTableName = selectedTable?.tableName ?? null;
  const selectedTableProject = selectedTable?.project ?? null;
  const selectedTableIdentity = selectionIdentity(selectedTable);

  const selectTable = useCallback((table: BusinessTable | null) => {
    selectedTableIdentityRef.current = selectionIdentity(table);
    setSaveStatus('idle');
    setSelectedTable(table);
  }, []);

  useEffect(() => {
    selectedTableIdentityRef.current = selectedTableIdentity;
    setSaveStatus('idle');
  }, [selectedTableIdentity]);

  useEffect(
    () => () => {
      if (searchTimerRef.current) clearTimeout(searchTimerRef.current);
    },
    []
  );

  useEffect(() => {
    if (!presetState.selectionHydrated) return;
    if (!selectedProjectsKey) {
      setTables([]);
      setSelectedTable(null);
      setTableListError(null);
      setTableListLoading(false);
      return;
    }

    let cancelled = false;
    const loadTables = async () => {
      setTableListLoading(true);
      setTableListError(null);
      try {
        const response = await fetch(
          `/api/tables?projects=${selectedProjectsKey}`
        );
        const payload = await readPayload(response);
        if (!response.ok)
          throw new Error(responseError(payload, '加载业务表失败'));
        const nextTables = arrayValue<BusinessTable>(payload, 'tables');
        if (cancelled) return;
        setTables(nextTables);
        setSelectedTable((current) => {
          const urlMatch = initialTable
            ? nextTables.find((table) => table.tableName === initialTable)
            : null;
          if (urlMatch) return urlMatch;
          if (!current) return null;
          return (
            nextTables.find(
              (table) => selectionIdentity(table) === selectionIdentity(current)
            ) ?? null
          );
        });
      } catch (error) {
        if (!cancelled)
          setTableListError(
            error instanceof Error ? error.message : '加载业务表失败'
          );
      } finally {
        if (!cancelled) setTableListLoading(false);
      }
    };
    void loadTables();
    return () => {
      cancelled = true;
    };
  }, [
    initialTable,
    presetState.selectionHydrated,
    selectedProjectsKey,
    tablesReload,
  ]);

  useEffect(() => {
    setColumns([]);
    setFlowData(null);
    setRelationsData(null);
    setSelectedRelation(null);
    setActiveTab('columns');
    if (!selectedTableName || !selectedTableProject) {
      setColumnsLoading(false);
      setColumnsError(null);
      return;
    }

    let cancelled = false;
    const loadColumns = async () => {
      setColumnsLoading(true);
      setColumnsError(null);
      try {
        const response = await fetch(
          `/api/tables/${encodeURIComponent(selectedTableName)}?project=${selectedTableProject}`
        );
        const payload = await readPayload(response);
        if (!response.ok)
          throw new Error(responseError(payload, '加载表字段失败'));
        if (!cancelled)
          setColumns(arrayValue<BusinessColumn>(payload, 'columns'));
      } catch (error) {
        if (!cancelled)
          setColumnsError(
            error instanceof Error ? error.message : '加载表字段失败'
          );
      } finally {
        if (!cancelled) setColumnsLoading(false);
      }
    };
    void loadColumns();
    return () => {
      cancelled = true;
    };
  }, [
    columnsReload,
    selectedTableIdentity,
    selectedTableName,
    selectedTableProject,
  ]);

  useEffect(() => {
    if (
      activeTab !== 'flow' ||
      !selectedTableName ||
      !selectedTableProject ||
      flowData
    )
      return;
    let cancelled = false;
    const loadFlow = async () => {
      setFlowLoading(true);
      setFlowError(null);
      try {
        const response = await fetch(
          `/api/tables/${encodeURIComponent(selectedTableName)}/flow?project=${selectedTableProject}`
        );
        const payload = await readPayload(response);
        if (!response.ok || !isRecord(payload))
          throw new Error(responseError(payload, '加载数据流向失败'));
        if (!cancelled) setFlowData(payload as unknown as FlowData);
      } catch (error) {
        if (!cancelled)
          setFlowError(
            error instanceof Error ? error.message : '加载数据流向失败'
          );
      } finally {
        if (!cancelled) setFlowLoading(false);
      }
    };
    void loadFlow();
    return () => {
      cancelled = true;
    };
  }, [
    activeTab,
    flowData,
    flowReload,
    selectedTableName,
    selectedTableProject,
  ]);

  useEffect(() => {
    if (
      activeTab !== 'relations' ||
      !selectedTableName ||
      !selectedTableProject ||
      relationsData
    )
      return;
    let cancelled = false;
    const loadRelations = async () => {
      setRelationsLoading(true);
      setRelationsError(null);
      try {
        const response = await fetch(
          `/api/tables/${encodeURIComponent(selectedTableName)}/relations?project=${selectedTableProject}`
        );
        const payload = await readPayload(response);
        if (!response.ok || !isRecord(payload))
          throw new Error(responseError(payload, '加载关联表失败'));
        if (!cancelled) setRelationsData(payload as unknown as RelationsData);
      } catch (error) {
        if (!cancelled)
          setRelationsError(
            error instanceof Error ? error.message : '加载关联表失败'
          );
      } finally {
        if (!cancelled) setRelationsLoading(false);
      }
    };
    void loadRelations();
    return () => {
      cancelled = true;
    };
  }, [
    activeTab,
    relationsData,
    relationsReload,
    selectedTableName,
    selectedTableProject,
  ]);

  const handleSearchChange = useCallback(
    (value: string) => {
      setTableSearch(value);
      searchSequenceRef.current += 1;
      const sequence = searchSequenceRef.current;
      if (searchTimerRef.current) {
        clearTimeout(searchTimerRef.current);
        searchTimerRef.current = null;
      }
      if (value.trim().length < 2 || !selectedProjectsKey) {
        setSearchResult(null);
        setSearchLoading(false);
        return;
      }

      setSearchLoading(true);
      searchTimerRef.current = setTimeout(() => {
        void fetch(
          `/api/tables/search?q=${encodeURIComponent(value.trim())}&projects=${selectedProjectsKey}`
        )
          .then(readPayload)
          .then((payload) => {
            if (sequence !== searchSequenceRef.current) return;
            setSearchResult({
              tableMatches: arrayValue<BusinessTable>(payload, 'tableMatches'),
              columnMatches: arrayValue<SearchResult['columnMatches'][number]>(
                payload,
                'columnMatches'
              ),
            });
            setSearchLoading(false);
          })
          .catch(() => {
            if (sequence !== searchSequenceRef.current) return;
            setSearchResult(null);
            setSearchLoading(false);
          });
      }, 300);
    },
    [selectedProjectsKey]
  );

  const saveTableUpdate = useCallback(
    async (body: Record<string, unknown>) => {
      if (!selectedTable) return null;
      const targetTable = selectedTable;
      const targetIdentity = selectionIdentity(targetTable)!;
      saveSequenceRef.current += 1;
      const version = saveSequenceRef.current;
      latestSaveVersionRef.current.set(targetIdentity, version);
      setSaveStatus('saving');

      const previous =
        saveQueuesRef.current.get(targetIdentity) ?? Promise.resolve();
      const request = previous.then(async () => {
        const response = await fetch(
          `/api/tables/${encodeURIComponent(targetTable.tableName)}`,
          {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ project: targetTable.project, ...body }),
          }
        );
        const payload = await readPayload(response);
        if (!responseWasSuccessful(response, payload)) {
          throw new Error(responseError(payload, '保存失败，请重试'));
        }
        return targetTable;
      });
      const tail = request.then(
        () => undefined,
        () => undefined
      );
      saveQueuesRef.current.set(targetIdentity, tail);

      try {
        const savedTable = await request;
        if (
          latestSaveVersionRef.current.get(targetIdentity) === version &&
          selectedTableIdentityRef.current === targetIdentity
        ) {
          setSaveStatus('success');
        }
        return savedTable;
      } catch {
        if (
          latestSaveVersionRef.current.get(targetIdentity) === version &&
          selectedTableIdentityRef.current === targetIdentity
        ) {
          setSaveStatus('error');
        }
        return null;
      } finally {
        if (saveQueuesRef.current.get(targetIdentity) === tail) {
          saveQueuesRef.current.delete(targetIdentity);
        }
      }
    },
    [selectedTable]
  );

  const saveDescription = useCallback(
    async (description: string) => {
      const targetTable = await saveTableUpdate({ description });
      if (!targetTable) return false;
      const updated = { ...targetTable, description: description || null };
      setSelectedTable((current) =>
        selectionIdentity(current) === selectionIdentity(targetTable)
          ? updated
          : current
      );
      setTables((current) =>
        current.map((table) =>
          selectionIdentity(table) === selectionIdentity(updated)
            ? updated
            : table
        )
      );
      return true;
    },
    [saveTableUpdate]
  );

  const saveColumnComment = useCallback(
    async (name: string, comment: string) => {
      const targetTable = await saveTableUpdate({
        columns: [{ name, comment }],
      });
      if (!targetTable) return false;
      if (
        selectedTableIdentityRef.current === selectionIdentity(targetTable)
      ) {
        setColumns((current) =>
          current.map((column) =>
            column.name === name ? { ...column, comment } : column
          )
        );
      }
      return true;
    },
    [saveTableUpdate]
  );

  const filteredTables = useMemo(
    () =>
      tables.filter(
        (table) =>
          table.tableName.toLowerCase().includes(tableSearch.toLowerCase()) ||
          (table.description || '')
            .toLowerCase()
            .includes(tableSearch.toLowerCase())
      ),
    [tableSearch, tables]
  );

  const selectRelatedTable = useCallback(
    (tableName: string) => {
      const target = tables.find(
        (table) => table.tableName.toLowerCase() === tableName.toLowerCase()
      );
      if (target) selectTable(target);
    },
    [selectTable, tables]
  );

  const context = (
    <ContextSidebar
      title="调查上下文"
      description="限定项目范围、查找业务表和字段"
    >
      <TablesSidebar
        projects={projects}
        presetState={presetState}
        selectedProjects={selectedProjects}
        isAllSelected={presetState.isAllSelected}
        tableSearch={tableSearch}
        searchResult={searchResult}
        searchLoading={searchLoading}
        filteredTables={filteredTables}
        tables={tables}
        selectedTable={selectedTable}
        loading={tableListLoading}
        onSearchChange={handleSearchChange}
        onSelectTable={selectTable}
      />
    </ContextSidebar>
  );

  const header = (
    <WorkspaceHeader
      eyebrow="TABLE ANALYSIS"
      title={selectedTable?.tableName || '表分析'}
      description={
        selectedTable
          ? `${selectedTable.project} · ${selectedTable.description || '未填写表说明'}`
          : '选择业务表后查看字段、流向和关联关系'
      }
      metadata={
        <>
          {selectedTable ? <span>项目：{selectedTable.project}</span> : null}
          {selectedTable?.entityClass ? (
            <span>Entity：{selectedTable.entityClass}</span>
          ) : null}
          {selectedTable?.mapperClass ? (
            <span>Mapper：{selectedTable.mapperClass}</span>
          ) : null}
          <SaveStatusLabel status={saveStatus} />
          <TableTabs
            activeTab={activeTab}
            disabled={!selectedTable}
            flowCount={flowData?.stats.totalEntries ?? null}
            relationCount={relationsData?.stats.total ?? null}
            onChange={setActiveTab}
          />
        </>
      }
      actions={
        selectedTable ? (
          <TextEditor
            key={`description:${selectedTableIdentity}`}
            editLabel="编辑表说明"
            inputLabel="表说明"
            saveLabel="保存表说明"
            value={selectedTable.description || ''}
            placeholder="添加表说明"
            saving={saveStatus === 'saving'}
            onEditStart={() => setSaveStatus('idle')}
            onSave={saveDescription}
          />
        ) : undefined
      }
    />
  );

  const inspector = (
    <EvidenceInspector
      title="表证据"
      subtitle={
        selectedTable
          ? `${selectedTable.tableName} · ${selectedTable.project}`
          : '选择一张表以查看证据'
      }
      activeTab={inspectorTab}
      collapsed={inspectorCollapsed}
      onTabChange={setInspectorTab}
      onCollapsedChange={setInspectorCollapsed}
      evidence={
        <TableInspectorContent
          table={selectedTable}
          relation={selectedRelation}
        />
      }
      details={
        <TableInspectorDetails
          table={selectedTable}
          relation={selectedRelation}
        />
      }
      summary={
        <p className="text-sm text-[var(--text-muted)]">
          表分析当前不提供 AI 摘要。
        </p>
      }
    />
  );

  let mainContent: ReactNode;
  if (!selectedTable) {
    mainContent = tableListLoading ? (
      <Panel className="m-4">
        <LoadingState label="正在加载业务表" />
      </Panel>
    ) : tableListError ? (
      <Panel className="m-4">
        <ErrorState
          title="业务表加载失败"
          description={tableListError}
          retryLabel="重试加载业务表"
          onRetry={() => setTablesReload((value) => value + 1)}
        />
      </Panel>
    ) : (
      <EmptyState
        title="选择一张业务表"
        description="从左侧列表或搜索结果中选择业务表，开始调查字段、流向和关联关系。"
      />
    );
  } else if (activeTab === 'columns') {
    mainContent = columnsLoading ? (
      <Panel className="m-4">
        <LoadingState label="正在加载字段信息" />
      </Panel>
    ) : columnsError ? (
      <Panel className="m-4">
        <ErrorState
          title="字段信息加载失败"
          description={columnsError}
          retryLabel="重试加载字段"
          onRetry={() => setColumnsReload((value) => value + 1)}
        />
      </Panel>
    ) : columns.length === 0 ? (
      <EmptyState
        title="暂无字段信息"
        description="当前表没有可显示的字段信息。"
      />
    ) : (
      <Panel className="m-4 overflow-hidden">
        <table
          className="w-full text-left text-sm"
          aria-label={`${selectedTable.tableName} 字段信息`}
        >
          <thead className="border-b border-[var(--line)] bg-[var(--panel-raised)] text-xs text-[var(--text-muted)]">
            <tr>
              <th className="px-3 py-2">#</th>
              <th className="px-3 py-2">字段名</th>
              <th className="px-3 py-2">说明</th>
            </tr>
          </thead>
          <tbody>
            {columns.map((column, index) => (
              <tr
                key={column.name}
                className="border-b border-[var(--line)] last:border-b-0"
              >
                <td className="px-3 py-3 text-xs text-[var(--text-muted)]">
                  {index + 1}
                </td>
                <td className="px-3 py-3 font-mono text-sm font-semibold">
                  {column.name}
                </td>
                <td className="px-3 py-3">
                  <TextEditor
                    editLabel={`编辑字段 ${column.name}`}
                    inputLabel={`字段 ${column.name} 说明`}
                    saveLabel={`保存字段 ${column.name}`}
                    value={column.comment}
                    placeholder="添加字段说明"
                    saving={saveStatus === 'saving'}
                    onEditStart={() => setSaveStatus('idle')}
                    onSave={(comment) =>
                      saveColumnComment(column.name, comment)
                    }
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>
    );
  } else if (activeTab === 'flow') {
    mainContent =
      flowLoading || (!flowData && !flowError) ? (
        <Panel className="m-4">
          <LoadingState label="正在加载数据流向" />
        </Panel>
      ) : flowError ? (
        <Panel className="m-4">
          <ErrorState
            title="数据流向加载失败"
            description={flowError}
            retryLabel="重试加载数据流向"
            onRetry={() => setFlowReload((value) => value + 1)}
          />
        </Panel>
      ) : (
        <div className="p-4">
          <TableFlowView
            data={flowData}
            loading={false}
            tableName={selectedTable.tableName}
          />
        </div>
      );
  } else {
    mainContent =
      relationsLoading || (!relationsData && !relationsError) ? (
        <Panel className="m-4">
          <LoadingState label="正在加载关联表" />
        </Panel>
      ) : relationsError ? (
        <Panel className="m-4">
          <ErrorState
            title="关联表加载失败"
            description={relationsError}
            retryLabel="重试加载关联表"
            onRetry={() => setRelationsReload((value) => value + 1)}
          />
        </Panel>
      ) : (
        <div className="h-full min-h-[28rem]">
          <TableRelationsView
            data={relationsData}
            loading={false}
            tableName={selectedTable.tableName}
            onNavigateTable={selectRelatedTable}
            onSelectRelation={setSelectedRelation}
          />
        </div>
      );
  }

  return (
    <WorkbenchShell
      mainLabel="表分析主工作区"
      context={context}
      header={header}
      inspector={inspector}
      inspectorCollapsed={inspectorCollapsed}
      onInspectorCollapsedChange={setInspectorCollapsed}
    >
      <div
        id={`table-workspace-panel-${activeTab}`}
        role="tabpanel"
        aria-labelledby={`table-workspace-tab-${activeTab}`}
        className="h-full min-h-full"
      >
        {mainContent}
      </div>
    </WorkbenchShell>
  );
}
