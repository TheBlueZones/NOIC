'use client';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ContextSidebar } from '@/components/workbench/ContextSidebar';
import {
  EvidenceInspector,
  type EvidenceInspectorTab,
} from '@/components/workbench/EvidenceInspector';
import { WorkbenchShell } from '@/components/workbench/WorkbenchShell';
import { WorkspaceHeader } from '@/components/workbench/WorkspaceHeader';
import { ErrorState } from '@/components/ui/ErrorState';
import { LoadingState } from '@/components/ui/LoadingState';

interface PromptPayload {
  success?: boolean;
  error?: string;
  systemPrompt?: string;
  data?: { systemPrompt?: string };
}

type PromptOperation = 'save' | 'reset' | null;

function promptValue(payload: PromptPayload): string {
  return payload.data?.systemPrompt ?? payload.systemPrompt ?? '';
}

async function readPrompt(response: Response): Promise<PromptPayload> {
  const payload = (await response.json()) as PromptPayload;
  if (!response.ok || payload.success === false) {
    throw new Error(payload.error || '请求失败');
  }
  return payload;
}

export function PromptsWorkspace() {
  const [loadedValue, setLoadedValue] = useState('');
  const [draftValue, setDraftValue] = useState('');
  const [loading, setLoading] = useState(true);
  const [loaded, setLoaded] = useState(false);
  const [operation, setOperation] = useState<PromptOperation>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const [inspectorTab, setInspectorTab] =
    useState<EvidenceInspectorTab>('evidence');
  const [inspectorCollapsed, setInspectorCollapsed] = useState(false);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const resetButtonRef = useRef<HTMLButtonElement>(null);
  const operationRef = useRef<PromptOperation>(null);
  const operationSequenceRef = useRef(0);
  const loadSequenceRef = useRef(0);
  const restoreFocusToResetButtonRef = useRef(false);
  const dirty = draftValue !== loadedValue;
  const busy = operation !== null;

  const loadPrompt = useCallback(async () => {
    const sequence = loadSequenceRef.current + 1;
    loadSequenceRef.current = sequence;
    setLoading(true);
    setLoaded(false);
    setError(null);
    setNotice(null);
    try {
      const payload = await readPrompt(await fetch('/api/prompts'));
      if (sequence !== loadSequenceRef.current) return;
      const value = promptValue(payload);
      setLoadedValue(value);
      setDraftValue(value);
      setLoaded(true);
    } catch (requestError) {
      if (sequence === loadSequenceRef.current) {
        setError(
          requestError instanceof Error ? requestError.message : '请求失败'
        );
      }
    } finally {
      if (sequence === loadSequenceRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadPrompt();
    return () => {
      loadSequenceRef.current += 1;
    };
  }, [loadPrompt]);

  useEffect(() => {
    if (!confirmReset) return;
    const dialog = dialogRef.current;
    const resetButton = resetButtonRef.current;
    if (!dialog) return;

    if (typeof dialog.showModal === 'function' && !dialog.open) {
      dialog.showModal();
    } else if (!dialog.open) {
      // jsdom does not implement showModal(), while browsers use the native modal.
      dialog.setAttribute('open', '');
    }
    dialog.focus();

    return () => {
      if (dialog.open && typeof dialog.close === 'function') dialog.close();
      if (restoreFocusToResetButtonRef.current) {
        restoreFocusToResetButtonRef.current = false;
        resetButton?.focus();
      }
    };
  }, [confirmReset]);

  const finishOperation = useCallback((sequence: number) => {
    if (sequence !== operationSequenceRef.current) return false;
    operationRef.current = null;
    setOperation(null);
    return true;
  }, []);

  const startOperation = useCallback(
    (nextOperation: Exclude<PromptOperation, null>) => {
      if (loading || !loaded || operationRef.current) return null;
      operationRef.current = nextOperation;
      setOperation(nextOperation);
      operationSequenceRef.current += 1;
      return operationSequenceRef.current;
    },
    [loaded, loading]
  );

  const closeResetDialog = useCallback(() => {
    restoreFocusToResetButtonRef.current = true;
    setConfirmReset(false);
  }, []);

  useEffect(() => {
    if (!confirmReset) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      closeResetDialog();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [closeResetDialog, confirmReset]);

  const save = async () => {
    const sequence = startOperation('save');
    if (sequence === null) return;

    const snapshot = draftValue;
    setError(null);
    setNotice(null);
    try {
      const payload = await readPrompt(
        await fetch('/api/prompts', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ systemPrompt: snapshot }),
        })
      );
      if (sequence !== operationSequenceRef.current) return;
      const value = promptValue(payload) || snapshot;
      setLoadedValue(value);
      setDraftValue((current) => (current === snapshot ? value : current));
      setNotice('保存成功');
    } catch (requestError) {
      if (sequence === operationSequenceRef.current) {
        setError(
          requestError instanceof Error ? requestError.message : '保存失败'
        );
      }
    } finally {
      finishOperation(sequence);
    }
  };

  const reset = async () => {
    const sequence = startOperation('reset');
    if (sequence === null) return;

    const snapshot = draftValue;
    setConfirmReset(false);
    setError(null);
    setNotice(null);
    try {
      const payload = await readPrompt(
        await fetch('/api/prompts?reset=true', {
          method: 'POST',
        })
      );
      if (sequence !== operationSequenceRef.current) return;
      const value = promptValue(payload);
      setLoadedValue(value);
      setDraftValue((current) => (current === snapshot ? value : current));
      setNotice('已恢复默认提示词');
    } catch (requestError) {
      if (sequence === operationSequenceRef.current) {
        setError(
          requestError instanceof Error ? requestError.message : '重置失败'
        );
      }
    } finally {
      finishOperation(sequence);
    }
  };

  const context = useMemo(
    () => (
      <ContextSidebar title="提示词状态">
        <p>{dirty ? '有未保存更改' : '已保存'}</p>
        <p>支持 {'{yaml}'} 占位符。</p>
      </ContextSidebar>
    ),
    [dirty]
  );

  return (
    <WorkbenchShell
      mainLabel="提示词主工作区"
      context={context}
      header={
        <WorkspaceHeader title="提示词管理" description="调用链摘要配置" />
      }
      inspector={
        <EvidenceInspector
          title="提示词说明"
          activeTab={inspectorTab}
          collapsed={inspectorCollapsed}
          onTabChange={setInspectorTab}
          onCollapsedChange={setInspectorCollapsed}
          evidence={<p>系统提示词仅影响本地摘要生成。</p>}
          details={<p>修改在保存成功后才生效。</p>}
          summary={<p>当前页面不提供摘要</p>}
        />
      }
      inspectorCollapsed={inspectorCollapsed}
      onInspectorCollapsedChange={setInspectorCollapsed}
    >
      <section className="grid gap-3 p-4">
        {loading ? (
          <LoadingState label="正在加载提示词" />
        ) : !loaded ? (
          <ErrorState
            title="提示词加载失败"
            description={error ?? '无法读取提示词配置'}
            retryLabel="重试加载"
            onRetry={() => void loadPrompt()}
          />
        ) : (
          <>
            {error ? (
              <ErrorState title="提示词操作失败" description={error} />
            ) : null}
            {notice ? <p role="status">{notice}</p> : null}
            {dirty ? <p>有未保存更改</p> : null}
            <textarea
              aria-label="系统提示词"
              value={draftValue}
              disabled={busy}
              onChange={(event) => setDraftValue(event.target.value)}
              className="min-h-80 w-full rounded-md border border-[var(--line)] bg-[var(--panel)] p-3 font-mono text-sm"
            />
            <div className="flex flex-wrap gap-2">
              <button
                type="button"
                aria-label="保存提示词"
                disabled={busy}
                onClick={() => void save()}
              >
                {operation === 'save' ? '保存中…' : '保存提示词'}
              </button>
              <button
                ref={resetButtonRef}
                type="button"
                aria-label="恢复默认提示词"
                disabled={busy}
                onClick={() => setConfirmReset(true)}
              >
                恢复默认提示词
              </button>
            </div>
          </>
        )}
        {confirmReset ? (
          <dialog
            ref={dialogRef}
            aria-label="确认恢复默认提示词"
            aria-modal="true"
            onCancel={(event) => {
              event.preventDefault();
              closeResetDialog();
            }}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                event.preventDefault();
                closeResetDialog();
              }
            }}
            className="rounded-md border border-[var(--line)] bg-[var(--panel)] p-3 text-[var(--text)]"
          >
            <p>确定恢复默认提示词？</p>
            <button type="button" onClick={() => void reset()}>
              确认恢复
            </button>
            <button type="button" onClick={closeResetDialog}>
              取消
            </button>
          </dialog>
        ) : null}
      </section>
    </WorkbenchShell>
  );
}
