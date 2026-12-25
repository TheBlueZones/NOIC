import type { PseudocodeBlock } from '@/lib/code-logic/pseudocode-projection';

export type ExecutionState = 'executed' | 'not-executed' | 'playhead' | 'idle';

interface PseudocodeBlockRowProps {
  block: PseudocodeBlock;
  selected: boolean;
  executionState: ExecutionState;
  onSelect: (id: string) => void;
}

const DISPATCH_BADGES: Record<string, string> = {
  external: 'EXT',
  candidate: 'CAND',
};

export function PseudocodeBlockRow({ block, selected, executionState, onSelect }: PseudocodeBlockRowProps): React.JSX.Element {
  return (
    <div
      role="option"
      aria-selected={selected}
      tabIndex={-1}
      data-block-id={block.id}
      data-statement-id={block.statementId}
      data-callsite-id={block.callSiteId}
      data-execution-state={executionState}
      data-selected={selected || undefined}
      className={`pseudocode-row pseudocode-kind-${block.kind}${selected ? ' pseudocode-row-selected' : ''}`}
      style={{ paddingLeft: `${block.depth * 16 + 8}px` }}
      onClick={() => onSelect(block.id)}
    >
      <code>{block.text}</code>
      {block.dispatch && DISPATCH_BADGES[block.dispatch] ? (
        <span className="pseudocode-badge" data-dispatch={block.dispatch}>{DISPATCH_BADGES[block.dispatch]}</span>
      ) : null}
    </div>
  );
}
