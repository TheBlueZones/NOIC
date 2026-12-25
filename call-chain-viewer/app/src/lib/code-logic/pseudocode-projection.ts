import type { AnalysisSnapshot, BehaviorModel, Expression, Statement } from '@/types/code-logic';

export interface PseudocodeBlock {
  id: string;
  methodId: string;
  /** INTERNAL 调用语句的目标方法，用于跨视图定位调用链实例；与 methodId 不同义。 */
  targetMethodId?: string;
  statementId?: string;
  controlNodeId?: string;
  callSiteId?: string;
  kind: 'call' | 'return' | 'throw' | 'if' | 'else' | 'switch' | 'case' | 'default' | 'loop' | 'try' | 'catch' | 'finally' | 'side-effect' | 'opaque' | 'branch' | 'assign';
  text: string;
  depth: number;
  dispatch?: 'internal' | 'external' | 'candidate';
  assignTo?: string;
  evidenceIds: string[];
}

export interface PseudocodeProjectionInput {
  snapshot: AnalysisSnapshot;
  behaviorModel: BehaviorModel;
  maxBlocks?: number;
}

const DEFAULT_MAX_BLOCKS = 10_000;

function expressionText(expression: Expression): string {
  switch (expression.kind) {
    case 'LITERAL': return JSON.stringify(expression.value);
    case 'INPUT': return `inputs.${expression.name}`;
    case 'ARGUMENT': return `arg${expression.index}`;
    case 'LOCAL': return expression.name;
    case 'GET': return `${expressionText(expression.target)}.${expression.key}`;
    case 'UNARY': {
      const operand = expressionText(expression.operand);
      if (expression.operator === 'NOT') return `not ${operand}`;
      if (expression.operator === 'NEGATE') return `-${operand}`;
      if (expression.operator === 'IS_NULL') return `${operand} is null`;
      return `${operand} is not null`;
    }
    case 'BINARY': {
      const operators: Record<string, string> = {
        EQ: '==', NE: '!=', LT: '<', LTE: '<=', GT: '>', GTE: '>=', AND: 'and', OR: 'or',
        ADD: '+', SUBTRACT: '-', MULTIPLY: '*', DIVIDE: '/', IN: 'in',
      };
      return `${expressionText(expression.left)} ${operators[expression.operator]} ${expressionText(expression.right)}`;
    }
  }
}

export function projectPseudocode(input: PseudocodeProjectionInput): PseudocodeBlock[] {
  const { snapshot, behaviorModel } = input;
  const maxBlocks = input.maxBlocks ?? DEFAULT_MAX_BLOCKS;
  const callSites = new Map(snapshot.callSites.map(site => [site.id, site]));
  const methods = new Map(snapshot.methods.map(method => [method.id, method]));
  const blocks: PseudocodeBlock[] = [];
  let counter = 0;

  const evidenceOf = (methodId: string): string[] => methods.get(methodId)?.evidenceIds ?? [];

  const push = (block: Omit<PseudocodeBlock, 'id'>): void => {
    if (blocks.length >= maxBlocks) return;
    counter += 1;
    blocks.push({ id: `pb:${counter}`, ...block });
  };

  const callText = (statement: Statement & { kind: 'CALL' }): string => {
    const site = callSites.get(statement.callSiteId);
    const name = site ? `${site.methodName}` : statement.callSiteId;
    const args = statement.args.map(expressionText).join(', ');
    const invocation = `${name}(${args})`;
    return statement.assignTo ? `${statement.assignTo} = ${invocation}` : invocation;
  };

  const walk = (body: Statement[], methodId: string, depth: number): void => {
    for (const statement of body) {
      if (blocks.length >= maxBlocks) return;
      switch (statement.kind) {
        case 'SET_LOCAL':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'assign', text: `${statement.name} = ${expressionText(statement.value)}`, depth, evidenceIds: evidenceOf(methodId) });
          break;
        case 'CALL': {
          const site = callSites.get(statement.callSiteId);
          const dispatch = statement.dispatch.kind === 'EXTERNAL' ? 'external' : 'internal';
          push({
            methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, callSiteId: statement.callSiteId,
            targetMethodId: statement.dispatch.kind === 'INTERNAL' ? statement.dispatch.targetMethodId : undefined,
            kind: 'call', text: callText(statement), depth, dispatch,
            assignTo: statement.assignTo, evidenceIds: evidenceOf(methodId),
          });
          void site;
          break;
        }
        case 'IF':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'if', text: `if ${expressionText(statement.condition)}:`, depth, evidenceIds: evidenceOf(methodId) });
          walk(statement.thenBody, methodId, depth + 1);
          if (statement.elseBody.length) {
            push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'else', text: 'else:', depth, evidenceIds: evidenceOf(methodId) });
            walk(statement.elseBody, methodId, depth + 1);
          }
          break;
        case 'SWITCH':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'switch', text: `switch ${expressionText(statement.selector)}:`, depth, evidenceIds: evidenceOf(methodId) });
          for (const entry of statement.cases) {
            push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'case', text: `case ${typeof entry.value === 'string' ? entry.value : JSON.stringify(entry.value)}:`, depth: depth + 1, evidenceIds: evidenceOf(methodId) });
            walk(entry.body, methodId, depth + 2);
          }
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'default', text: 'default:', depth: depth + 1, evidenceIds: evidenceOf(methodId) });
          walk(statement.defaultCase.body, methodId, depth + 2);
          break;
        case 'LOOP':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'loop', text: `for ${statement.itemLocal ?? 'item'} in ${expressionText(statement.iterationSource)}:`, depth, evidenceIds: evidenceOf(methodId) });
          walk(statement.body, methodId, depth + 1);
          break;
        case 'TRY':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'try', text: 'try:', depth, evidenceIds: evidenceOf(methodId) });
          walk(statement.tryBody, methodId, depth + 1);
          for (const entry of statement.catches) {
            push({ methodId, statementId: statement.id, controlNodeId: entry.controlNodeId, kind: 'catch', text: 'catch:', depth, evidenceIds: evidenceOf(methodId) });
            walk(entry.body, methodId, depth + 1);
          }
          if (statement.finallyBody.length) {
            push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'finally', text: 'finally:', depth, evidenceIds: evidenceOf(methodId) });
            walk(statement.finallyBody, methodId, depth + 1);
          }
          break;
        case 'RETURN': {
          const valueText = statement.value !== undefined ? expressionText(statement.value) : undefined;
          const unquoted = valueText !== undefined && valueText.startsWith('"') && valueText.endsWith('"') ? valueText.slice(1, -1) : valueText;
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'return', text: unquoted !== undefined ? `return ${unquoted}` : 'return', depth, evidenceIds: evidenceOf(methodId) });
          break;
        }
        case 'THROW': {
          const shortType = statement.errorType.split('.').pop() ?? statement.errorType;
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'throw', text: `throw ${shortType}`, depth, evidenceIds: evidenceOf(methodId) });
          break;
        }
        case 'SIDE_EFFECT':
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'side-effect', text: `effect ${statement.effectKind}`, depth, evidenceIds: evidenceOf(methodId) });
          break;
        case 'OPAQUE_DECISION': {
          const firstCall = statement.branches.flatMap(branch => branch.body).find(candidate => candidate.kind === 'CALL') as (Statement & { kind: 'CALL' }) | undefined;
          const label = firstCall ? callSites.get(firstCall.callSiteId)?.methodName ?? 'dispatch' : 'decision';
          push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'opaque', text: `opaque ${label}:`, depth, evidenceIds: evidenceOf(methodId) });
          for (const [index, branch] of statement.branches.entries()) {
            const call = branch.body.find(candidate => candidate.kind === 'CALL') as (Statement & { kind: 'CALL' }) | undefined;
            const target = call?.dispatch.kind === 'INTERNAL' ? methods.get(call.dispatch.targetMethodId)?.methodName : undefined;
            push({ methodId, statementId: statement.id, controlNodeId: statement.controlNodeId, kind: 'branch', text: `branch ${index + 1}${target ? ` → ${target}` : ''}`, depth: depth + 1, evidenceIds: evidenceOf(methodId) });
            walk(branch.body, methodId, depth + 2);
          }
          break;
        }
      }
    }
  };

  for (const method of behaviorModel.methods) {
    walk(method.body, method.methodId, 0);
  }

  // Annotate candidate dispatch for calls sharing a call site with CANDIDATE relations
  const candidateSites = new Set(snapshot.relations.filter(relation => relation.status === 'CANDIDATE').map(relation => relation.callSiteId));
  return blocks.map(block => block.callSiteId && candidateSites.has(block.callSiteId) ? { ...block, dispatch: 'candidate' } : block);
}
