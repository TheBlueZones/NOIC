'use client';

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { generateIDEUrlFromFile, type IDEType } from '@/components/CodeLink';
import { ErrorBoundary } from '@/components/ErrorBoundary';
import { MermaidRenderer } from '@/components/MermaidRenderer';
import type { EvidenceInspectorTab } from '@/components/workbench/EvidenceInspector';
import { patchEntry, patchNodeByInstanceId } from '@/lib/chain-model';
import { useCopyToClipboard } from './chain-copy';
import type {
  ChainInstance,
  EvidenceSource,
  EvidenceState,
  NormalizedChain,
} from '@/types/chain-workspace';
import type { CallChainDoc } from '@/types/dsl';

export interface ChainEvidenceContentProps {
  tab: EvidenceInspectorTab;
  instance: ChainInstance | null;
  model: NormalizedChain;
  ide: IDEType;
  summary?: string;
  summaryPending: boolean;
  summaryError: string | null;
  onGenerateSummary: () => void;
  document: CallChainDoc;
  onDocumentChange: (document: CallChainDoc) => void;
  isMethodFavorited: (methodHash: string) => boolean;
  methodFavoriteReady?: boolean;
  isMethodFavoritePending?: (methodHash: string) => boolean;
  onToggleMethodFavorite: (instance: ChainInstance) => void;
}

const SOURCE_LABELS: Record<EvidenceSource, string> = {
  response: '响应',
  route_context: '路由上下文',
  type_parser: '类型解析',
  summary: '摘要',
};

function EvidenceRow<T>({
  label,
  state,
  children,
}: {
  label: string;
  state: EvidenceState<T>;
  children: (value: T) => ReactNode;
}) {
  if (state.status === 'not_applicable') return null;

  return (
    <div
      role="listitem"
      className="grid gap-1 border-b border-[var(--line)] py-3 last:border-b-0"
    >
      <dt className="text-xs font-semibold text-[var(--text-muted)]">
        {label}
      </dt>
      <dd className="m-0 break-words text-sm text-[var(--text)]">
        {state.status === 'available' ? (
          <>
            <div className="grid gap-1">{children(state.value)}</div>
            <span className="mt-1 block text-xs text-[var(--evidence)]">
              来源：{SOURCE_LABELS[state.source]}
            </span>
          </>
        ) : (
          <span className="text-[var(--risk)]">{state.reason}</span>
        )}
      </dd>
    </div>
  );
}

function EvidenceDefinitionList({
  instance,
  ide,
}: {
  instance: ChainInstance;
  ide: IDEType;
}) {
  const { evidence } = instance;
  return (
    <dl role="list" aria-label="调用证据" className="m-0">
      <EvidenceRow label="方法" state={evidence.method}>
        {(value) => <span data-technical>{value.call}</span>}
      </EvidenceRow>
      <EvidenceRow label="文件" state={evidence.file}>
        {(value) => {
          const href = generateIDEUrlFromFile(value, ide);
          return href ? (
            <a
              href={href}
              className="text-[var(--path)] underline-offset-2 hover:underline"
            >
              {value}
            </a>
          ) : (
            <span data-technical>{value}</span>
          );
        }}
      </EvidenceRow>
      <EvidenceRow label="项目" state={evidence.project}>
        {(value) => (
          <>
            {value.source ? <span>来源项目：{value.source}</span> : null}
            {value.target ? <span>目标项目：{value.target}</span> : null}
          </>
        )}
      </EvidenceRow>
      <EvidenceRow label="RPC" state={evidence.rpc}>
        {(value) => (
          <>
            <span>协议：{value.protocol}</span>
            {value.source ? <span>来源项目：{value.source}</span> : null}
            {value.target ? <span>目标项目：{value.target}</span> : null}
          </>
        )}
      </EvidenceRow>
      <EvidenceRow label="表" state={evidence.table}>
        {(value) => (
          <>
            <span>操作：{value.operation}</span>
            <span>表名：{value.name}</span>
          </>
        )}
      </EvidenceRow>
      <EvidenceRow label="SQL" state={evidence.sql}>
        {(value) => (
          <pre className="m-0 overflow-x-auto whitespace-pre-wrap text-xs">
            {value}
          </pre>
        )}
      </EvidenceRow>
      <EvidenceRow label="终止原因" state={evidence.termination}>
        {(value) => <span>{value === 'cycle' ? '循环' : '截断'}</span>}
      </EvidenceRow>
    </dl>
  );
}

function methodName(instance: ChainInstance | undefined): string | undefined {
  if (!instance) return undefined;
  return instance.kind === 'entry'
    ? instance.entry.handler
    : instance.node.call;
}

function DetailRow({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <div
      role="listitem"
      className="grid gap-1 border-b border-[var(--line)] py-3 last:border-b-0"
    >
      <dt className="text-xs font-semibold text-[var(--text-muted)]">
        {label}
      </dt>
      <dd className="m-0 break-words text-sm text-[var(--text)]">{children}</dd>
    </div>
  );
}

function DetailDefinitionList({
  instance,
  model,
  document,
  ide,
  onDocumentChange,
  isMethodFavorited,
  methodFavoriteReady,
  isMethodFavoritePending,
  onToggleMethodFavorite,
}: {
  instance: ChainInstance;
  model: NormalizedChain;
  document: CallChainDoc;
  ide: IDEType;
  onDocumentChange: (document: CallChainDoc) => void;
  isMethodFavorited: (methodHash: string) => boolean;
  methodFavoriteReady?: boolean;
  isMethodFavoritePending?: (methodHash: string) => boolean;
  onToggleMethodFavorite: (instance: ChainInstance) => void;
}) {
  return (
    <EditableDetails
      key={instance.instanceId}
      instance={instance}
      model={model}
      document={document}
      ide={ide}
      onDocumentChange={onDocumentChange}
      isMethodFavorited={isMethodFavorited}
      methodFavoriteReady={methodFavoriteReady}
      isMethodFavoritePending={isMethodFavoritePending}
      onToggleMethodFavorite={onToggleMethodFavorite}
    />
  );
}

function EditableDetails({
  instance,
  model,
  document,
  ide,
  onDocumentChange,
  isMethodFavorited,
  methodFavoriteReady,
  isMethodFavoritePending,
  onToggleMethodFavorite,
}: {
  instance: ChainInstance;
  model: NormalizedChain;
  document: CallChainDoc;
  ide: IDEType;
  onDocumentChange: (document: CallChainDoc) => void;
  isMethodFavorited: (methodHash: string) => boolean;
  methodFavoriteReady?: boolean;
  isMethodFavoritePending?: (methodHash: string) => boolean;
  onToggleMethodFavorite: (instance: ChainInstance) => void;
}) {
  const { copy } = useCopyToClipboard();
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [copyError, setCopyError] = useState<string | null>(null);
  const [funcDesc, setFuncDesc] = useState(
    instance.kind === 'entry'
      ? (instance.entry.funcDesc ?? '')
      : (instance.node.funcDesc ?? '')
  );
  const [draftDescription, setDraftDescription] = useState(
    instance.kind === 'entry'
      ? (instance.entry.description ?? '')
      : (instance.node.desc ?? '')
  );
  const [draftType, setDraftType] = useState<string>(
    instance.kind === 'entry' ? instance.entry.type : instance.node.type
  );
  const mountedRef = useRef(true);
  const requestTokenRef = useRef(0);
  const documentRef = useRef(document);

  useEffect(() => {
    documentRef.current = document;
    requestTokenRef.current += 1;
  }, [document]);

  useEffect(
    () => () => {
      mountedRef.current = false;
      requestTokenRef.current += 1;
    },
    []
  );

  const parent = instance.parentInstanceId
    ? methodName(model.instancesById.get(instance.parentInstanceId))
    : undefined;
  const persistedType =
    instance.kind === 'entry' ? instance.entry.type : instance.node.type;
  const params = instance.kind === 'call' ? instance.node.params : undefined;
  const returns = instance.kind === 'call' ? instance.node.returns : undefined;
  const functionDescription =
    instance.kind === 'entry'
      ? instance.entry.funcDesc
      : instance.node.funcDesc;
  const persistedDescription =
    instance.kind === 'entry' ? instance.entry.description : instance.node.desc;
  const methodHash = instance.methodHash;
  const canEdit = Boolean(methodHash);
  const canFavorite = Boolean(methodHash);
  const file =
    instance.kind === 'entry' ? instance.entry.file : instance.node.file;
  const method =
    instance.kind === 'entry' ? instance.entry.handler : instance.node.call;
  const favorite = methodHash ? isMethodFavorited(methodHash) : false;
  const favoritePending = methodHash
    ? (isMethodFavoritePending?.(methodHash) ?? false)
    : false;
  const invalidatePendingSave = () => {
    requestTokenRef.current += 1;
    setSaving(false);
  };
  const resetEditor = () => {
    invalidatePendingSave();
    setFuncDesc(functionDescription ?? '');
    setDraftDescription(persistedDescription ?? '');
    setDraftType(persistedType);
    setSaveError(null);
    setEditing(false);
  };
  const copyDetail = (text: string) => {
    setCopyError(null);
    void copy(text).catch(() =>
      setCopyError('复制失败，请检查浏览器权限')
    );
  };
  const save = async () => {
    if (!methodHash || saving) return;
    const token = requestTokenRef.current + 1;
    requestTokenRef.current = token;
    setSaving(true);
    setSaveError(null);
    try {
      const entry = instance.kind === 'entry';
      const response = await fetch(
        entry ? '/api/api-info' : '/api/method-info',
        {
          method: 'PUT',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(
            entry
              ? { methodHash, action: funcDesc, description: draftDescription }
              : {
                  methodHash,
                  tag: draftType,
                  description: draftDescription,
                  funcDesc,
                }
          ),
        }
      );
      await response.json().catch(() => null);
      if (
        !mountedRef.current ||
        token !== requestTokenRef.current ||
        documentRef.current !== document
      ) {
        return;
      }
      if (!response.ok) {
        setSaveError('保存失败，请重试');
        return;
      }
      const next = entry
        ? patchEntry(document, { funcDesc, description: draftDescription })
        : patchNodeByInstanceId(document, instance.instanceId, {
            funcDesc,
            desc: draftDescription,
            type: draftType as never,
          });
      onDocumentChange(next);
      setEditing(false);
      setSaveError(null);
    } catch {
      if (
        mountedRef.current &&
        token === requestTokenRef.current &&
        documentRef.current === document
      ) {
        setSaveError('保存失败，请重试');
      }
    } finally {
      if (mountedRef.current && token === requestTokenRef.current) {
        setSaving(false);
      }
    }
  };

  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          aria-label="编辑当前方法"
          disabled={!canEdit}
          onClick={() => {
            setSaveError(null);
            setEditing(true);
          }}
          className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold disabled:opacity-50"
        >
          编辑当前方法
        </button>
        <button
          type="button"
          aria-label="收藏当前方法"
          aria-pressed={favorite}
          aria-busy={favoritePending || undefined}
          disabled={!canFavorite || !methodFavoriteReady || favoritePending}
          onClick={() => onToggleMethodFavorite(instance)}
          className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold disabled:opacity-50"
        >
          {favorite ? '取消收藏方法' : '收藏方法'}
        </button>
        <button
          type="button"
          aria-label="复制方法"
          onClick={() => copyDetail(method)}
          className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold"
        >
          复制方法
        </button>
        {file ? (
          <button
            type="button"
            aria-label="复制文件"
            onClick={() => copyDetail(file)}
            className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold"
          >
            复制文件
          </button>
        ) : null}
        {file && generateIDEUrlFromFile(file, ide) ? (
          <a
            href={generateIDEUrlFromFile(file, ide) ?? undefined}
            className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 py-1 text-xs font-semibold"
          >
            在 IDE 中打开
          </a>
        ) : null}
      </div>
      {copyError ? (
        <p role="alert" className="m-0 text-xs text-[var(--danger)]">
          {copyError}
        </p>
      ) : null}
      {!methodHash ? (
        <p className="m-0 text-xs text-[var(--risk)]">当前数据未提供方法哈希</p>
      ) : null}
      {editing ? (
        <form
          aria-label="方法信息编辑器"
          className="grid gap-3 rounded-md border border-[var(--line)] bg-[var(--panel-raised)] p-3"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <label className="grid gap-1 text-xs font-semibold text-[var(--text-muted)]">
            功能名称
            <input
              aria-label="功能名称"
              value={funcDesc}
              onChange={(event) => setFuncDesc(event.target.value)}
              className="rounded border border-[var(--line)] bg-[var(--panel)] px-2 py-1 text-sm text-[var(--text)]"
            />
          </label>
          {instance.kind === 'call' ? (
            <label className="grid gap-1 text-xs font-semibold text-[var(--text-muted)]">
              标签
              <select
                aria-label="标签"
                value={draftType}
                onChange={(event) => setDraftType(event.target.value)}
                className="rounded border border-[var(--line)] bg-[var(--panel)] px-2 py-1 text-sm text-[var(--text)]"
              >
                {[
                  draftType,
                  'internal',
                  'impl',
                  'rpc:dubbo',
                  'rpc:dubbo[payment]',
                  'rpc:http:get',
                  'rpc:http:post',
                  'db:select',
                  'db:insert',
                  'db:update',
                  'db:delete',
                ]
                  .filter(
                    (value, index, values) =>
                      value && values.indexOf(value) === index
                  )
                  .map((value) => (
                    <option key={value} value={value}>
                      {value}
                    </option>
                  ))}
              </select>
            </label>
          ) : null}
          <label className="grid gap-1 text-xs font-semibold text-[var(--text-muted)]">
            描述
            <textarea
              aria-label="描述"
              value={draftDescription}
              onChange={(event) => setDraftDescription(event.target.value)}
              className="min-h-20 rounded border border-[var(--line)] bg-[var(--panel)] px-2 py-1 text-sm text-[var(--text)]"
            />
          </label>
          {saveError ? (
            <p role="alert" className="m-0 text-xs text-[var(--danger)]">
              {saveError}
            </p>
          ) : null}
          <div className="flex gap-2">
            <button
              type="submit"
              aria-label={
                instance.kind === 'entry' ? '保存入口信息' : '保存方法信息'
              }
              disabled={saving}
              className="rounded-md border border-[var(--line)] bg-[var(--accent-light)] px-3 py-1.5 text-xs font-semibold text-[var(--text)] disabled:opacity-50"
            >
              {saving
                ? '保存中…'
                : instance.kind === 'entry'
                  ? '保存入口信息'
                  : '保存方法信息'}
            </button>
            <button
              type="button"
              onClick={resetEditor}
              className="rounded-md border border-[var(--line)] bg-[var(--panel)] px-3 py-1.5 text-xs font-semibold"
            >
              取消
            </button>
          </div>
        </form>
      ) : null}
      <dl role="list" aria-label="调用详情" className="m-0">
        <DetailRow label="实例 ID">
          <span data-technical>{instance.instanceId}</span>
        </DetailRow>
        <DetailRow label="深度">{instance.depth}</DetailRow>
        <DetailRow label="父方法">
          <span data-technical>{parent ?? '无'}</span>
        </DetailRow>
        <DetailRow label="子调用">
          {instance.childInstanceIds.length} 个
        </DetailRow>
        <DetailRow label={instance.kind === 'entry' ? '入口类型' : '调用类型'}>
          {persistedType}
        </DetailRow>
        <DetailRow label="参数">
          {params?.length
            ? params.map((param) => `${param.type} ${param.name}`).join(', ')
            : '未提供'}
        </DetailRow>
        <DetailRow label="返回值">{returns || '未提供'}</DetailRow>
        <DetailRow label="功能名称">
          {functionDescription || '未提供'}
        </DetailRow>
        <DetailRow label="描述">{persistedDescription || '未提供'}</DetailRow>
        <DetailRow label="方法哈希">
          <span data-technical>{methodHash || '未提供'}</span>
        </DetailRow>
      </dl>
    </div>
  );
}

function SummaryContent({
  summary,
  summaryPending,
  summaryError,
  onGenerateSummary,
}: Pick<
  ChainEvidenceContentProps,
  'summary' | 'summaryPending' | 'summaryError' | 'onGenerateSummary'
>) {
  const hasSummary = Boolean(summary?.trim());
  return (
    <section aria-label="AI 摘要" className="grid gap-3">
      <p className="m-0 text-xs font-semibold text-[var(--evidence)]">
        来源：AI 摘要
      </p>
      <p className="m-0 rounded-md border border-[var(--line)] bg-[var(--panel-raised)] p-2 text-xs text-[var(--text-muted)]">
        AI 生成内容可能不完整，请以可追溯证据为准
      </p>
      {summaryError ? (
        <p role="alert" className="m-0 text-sm text-[var(--danger)]">
          {summaryError}
        </p>
      ) : null}
      {hasSummary ? (
        <ErrorBoundary
          fallback={
            <p role="alert" className="text-[var(--danger)]">
              摘要渲染失败
            </p>
          }
        >
          <MermaidRenderer content={summary ?? ''} />
        </ErrorBoundary>
      ) : (
        <button
          type="button"
          aria-label="生成摘要"
          disabled={summaryPending}
          onClick={onGenerateSummary}
          className="justify-self-start rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-3 text-sm font-semibold text-[var(--text)] disabled:opacity-60"
        >
          {summaryPending ? '生成中…' : '生成摘要'}
        </button>
      )}
    </section>
  );
}

export function ChainEvidenceContent({
  tab,
  instance,
  model,
  ide,
  summary,
  summaryPending,
  summaryError,
  onGenerateSummary,
  document,
  onDocumentChange,
  isMethodFavorited,
  methodFavoriteReady = true,
  isMethodFavoritePending,
  onToggleMethodFavorite,
}: ChainEvidenceContentProps) {
  if (tab === 'summary') {
    return (
      <SummaryContent
        summary={summary}
        summaryPending={summaryPending}
        summaryError={summaryError}
        onGenerateSummary={onGenerateSummary}
      />
    );
  }

  if (!instance) {
    return (
      <p className="m-0 text-sm text-[var(--text-muted)]">未选择调用实例</p>
    );
  }

  return tab === 'evidence' ? (
    <EvidenceDefinitionList instance={instance} ide={ide} />
  ) : (
    <DetailDefinitionList
      instance={instance}
      model={model}
      document={document}
      ide={ide}
      onDocumentChange={onDocumentChange}
      isMethodFavorited={isMethodFavorited}
      methodFavoriteReady={methodFavoriteReady}
      isMethodFavoritePending={isMethodFavoritePending}
      onToggleMethodFavorite={onToggleMethodFavorite}
    />
  );
}
