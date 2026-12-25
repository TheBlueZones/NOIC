'use client';

import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react';

export interface WorkbenchShellProps {
  children: ReactNode;
  mainLabel: string;
  context?: ReactNode;
  header?: ReactNode;
  inspector?: ReactNode;
  contextCollapsed?: boolean;
  inspectorCollapsed?: boolean;
  onContextCollapsedChange?: (collapsed: boolean) => void;
  onInspectorCollapsedChange?: (collapsed: boolean) => void;
}

type ViewportMode = 'full' | 'compact' | 'overlay' | 'drawer';
type TransientPanel = 'context' | 'inspector' | null;

function viewportMode(width: number): ViewportMode {
  if (width < 960) return 'drawer';
  if (width < 1120) return 'overlay';
  if (width < 1280) return 'compact';
  return 'full';
}

function panelButton(
  label: string,
  onClick: () => void,
  className = '',
  visualLabel = label
) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      className={`inline-flex h-8 min-h-8 items-center justify-center rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 text-xs font-semibold text-[var(--text)] ${className}`}
    >
      {visualLabel}
    </button>
  );
}

export function WorkbenchShell({
  children,
  mainLabel,
  context,
  header,
  inspector,
  contextCollapsed,
  inspectorCollapsed,
  onContextCollapsedChange,
  onInspectorCollapsedChange,
}: WorkbenchShellProps) {
  const [mode, setMode] = useState<ViewportMode>('full');
  const [localContextCollapsed, setLocalContextCollapsed] = useState(false);
  const [localInspectorCollapsed, setLocalInspectorCollapsed] = useState(false);
  const [transientPanel, setTransientPanel] = useState<TransientPanel>(null);
  const openerRef = useRef<HTMLElement | null>(null);
  const closeButtonRef = useRef<HTMLButtonElement | null>(null);
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const modeRef = useRef(mode);

  const effectiveContextCollapsed = contextCollapsed ?? localContextCollapsed;
  const effectiveInspectorCollapsed =
    inspectorCollapsed ?? localInspectorCollapsed;

  useEffect(() => {
    const updateMode = () => {
      const nextMode = viewportMode(window.innerWidth);
      if (nextMode === modeRef.current) return;
      modeRef.current = nextMode;
      setMode(nextMode);
      setTransientPanel(null);
      openerRef.current = null;
    };
    updateMode();
    window.addEventListener('resize', updateMode);
    return () => window.removeEventListener('resize', updateMode);
  }, []);

  const closeTransientPanel = useCallback((restoreFocus = true) => {
    const opener = openerRef.current;
    setTransientPanel(null);
    openerRef.current = null;
    if (restoreFocus && opener) {
      queueMicrotask(() => {
        if (opener.isConnected) opener.focus();
      });
    }
  }, []);

  useEffect(() => {
    if (!transientPanel) return;
    closeButtonRef.current?.focus();
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        closeTransientPanel();
        return;
      }
      if (event.key !== 'Tab') return;

      const dialog = dialogRef.current;
      if (!dialog) return;
      const focusable = Array.from(
        dialog.querySelectorAll<HTMLElement>(
          'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
        )
      ).filter(
        (element) =>
          !element.hasAttribute('hidden') &&
          element.getAttribute('aria-hidden') !== 'true'
      );
      if (focusable.length === 0) {
        event.preventDefault();
        closeButtonRef.current?.focus();
        return;
      }

      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      const activeElement = document.activeElement;
      if (
        event.shiftKey &&
        (activeElement === first || !dialog.contains(activeElement))
      ) {
        event.preventDefault();
        last.focus();
      } else if (
        !event.shiftKey &&
        (activeElement === last || !dialog.contains(activeElement))
      ) {
        event.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', handleKeyDown);
    return () => document.removeEventListener('keydown', handleKeyDown);
  }, [closeTransientPanel, transientPanel]);

  const openTransientPanel = (
    panel: Exclude<TransientPanel, null>,
    opener: HTMLElement
  ) => {
    openerRef.current = opener;
    setTransientPanel(panel);
  };

  const changeContextCollapsed = (next: boolean) => {
    if (contextCollapsed === undefined) setLocalContextCollapsed(next);
    onContextCollapsedChange?.(next);
  };

  const changeInspectorCollapsed = (next: boolean) => {
    if (inspectorCollapsed === undefined) setLocalInspectorCollapsed(next);
    onInspectorCollapsedChange?.(next);
  };

  const contextInline =
    Boolean(context) && mode === 'full' && !effectiveContextCollapsed;
  const inspectorInline =
    Boolean(inspector) &&
    (mode === 'full' || mode === 'compact') &&
    !effectiveInspectorCollapsed;
  const contextUsesTransientPanel = Boolean(context) && mode !== 'full';
  const inspectorUsesTransientPanel =
    Boolean(inspector) && (mode === 'overlay' || mode === 'drawer');

  const contextTrack = !context ? '0px' : contextInline ? '240px' : '40px';
  const inspectorTrack = !inspector
    ? '0px'
    : inspectorInline
      ? '320px'
      : '40px';
  const desktopGrid = mode === 'full' || mode === 'compact';
  const shellStyle: CSSProperties = desktopGrid
    ? {
        gridTemplateAreas:
          '"context header inspector" "context main inspector"',
        gridTemplateColumns: `${contextTrack} minmax(640px, 1fr) ${inspectorTrack}`,
        gridTemplateRows: 'auto minmax(0, 1fr)',
        minWidth: 'min-content',
      }
    : {
        gridTemplateAreas: '"header header" "context inspector" "main main"',
        gridTemplateColumns: 'minmax(0, 1fr) minmax(0, 1fr)',
        gridTemplateRows: 'auto auto minmax(0, 1fr)',
        minWidth: 0,
      };

  const transientKind = mode === 'drawer' ? '抽屉' : '覆盖层';

  const contextRegion = context ? (
    <div
      data-workbench-region="context"
      inert={transientPanel === 'inspector' ? true : undefined}
      aria-hidden={transientPanel === 'inspector' ? true : undefined}
      style={{ gridArea: 'context' }}
      className={
        desktopGrid
          ? 'relative min-h-0 min-w-0'
          : `relative flex min-w-0 items-center px-3 py-2 ${transientPanel === 'context' ? 'z-50' : 'z-20'}`
      }
    >
      {contextInline ? (
        <div className="flex h-full min-h-0 flex-col">
          <div className="flex shrink-0 justify-end border-r border-[var(--line)] bg-[var(--panel)] p-1">
            {panelButton('收起调查上下文', () => changeContextCollapsed(true))}
          </div>
          <div className="min-h-0 flex-1">{context}</div>
        </div>
      ) : contextUsesTransientPanel ? (
        <>
          <button
            type="button"
            aria-label="打开调查上下文"
            inert={transientPanel === 'context' ? true : undefined}
            aria-hidden={transientPanel === 'context' ? true : undefined}
            onClick={(event) =>
              openTransientPanel('context', event.currentTarget)
            }
            className={`inline-flex h-8 min-h-8 items-center rounded-md border border-[var(--line)] bg-[var(--panel-raised)] text-xs font-semibold text-[var(--text)] ${desktopGrid ? 'w-8 justify-center p-0' : 'px-2'}`}
          >
            {desktopGrid ? '筛' : '筛选'}
          </button>
          {transientPanel === 'context' ? (
            <div
              ref={dialogRef}
              role="dialog"
              aria-modal="true"
              aria-label={`调查上下文${transientKind}`}
              className="fixed inset-y-0 left-0 z-50 flex w-[min(320px,calc(100vw-32px))] flex-col border-r border-[var(--line)] bg-[var(--panel)] shadow-2xl"
            >
              <div className="flex justify-end border-b border-[var(--line)] p-2">
                <button
                  ref={closeButtonRef}
                  type="button"
                  aria-label="关闭调查上下文"
                  onClick={() => closeTransientPanel()}
                  className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 text-xs text-[var(--text)]"
                >
                  关闭
                </button>
              </div>
              <div className="min-h-0 flex-1">{context}</div>
            </div>
          ) : null}
        </>
      ) : (
        panelButton(
          '展开调查上下文',
          () => changeContextCollapsed(false),
          'm-1 h-8 w-8 p-0',
          '筛'
        )
      )}
    </div>
  ) : null;

  const inspectorRegion = inspector ? (
    <div
      data-workbench-region="inspector"
      inert={transientPanel === 'context' ? true : undefined}
      aria-hidden={transientPanel === 'context' ? true : undefined}
      style={{ gridArea: 'inspector' }}
      className={
        desktopGrid
          ? 'relative min-h-0 min-w-0'
          : `relative flex min-w-0 items-center justify-end px-3 py-2 ${transientPanel === 'inspector' ? 'z-50' : 'z-20'}`
      }
    >
      {inspectorInline ? (
        <div className="flex h-full min-h-0 flex-col border-l border-[var(--line)] bg-[var(--panel)]">
          <div className="flex shrink-0 justify-start p-1">
            {panelButton('收起证据检查器', () =>
              changeInspectorCollapsed(true)
            )}
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto">{inspector}</div>
        </div>
      ) : inspectorUsesTransientPanel ? (
        <>
          <button
            type="button"
            aria-label="打开证据检查器"
            inert={transientPanel === 'inspector' ? true : undefined}
            aria-hidden={transientPanel === 'inspector' ? true : undefined}
            onClick={(event) =>
              openTransientPanel('inspector', event.currentTarget)
            }
            className={`inline-flex h-8 min-h-8 items-center rounded-md border border-[var(--line)] bg-[var(--panel-raised)] text-xs font-semibold text-[var(--text)] ${desktopGrid ? 'w-8 justify-center p-0' : 'px-2'}`}
          >
            证据
          </button>
          {transientPanel === 'inspector' ? (
            <div
              ref={dialogRef}
              role="dialog"
              aria-modal="true"
              aria-label={`证据检查器${transientKind}`}
              className="fixed inset-y-0 right-0 z-50 flex w-[min(360px,calc(100vw-32px))] flex-col border-l border-[var(--line)] bg-[var(--panel)] shadow-2xl"
            >
              <div className="flex justify-start border-b border-[var(--line)] p-2">
                <button
                  ref={closeButtonRef}
                  type="button"
                  aria-label="关闭证据检查器"
                  onClick={() => closeTransientPanel()}
                  className="rounded-md border border-[var(--line)] bg-[var(--panel-raised)] px-2 text-xs text-[var(--text)]"
                >
                  关闭
                </button>
              </div>
              <div className="min-h-0 flex-1 overflow-y-auto">{inspector}</div>
            </div>
          ) : null}
        </>
      ) : (
        panelButton(
          '展开证据检查器',
          () => changeInspectorCollapsed(false),
          'm-1 h-8 w-8 p-0',
          '证'
        )
      )}
    </div>
  ) : null;

  return (
    <div
      data-viewport-mode={mode}
      className="relative grid h-full min-h-0 w-full overflow-x-auto bg-[var(--canvas)]"
      style={shellStyle}
    >
      {transientPanel ? (
        <div
          data-workbench-modal-backdrop
          aria-hidden="true"
          onMouseDown={() => closeTransientPanel()}
          className="fixed inset-0 z-40 bg-black/35"
        />
      ) : null}
      {contextRegion}
      {header ? (
        <div
          data-workbench-region="header"
          inert={transientPanel ? true : undefined}
          aria-hidden={transientPanel ? true : undefined}
          style={{ gridArea: 'header' }}
        >
          {header}
        </div>
      ) : null}
      <main
        aria-label={mainLabel}
        data-workbench-region="main"
        inert={transientPanel ? true : undefined}
        aria-hidden={transientPanel ? true : undefined}
        style={{ gridArea: 'main' }}
        className="min-h-0 min-w-0 overflow-auto bg-[var(--canvas)] text-[var(--text)]"
      >
        {children}
      </main>
      {inspectorRegion}
    </div>
  );
}
