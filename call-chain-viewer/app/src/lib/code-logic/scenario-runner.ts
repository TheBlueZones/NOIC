import type {
  AnalysisSnapshot,
  BehaviorModel,
  ControlFlowNode,
  ExecutionCoverage,
  ExecutionLimits,
  ExecutionOutcome,
  ExecutionTrace,
  Expression,
  SafeValue,
  Scenario,
  Statement,
  StubDefinition,
  TraceEvent,
} from '@/types/code-logic';

export interface RunScenarioInput {
  snapshot: AnalysisSnapshot;
  behaviorModel: BehaviorModel;
  scenario: Scenario;
  stubs: StubDefinition[];
}

class ModelError extends Error {}

class Thrown {
  constructor(readonly errorType: string, readonly value: SafeValue | undefined) {}
}

class UnstubbedBoundary extends Error {
  constructor(readonly callSiteId: string) {
    super(`unstubbed:${callSiteId}`);
  }
}

class MissingBranchOverride extends Error {
  constructor(readonly controlNodeId: string) {
    super(`missing-branch-override:${controlNodeId}`);
  }
}

interface Finish {
  readonly returned: boolean;
  readonly value: SafeValue | undefined;
  readonly statementId?: string;
}

interface Frame {
  readonly methodId: string;
  readonly parameterNames: readonly string[];
  args: SafeValue[];
  locals: Map<string, SafeValue>;
}

interface TryScope {
  methodId: string;
  catches: (Statement & { kind: 'TRY' })['catches'];
  finallyBody: Statement[];
}

function isRecord(value: SafeValue): value is { readonly [key: string]: SafeValue } {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function sameValue(left: SafeValue, right: SafeValue): boolean {
  if (Object.is(left, right)) return true;
  if (left === null || right === null || typeof left !== 'object' || typeof right !== 'object') return false;
  if (Array.isArray(left) && Array.isArray(right)) return left.length === right.length && left.every((item, index) => sameValue(item, right[index]));
  if (Array.isArray(left) || Array.isArray(right)) return false;
  const leftKeys = Object.keys(left);
  const leftRecord = left as { readonly [key: string]: SafeValue };
  const rightRecord = right as { readonly [key: string]: SafeValue };
  return leftKeys.length === Object.keys(right).length && leftKeys.every(key => Object.hasOwn(right, key) && sameValue(leftRecord[key], rightRecord[key]));
}

class Runner {
  private seq = 0;
  private steps = 0;
  private outputBytes = 0;
  private readonly events: TraceEvent[] = [];
  private readonly frames: Frame[] = [];
  private readonly tryScopes: TryScope[] = [];
  private limited: (ExecutionOutcome & { kind: 'LIMIT_REACHED' }) | undefined;
  private readonly nodeIndex = new Map<string, ControlFlowNode>();

  constructor(private readonly input: RunScenarioInput) {
    for (const graph of input.snapshot.controlFlowGraphs) {
      for (const node of graph.nodes) this.nodeIndex.set(`${graph.methodId}:${node.id}`, node);
    }
  }

  run(): ExecutionTrace {
    const { behaviorModel } = this.input;
    const entry = behaviorModel.methods.find(method => method.methodId === behaviorModel.entryMethodId);
    if (!entry) return this.finish({ kind: 'MODEL_ERROR', code: 'entry-method-missing' });
    let outcome: ExecutionOutcome;
    try {
      const finish = this.invoke(behaviorModel.entryMethodId, []);
      if (this.limited) return this.finish(this.limited);
      if (!finish) return this.finish({ kind: 'MODEL_ERROR', code: 'execution-incomplete' });
      outcome = finish.returned && finish.value !== undefined ? { kind: 'RETURNED', value: finish.value } : { kind: 'RETURNED' };
    } catch (error) {
      if (this.limited) return this.finish(this.limited);
      if (error instanceof ModelError) return this.finish({ kind: 'MODEL_ERROR', code: error.message });
      if (error instanceof UnstubbedBoundary) return this.finish({ kind: 'UNSTUBBED_BOUNDARY', callSiteId: error.callSiteId });
      if (error instanceof MissingBranchOverride) return this.finish({ kind: 'MISSING_BRANCH_OVERRIDE', controlNodeId: error.controlNodeId });
      if (error instanceof Thrown) return this.finish({ kind: 'THREW', errorType: error.errorType, ...(error.value !== undefined ? { value: error.value } : {}) });
      throw error;
    }
    return this.finish(outcome);
  }

  private get limits(): ExecutionLimits {
    return this.input.scenario.limits;
  }

  private get frame(): Frame {
    const frame = this.frames.at(-1);
    if (!frame) throw new ModelError('frame-missing');
    return frame;
  }

  private emit(event: Omit<TraceEvent, 'id' | 'seq'> & Record<string, unknown>): void {
    if (this.limited) return;
    this.seq += 1;
    this.events.push({ ...event, id: `event:${this.seq}`, seq: this.seq } as TraceEvent);
    if (Object.hasOwn(event, 'value')) this.outputBytes += JSON.stringify((event as { value?: unknown }).value ?? null).length;
    if (this.events.length >= this.limits.maxEvents) this.hitLimit('maxEvents');
    else if (this.outputBytes > this.limits.maxOutputBytes) this.hitLimit('maxOutputBytes');
  }

  private hitLimit(limit: keyof ExecutionLimits): void {
    if (this.limited) return;
    this.limited = { kind: 'LIMIT_REACHED', limit };
    this.seq += 1;
    this.events.push({ id: `event:${this.seq}`, seq: this.seq, kind: 'LIMIT_REACHED', methodId: this.frame.methodId });
  }

  private step(): boolean {
    if (this.limited) return false;
    this.steps += 1;
    if (this.steps > this.limits.maxSteps) { this.hitLimit('maxSteps'); return false; }
    return true;
  }

  private finish(outcome: ExecutionOutcome): ExecutionTrace {
    const coverage: ExecutionCoverage = { methodIds: [], controlNodeIds: [], controlEdgeIds: [], callSiteIds: [], relationIds: [] };
    const add = (items: string[], value: string | undefined): void => { if (value !== undefined && !items.includes(value)) items.push(value); };
    for (const event of this.events) {
      add(coverage.methodIds, event.methodId);
      add(coverage.controlNodeIds, (event as { controlNodeId?: string }).controlNodeId);
      add(coverage.controlEdgeIds, (event as { controlEdgeId?: string }).controlEdgeId);
      add(coverage.callSiteIds, (event as { callSiteId?: string }).callSiteId);
      add(coverage.relationIds, (event as { relationId?: string }).relationId);
    }
    return {
      kind: 'execution_trace', schemaVersion: 1, id: 'trace:scenario', snapshotId: this.input.scenario.snapshotId,
      semanticRevision: this.input.behaviorModel.semanticRevision, behaviorModelId: this.input.behaviorModel.id,
      scenarioId: this.input.scenario.id, origin: 'PYTHON_SEMANTIC_SURROGATE',
      events: this.events, outcome, coverage,
    };
  }

  private invoke(methodId: string, args: SafeValue[]): Finish | undefined {
    if (this.limited) return undefined;
    if (this.frames.length + 1 > this.limits.maxCallDepth) { this.hitLimit('maxCallDepth'); return undefined; }
    const method = this.input.behaviorModel.methods.find(candidate => candidate.methodId === methodId);
    if (!method) throw new ModelError(`unknown-method:${methodId}`);
    const frame: Frame = { methodId, parameterNames: method.parameterNames, args, locals: new Map() };
    method.parameterNames.forEach((name, index) => frame.locals.set(name, args[index] ?? null));
    this.frames.push(frame);
    this.emit({ kind: 'METHOD_ENTER', methodId });
    let finish: Finish | undefined;
    try {
      finish = this.execBody(method.body);
    } catch (error) {
      this.frames.pop();
      if (error instanceof Thrown && !this.limited) this.emit({ kind: 'METHOD_EXIT', methodId });
      throw error;
    }
    this.frames.pop();
    if (this.limited) return undefined;
    if (finish?.returned) {
      this.emit({ kind: 'RETURN', methodId, statementId: finish.statementId ?? '', ...(finish.value !== undefined ? { value: finish.value } : {}) });
      return finish;
    }
    this.emit({ kind: 'METHOD_EXIT', methodId });
    return finish ?? { returned: false, value: undefined };
  }

  private runFinally(scope: TryScope): void {
    if (!scope.finallyBody.length || this.limited) return;
    this.emit({ kind: 'FINALLY', methodId: this.frame.methodId, controlNodeId: scope.finallyBody[0].controlNodeId });
    this.execBody(scope.finallyBody);
  }

  private execBody(body: Statement[]): Finish | undefined {
    for (const statement of body) {
      const finish = this.execStatement(statement);
      if (finish || this.limited) return finish;
    }
    return undefined;
  }

  private execStatement(statement: Statement): Finish | undefined {
    switch (statement.kind) {
      case 'RETURN': {
        if (!this.step()) return undefined;
        const value = statement.value !== undefined ? this.evaluate(statement.value) : undefined;
        return { returned: true, value, statementId: statement.id };
      }
      case 'THROW': {
        if (!this.step()) return undefined;
        const value = statement.value !== undefined ? this.evaluate(statement.value) : undefined;
        this.emit({ kind: 'THROW', methodId: this.frame.methodId, statementId: statement.id, errorType: statement.errorType, ...(value !== undefined ? { value } : {}) });
        throw new Thrown(statement.errorType, value);
      }
      default: {
        if (!this.step()) return undefined;
        return this.execEffect(statement);
      }
    }
  }

  private execEffect(statement: Statement): Finish | undefined {
    switch (statement.kind) {
      case 'SET_LOCAL': {
        this.frame.locals.set(statement.name, this.evaluate(statement.value));
        return undefined;
      }
      case 'CALL':
        return this.execCall(statement);
      case 'IF': {
        const condition = this.truthy(this.evaluate(statement.condition));
        this.emit({ kind: 'CONDITION_EVALUATED', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, value: condition });
        this.emit({ kind: 'BRANCH_TAKEN', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, controlEdgeId: condition ? statement.trueEdgeId : statement.falseEdgeId });
        return this.execBody(condition ? statement.thenBody : statement.elseBody);
      }
      case 'SWITCH': {
        const selector = this.evaluate(statement.selector);
        const matched = statement.cases.find(entry => sameValue(entry.value, selector));
        const edgeId = matched ? matched.edgeId : statement.defaultCase.edgeId;
        this.emit({ kind: 'CONDITION_EVALUATED', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, value: selector });
        this.emit({ kind: 'BRANCH_TAKEN', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, controlEdgeId: edgeId });
        return this.execBody(matched ? matched.body : statement.defaultCase.body);
      }
      case 'LOOP':
        return this.execLoop(statement);
      case 'TRY':
        return this.execTry(statement);
      case 'SIDE_EFFECT': {
        this.emit({ kind: 'SIDE_EFFECT', methodId: this.frame.methodId, statementId: statement.id, ...(statement.payload !== undefined ? { value: statement.payload } : {}) });
        return undefined;
      }
      case 'OPAQUE_DECISION': {
        const override = this.input.scenario.branchOverrides.find(candidate => candidate.controlNodeId === statement.controlNodeId);
        if (!override) {
          this.emit({ kind: 'CONDITION_EVALUATED', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, value: null });
          throw new MissingBranchOverride(statement.controlNodeId);
        }
        const branch = statement.branches.find(candidate => candidate.edgeId === override.edgeId);
        if (!branch) throw new ModelError(`unknown-override-edge:${override.edgeId}`);
        this.emit({ kind: 'BRANCH_TAKEN', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId, controlEdgeId: override.edgeId });
        return this.execBody(branch.body);
      }
      case 'RETURN':
      case 'THROW':
        throw new ModelError('terminal-statement-misrouted');
    }
  }

  private execCall(statement: Statement & { kind: 'CALL' }): Finish | undefined {
    const args = statement.args.map(argument => this.evaluate(argument));
    if (statement.dispatch.kind === 'INTERNAL') {
      this.emit({ kind: 'CALL', methodId: this.frame.methodId, statementId: statement.id, callSiteId: statement.callSiteId, relationId: statement.dispatch.relationId });
      const finish = this.invoke(statement.dispatch.targetMethodId, args);
      if (this.limited || !finish) return undefined;
      if (statement.assignTo) this.frame.locals.set(statement.assignTo, finish.returned ? finish.value ?? null : null);
      return undefined;
    }
    this.emit({ kind: 'CALL', methodId: this.frame.methodId, statementId: statement.id, callSiteId: statement.callSiteId });
    const stub = this.resolveStub(statement.callSiteId);
    if (!stub) throw new UnstubbedBoundary(statement.callSiteId);
    this.emit({ kind: 'STUB_MATCHED', methodId: this.frame.methodId, callSiteId: statement.callSiteId, stubId: stub.id });
    if (stub.mode === 'THROW') {
      this.emit({ kind: 'THROW', methodId: this.frame.methodId, statementId: statement.id, errorType: stub.errorType, ...(stub.value !== undefined ? { value: stub.value } : {}) });
      throw new Thrown(stub.errorType, stub.value);
    }
    if (statement.assignTo) this.frame.locals.set(statement.assignTo, stub.value);
    return undefined;
  }

  private resolveStub(callSiteId: string): StubDefinition | undefined {
    const byId = new Map(this.input.stubs.map(stub => [stub.id, stub]));
    for (const stubId of this.input.scenario.stubIds) {
      const stub = byId.get(stubId);
      if (stub && stub.callSiteId === callSiteId) return stub;
    }
    return undefined;
  }

  private execLoop(statement: Statement & { kind: 'LOOP' }): Finish | undefined {
    const source = this.evaluate(statement.iterationSource);
    if (!Array.isArray(source)) throw new ModelError('loop-source-not-iterable');
    this.emit({ kind: 'LOOP_ENTER', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId });
    for (const [index, item] of source.entries()) {
      if (this.limited) return undefined;
      if (index >= this.limits.maxLoopIterations) { this.hitLimit('maxLoopIterations'); return undefined; }
      this.emit({ kind: 'LOOP_ITERATION', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId });
      if (statement.itemLocal) this.frame.locals.set(statement.itemLocal, item);
      const finish = this.execBody(statement.body);
      if (finish || this.limited) return finish;
    }
    this.emit({ kind: 'LOOP_EXIT', methodId: this.frame.methodId, controlNodeId: statement.controlNodeId });
    return undefined;
  }

  private execTry(statement: Statement & { kind: 'TRY' }): Finish | undefined {
    const scope: TryScope = { methodId: this.frame.methodId, catches: statement.catches, finallyBody: statement.finallyBody };
    let finish: Finish | undefined;
    let pending: Thrown | undefined;
    this.tryScopes.push(scope);
    try {
      finish = this.execBody(statement.tryBody);
    } catch (error) {
      if (!(error instanceof Thrown)) { this.tryScopes.pop(); throw error; }
      pending = error;
    }
    this.tryScopes.pop();
    if (pending && !this.limited) {
      const matched = this.matchCatch(scope, pending);
      try {
        if (!matched) throw pending;
        this.emit({ kind: 'CATCH', methodId: this.frame.methodId, controlNodeId: matched.controlNodeId });
        finish = this.execBody(matched.body);
      } catch (error) {
        if (!(error instanceof Thrown)) throw error;
        if (!this.limited) this.runFinally(scope);
        throw error;
      }
    }
    if (this.limited) return undefined;
    this.runFinally(scope);
    return finish;
  }

  private matchCatch(scope: TryScope, error: Thrown): TryScope['catches'][number] | undefined {
    return scope.catches.find(entry => {
      const node = this.nodeIndex.get(`${scope.methodId}:${entry.controlNodeId}`);
      return node?.kind === 'CATCH' && node.exceptionTypeFqn === error.errorType;
    });
  }

  private truthy(value: SafeValue): boolean {
    if (value === null || value === false || value === 0 || value === '') return false;
    return true;
  }

  private evaluate(expression: Expression): SafeValue {
    switch (expression.kind) {
      case 'LITERAL': return expression.value;
      case 'INPUT': return this.input.scenario.inputs[expression.name] ?? null;
      case 'ARGUMENT': return this.frame.args[expression.index] ?? null;
      case 'LOCAL': return this.frame.locals.get(expression.name) ?? null;
      case 'GET': {
        const target = this.evaluate(expression.target);
        if (isRecord(target)) return target[expression.key] ?? null;
        if (Array.isArray(target)) {
          const index = Number(expression.key);
          if (Number.isInteger(index)) return target[index] ?? null;
        }
        return null;
      }
      case 'UNARY': {
        const operand = this.evaluate(expression.operand);
        if (expression.operator === 'NOT') return !this.truthy(operand);
        if (expression.operator === 'NEGATE') {
          if (typeof operand !== 'number') throw new ModelError('negate-non-number');
          return -operand;
        }
        if (expression.operator === 'IS_NULL') return operand === null;
        return operand !== null;
      }
      case 'BINARY': {
        if (expression.operator === 'AND') return this.truthy(this.evaluate(expression.left)) && this.truthy(this.evaluate(expression.right));
        if (expression.operator === 'OR') return this.truthy(this.evaluate(expression.left)) || this.truthy(this.evaluate(expression.right));
        const left = this.evaluate(expression.left);
        const right = this.evaluate(expression.right);
        switch (expression.operator) {
          case 'EQ': return sameValue(left, right);
          case 'NE': return !sameValue(left, right);
          case 'LT': case 'LTE': case 'GT': case 'GTE': {
            if (typeof left !== 'number' || typeof right !== 'number') throw new ModelError('compare-non-number');
            if (expression.operator === 'LT') return left < right;
            if (expression.operator === 'LTE') return left <= right;
            if (expression.operator === 'GT') return left > right;
            return left >= right;
          }
          case 'ADD': case 'SUBTRACT': case 'MULTIPLY': case 'DIVIDE': {
            if (expression.operator === 'ADD' && (typeof left === 'string' || typeof right === 'string')) return `${String(left)}${String(right)}`;
            if (typeof left !== 'number' || typeof right !== 'number') throw new ModelError('arithmetic-non-number');
            if (expression.operator === 'ADD') return left + right;
            if (expression.operator === 'SUBTRACT') return left - right;
            if (expression.operator === 'MULTIPLY') return left * right;
            if (right === 0) throw new ModelError('divide-by-zero');
            return left / right;
          }
          case 'IN': {
            if (Array.isArray(right)) return right.some(item => sameValue(item, left));
            if (typeof right === 'string' && typeof left === 'string') return right.includes(left);
            throw new ModelError('in-non-container');
          }
        }
      }
    }
  }
}

export function runScenario(input: RunScenarioInput): ExecutionTrace {
  return new Runner(input).run();
}
