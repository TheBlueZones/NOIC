import { describe, expect, it } from 'vitest';
import { runScenario } from '@/lib/code-logic/scenario-runner';
import { validateCodeLogicArtifact, type ValidationContext } from '@/lib/code-logic/validate-code-logic';
import type {
  AnalysisSnapshot,
  BehaviorModel,
  ControlFlowEdge,
  ControlFlowNode,
  ExecutionLimits,
  ExecutionTrace,
  Scenario,
  Statement,
  StubDefinition,
} from '@/types/code-logic';

const LIMITS: ExecutionLimits = { maxSteps: 1_000, maxLoopIterations: 100, maxCallDepth: 10, maxEvents: 1_000, maxOutputBytes: 65_536 };

const SOURCE = { origin: 'SOURCE_FACT' as const, confidence: 1, evidenceIds: ['evidence:source'] };

type NodeInit = [kind: ControlFlowNode['kind'], extra?: Record<string, unknown>];
type EdgeInit = [kind: ControlFlowEdge['kind'], from: number, to: number, extra?: Record<string, unknown>];

function buildNodes(methodId: string, inits: NodeInit[]): ControlFlowNode[] {
  return inits.map(([kind, extra], index) => ({
    id: `node:${methodId}:${index + 2}`, kind, ordinal: index + 2, ...SOURCE, ...(extra ?? {}),
  }) as ControlFlowNode);
}

function buildEdges(methodId: string, inits: EdgeInit[]): ControlFlowEdge[] {
  return inits.map(([kind, from, to, extra], index) => ({
    id: `edge:${methodId}:${index + 1}`, kind, fromNodeId: `node:${methodId}:${from}`, toNodeId: `node:${methodId}:${to}`, ordinal: index + 1, ...SOURCE, ...(extra ?? {}),
  }) as ControlFlowEdge);
}

interface Fixture {
  context: ValidationContext;
  scenario: Scenario;
  validate: (trace: ExecutionTrace) => void;
}

/**
 * Builds a valid snapshot/behavior/scenario context from declarative per-method CFGs.
 * IDs follow a per-method convention: `node:1` is ENTRY, `node:2..N+1` are the declared
 * nodes in order, `node:N+2` is EXIT; edges are `edge:1..M` in declaration order.
 */
function buildFixture(options: {
  entry: string;
  methods: Record<string, { nodes: NodeInit[]; edges: EdgeInit[] }>;
  callSites?: Record<string, { id: string; caller: string; target?: string }>;
  behavior: Record<string, Statement[]>;
  overrides?: { controlNodeId: string; edgeId: string }[];
  stubs?: StubDefinition[];
  stubIds?: string[];
  inputs?: Record<string, string>;
  limits?: Partial<ExecutionLimits>;
}): Fixture {
  const methodIds = Object.keys(options.methods);
  const snapshot: AnalysisSnapshot = {
    kind: 'analysis_snapshot',
    schemaVersion: 1,
    id: 'snapshot:runner',
    analysisUnits: [{ id: 'unit:runner', name: 'runner', revision: 'r1' }],
    methods: methodIds.map(id => ({
      id, analysisUnitId: 'unit:runner', ownerClassFqn: 'example.Runner', methodName: id,
      normalizedJvmDescriptor: '()V', controlFlowGraphId: `cfg:${id}`, ...SOURCE,
    })),
    callSites: (() => {
      const perCaller = new Map<string, number>();
      return Object.values(options.callSites ?? {}).map(site => {
        const ordinal = perCaller.get(site.caller) ?? 0;
        perCaller.set(site.caller, ordinal + 1);
        return {
          id: site.id, callerMethodId: site.caller, ordinal, invocationKind: 'VIRTUAL' as const,
          declaredOwnerFqn: 'example.Dependency', methodName: site.id, normalizedJvmDescriptor: '()V', ...SOURCE,
        };
      });
    })(),
    relations: Object.values(options.callSites ?? {}).filter(site => site.target).map(site => ({
      id: `relation:${site.id}`, status: 'CONFIRMED' as const, callSiteId: site.id, targetMethodId: site.target!, ...SOURCE,
    })),
    evidence: [{
      kind: 'SOURCE_SPAN', id: 'evidence:source', origin: 'SOURCE_FACT',
      span: { analysisUnitId: 'unit:runner', relativePath: 'src/Runner.java', startLine: 1, startColumn: 1, endLine: 2, endColumn: 1 },
    }],
    controlFlowGraphs: methodIds.map(id => {
      const declared = options.methods[id];
      const declaredNodes = buildNodes(id, declared.nodes);
      const exitOrdinal = declaredNodes.length + 2;
      const entry: ControlFlowNode = { id: `node:${id}:1`, kind: 'ENTRY', ordinal: 1, ...SOURCE };
      const exit: ControlFlowNode = { id: `node:${id}:${exitOrdinal}`, kind: 'EXIT', ordinal: exitOrdinal, ...SOURCE };
      return {
        id: `cfg:${id}`, methodId: id, entryNodeId: entry.id, exitNodeId: exit.id,
        nodes: [entry, ...declaredNodes, exit],
        edges: buildEdges(id, declared.edges),
      };
    }),
    unresolvedLinks: [],
    completeness: { complete: true, truncations: [] },
  };
  const behaviorModel: BehaviorModel = {
    kind: 'behavior_model', schemaVersion: 1, id: 'behavior:runner', snapshotId: 'snapshot:runner',
    semanticRevision: 'BASE', entryMethodId: options.entry,
    methods: methodIds.map(id => ({ id: `bm:${id}`, methodId: id, parameterNames: [], body: options.behavior[id] })),
  };
  const scenario: Scenario = {
    kind: 'scenario', id: 'scenario:runner', snapshotId: 'snapshot:runner', behaviorModelId: 'behavior:runner',
    name: 'runner', inputs: options.inputs ?? {}, branchOverrides: options.overrides ?? [],
    stubIds: options.stubIds ?? (options.stubs ?? []).map(stub => stub.id), limits: { ...LIMITS, ...options.limits },
  };
  const context: ValidationContext = { snapshot, behaviorModel, scenarios: [scenario], stubs: options.stubs ?? [] };
  validateCodeLogicArtifact(snapshot);
  validateCodeLogicArtifact(behaviorModel, context);
  validateCodeLogicArtifact(scenario, context);
  return {
    context,
    scenario,
    validate: trace => validateCodeLogicArtifact(trace, context),
  };
}

function run(fixture: Fixture, stubs: StubDefinition[] = []): ExecutionTrace {
  return runScenario({
    snapshot: fixture.context.snapshot,
    behaviorModel: fixture.context.behaviorModel!,
    scenario: fixture.scenario,
    stubs,
  });
}

function kinds(trace: ExecutionTrace): string[] {
  return trace.events.map(event => event.kind);
}

describe('runScenario', () => {
  it('runs ordered method entry, internal call, and exits', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CALL', { callSiteId: 'cs:run' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3]],
        },
        helper: { nodes: [], edges: [['NEXT', 1, 2]] },
      },
      callSites: { run: { id: 'cs:run', caller: 'root', target: 'helper' } },
      behavior: {
        root: [{ id: 'st:run', kind: 'CALL', controlNodeId: 'node:root:2', callSiteId: 'cs:run', args: [], dispatch: { kind: 'INTERNAL', relationId: 'relation:cs:run', targetMethodId: 'helper' } }],
        helper: [],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'CALL', 'METHOD_ENTER', 'METHOD_EXIT', 'METHOD_EXIT']);
    expect(trace.events[2]).toMatchObject({ kind: 'METHOD_ENTER', methodId: 'helper' });
    expect(trace.events[3]).toMatchObject({ kind: 'METHOD_EXIT', methodId: 'helper' });
    expect(trace.outcome).toEqual({ kind: 'RETURNED' });
    expect(trace.origin).toBe('PYTHON_SEMANTIC_SURROGATE');
    expect(trace.events.map(event => event.seq)).toEqual([1, 2, 3, 4, 5]);
  });

  it('evaluates IF conditions and takes only the matching branch', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CONDITION'], ['BLOCK'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['TRUE', 2, 3], ['FALSE', 2, 4], ['NEXT', 3, 5], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:if', kind: 'IF', controlNodeId: 'node:root:2',
          condition: { kind: 'BINARY', operator: 'EQ', left: { kind: 'INPUT', name: 'flag' }, right: { kind: 'LITERAL', value: 'yes' } },
          trueEdgeId: 'edge:root:2', falseEdgeId: 'edge:root:3',
          thenBody: [{ id: 'st:then', kind: 'SET_LOCAL', controlNodeId: 'node:root:3', name: 'result', value: { kind: 'LITERAL', value: 'then' } }],
          elseBody: [{ id: 'st:else', kind: 'SET_LOCAL', controlNodeId: 'node:root:4', name: 'result', value: { kind: 'LITERAL', value: 'else' } }],
        }],
      },
      inputs: { flag: 'no' },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'CONDITION_EVALUATED', 'BRANCH_TAKEN', 'METHOD_EXIT']);
    expect(trace.events[1]).toMatchObject({ kind: 'CONDITION_EVALUATED', controlNodeId: 'node:root:2', value: false });
    expect(trace.events[2]).toMatchObject({ kind: 'BRANCH_TAKEN', controlNodeId: 'node:root:2', controlEdgeId: 'edge:root:3' });
    expect(trace.coverage.controlEdgeIds).toEqual(['edge:root:3']);
  });

  it('selects SWITCH cases by value and falls back to default', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CONDITION'], ['BLOCK'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['CASE', 2, 3, { caseValue: 'a' }], ['DEFAULT', 2, 4], ['NEXT', 3, 5], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:switch', kind: 'SWITCH', controlNodeId: 'node:root:2',
          selector: { kind: 'INPUT', name: 'task' },
          cases: [{ edgeId: 'edge:root:2', value: 'a', body: [{ id: 'st:case', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:3', effectKind: 'write' }] }],
          defaultCase: { edgeId: 'edge:root:3', body: [{ id: 'st:default', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:4', effectKind: 'write' }] },
        }],
      },
      inputs: { task: 'other' },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.events[2]).toMatchObject({ kind: 'BRANCH_TAKEN', controlNodeId: 'node:root:2', controlEdgeId: 'edge:root:3' });
    expect(trace.events[3]).toMatchObject({ kind: 'SIDE_EFFECT', statementId: 'st:default' });
  });

  it('runs loops for zero and two iterations and enforces maxLoopIterations', () => {
    const makeFixture = (items: unknown[], limits?: Partial<ExecutionLimits>): Fixture => buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['LOOP_HEAD'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['TRUE', 2, 3], ['BACK', 3, 2], ['FALSE', 2, 4]],
        },
      },
      behavior: {
        root: [{
          id: 'st:loop', kind: 'LOOP', controlNodeId: 'node:root:2',
          iterationSource: { kind: 'LITERAL', value: items as never },
          bodyEdgeId: 'edge:root:2', backEdgeId: 'edge:root:3', exitEdgeId: 'edge:root:4', itemLocal: 'item',
          body: [{ id: 'st:body', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:3', effectKind: 'write' }],
        }],
      },
      limits,
    });

    const emptyFixture = makeFixture([]);
    const empty = run(emptyFixture);
    emptyFixture.validate(empty);
    expect(kinds(empty)).toEqual(['METHOD_ENTER', 'LOOP_ENTER', 'LOOP_EXIT', 'METHOD_EXIT']);

    const twoFixture = makeFixture(['x', 'y']);
    const two = run(twoFixture);
    twoFixture.validate(two);
    expect(kinds(two)).toEqual([
      'METHOD_ENTER', 'LOOP_ENTER',
      'LOOP_ITERATION', 'SIDE_EFFECT',
      'LOOP_ITERATION', 'SIDE_EFFECT',
      'LOOP_EXIT', 'METHOD_EXIT',
    ]);
    expect(two.events.filter(event => event.kind === 'LOOP_ITERATION').every(event => 'controlNodeId' in event && event.controlNodeId === 'node:root:2')).toBe(true);

    const limitedFixture = makeFixture(['x', 'y', 'z'], { maxLoopIterations: 2 });
    const limited = run(limitedFixture);
    limitedFixture.validate(limited);
    expect(limited.outcome).toEqual({ kind: 'LIMIT_REACHED', limit: 'maxLoopIterations' });
    expect(limited.events.at(-1)).toMatchObject({ kind: 'LIMIT_REACHED' });
  });

  it('returns expression values computed from locals and operators', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: { root: { nodes: [], edges: [['NEXT', 1, 2]] } },
      behavior: {
        root: [
          { id: 'st:set', kind: 'SET_LOCAL', controlNodeId: 'node:root:2', name: 'total', value: { kind: 'BINARY', operator: 'ADD', left: { kind: 'LITERAL', value: 2 }, right: { kind: 'BINARY', operator: 'MULTIPLY', left: { kind: 'LITERAL', value: 3 }, right: { kind: 'LITERAL', value: 4 } } } },
          { id: 'st:return', kind: 'RETURN', controlNodeId: 'node:root:2', value: { kind: 'GET', target: { kind: 'LITERAL', value: { total: 14 } }, key: 'total' } },
        ],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.events.at(-1)).toMatchObject({ kind: 'RETURN', statementId: 'st:return', value: 14 });
    expect(trace.outcome).toEqual({ kind: 'RETURNED', value: 14 });
  });

  it('propagates throws through catch and finally and reports uncaught errors', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['THROW'], ['CATCH', { exceptionTypeFqn: 'example.Failure' }], ['FINALLY'], ['BLOCK']],
          edges: [
            ['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.Failure' }],
            ['FINALLY', 4, 5], ['NEXT', 5, 6], ['NEXT', 6, 7],
          ],
        },
      },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:root:3', errorType: 'example.Failure', value: { kind: 'LITERAL', value: 'boom' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [{ id: 'st:handle', kind: 'SET_LOCAL', controlNodeId: 'node:root:4', name: 'handled', value: { kind: 'LITERAL', value: true } }] }],
          finallyBody: [{ id: 'st:finally', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:5', effectKind: 'cleanup' }],
        }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'THROW', 'CATCH', 'FINALLY', 'SIDE_EFFECT', 'METHOD_EXIT']);
    expect(trace.events[1]).toMatchObject({ kind: 'THROW', statementId: 'st:throw', value: 'boom' });
    expect(trace.events[2]).toMatchObject({ kind: 'CATCH', controlNodeId: 'node:root:4' });
    expect(trace.events[3]).toMatchObject({ kind: 'FINALLY', controlNodeId: 'node:root:5' });
    expect(trace.outcome).toEqual({ kind: 'RETURNED' });
  });

  it('fails with THREW when no catch matches the error type', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['THROW'], ['CATCH', { exceptionTypeFqn: 'example.Other' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.Other' }], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:root:3', errorType: 'example.Failure', value: { kind: 'LITERAL', value: 'boom' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [] }],
          finallyBody: [],
        }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.outcome).toEqual({ kind: 'THREW', errorType: 'example.Failure', value: 'boom' });
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'THROW', 'METHOD_EXIT']);
  });

  it('matches stubs by exact callSiteId and records STUB_MATCHED with the stub value', () => {
    const stub: StubDefinition = { kind: 'stub_definition', id: 'stub:remote', callSiteId: 'cs:remote', mode: 'RETURN', value: { orderId: '42' } };
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CALL', { callSiteId: 'cs:remote' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3]],
        },
      },
      callSites: { remote: { id: 'cs:remote', caller: 'root' } },
      behavior: {
        root: [
          { id: 'st:call', kind: 'CALL', controlNodeId: 'node:root:2', callSiteId: 'cs:remote', args: [], assignTo: 'response', dispatch: { kind: 'EXTERNAL' } },
          { id: 'st:return', kind: 'RETURN', controlNodeId: 'node:root:2', value: { kind: 'GET', target: { kind: 'LOCAL', name: 'response' }, key: 'orderId' } },
        ],
      },
      stubs: [stub],
    });

    const trace = run(fixture, [stub]);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'CALL', 'STUB_MATCHED', 'RETURN']);
    expect(trace.events[2]).toMatchObject({ kind: 'STUB_MATCHED', callSiteId: 'cs:remote', stubId: 'stub:remote' });
    expect(trace.outcome).toEqual({ kind: 'RETURNED', value: '42' });
  });

  it('fails as UNSTUBBED_BOUNDARY on an unmatched external call', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CALL', { callSiteId: 'cs:remote' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3]],
        },
      },
      callSites: { remote: { id: 'cs:remote', caller: 'root' } },
      behavior: {
        root: [{ id: 'st:call', kind: 'CALL', controlNodeId: 'node:root:2', callSiteId: 'cs:remote', args: [], dispatch: { kind: 'EXTERNAL' } }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.outcome).toEqual({ kind: 'UNSTUBBED_BOUNDARY', callSiteId: 'cs:remote' });
    expect(trace.events.at(-1)).toMatchObject({ kind: 'CALL', callSiteId: 'cs:remote' });
  });

  it('throws from THROW stubs through the caller catch path', () => {
    const stub: StubDefinition = { kind: 'stub_definition', id: 'stub:remote', callSiteId: 'cs:remote', mode: 'THROW', errorType: 'example.RemoteFailure', value: 'down' };
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['CALL', { callSiteId: 'cs:remote' }], ['CATCH', { exceptionTypeFqn: 'example.RemoteFailure' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.RemoteFailure' }], ['NEXT', 4, 5]],
        },
      },
      callSites: { remote: { id: 'cs:remote', caller: 'root' } },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:call', kind: 'CALL', controlNodeId: 'node:root:3', callSiteId: 'cs:remote', args: [], dispatch: { kind: 'EXTERNAL' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [{ id: 'st:handle', kind: 'SET_LOCAL', controlNodeId: 'node:root:4', name: 'recovered', value: { kind: 'LITERAL', value: true } }] }],
          finallyBody: [],
        }],
      },
      stubs: [stub],
    });

    const trace = run(fixture, [stub]);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'CALL', 'STUB_MATCHED', 'THROW', 'CATCH', 'METHOD_EXIT']);
    expect(trace.events[3]).toMatchObject({ kind: 'THROW', statementId: 'st:call', value: 'down' });
    expect(trace.outcome).toEqual({ kind: 'RETURNED' });
  });

  it('takes opaque branches only through scenario overrides', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['OPAQUE_DECISION', { reason: 'unknown dispatch' }], ['BLOCK'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3], ['NEXT', 2, 4], ['NEXT', 3, 5], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:opaque', kind: 'OPAQUE_DECISION', controlNodeId: 'node:root:2',
          branches: [
            { edgeId: 'edge:root:2', body: [{ id: 'st:branch-a', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:3', effectKind: 'a' }] },
            { edgeId: 'edge:root:3', body: [{ id: 'st:branch-b', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:4', effectKind: 'b' }] },
          ],
        }],
      },
      overrides: [{ controlNodeId: 'node:root:2', edgeId: 'edge:root:3' }],
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.events[1]).toMatchObject({ kind: 'BRANCH_TAKEN', controlNodeId: 'node:root:2', controlEdgeId: 'edge:root:3' });
    expect(trace.events[2]).toMatchObject({ kind: 'SIDE_EFFECT', statementId: 'st:branch-b' });

    const missingFixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['OPAQUE_DECISION', { reason: 'unknown dispatch' }], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3], ['NEXT', 3, 4]],
        },
      },
      behavior: {
        root: [{ id: 'st:opaque', kind: 'OPAQUE_DECISION', controlNodeId: 'node:root:2', branches: [{ edgeId: 'edge:root:2', body: [] }] }],
      },
    });
    const missing = run(missingFixture);
    missingFixture.validate(missing);
    expect(missing.outcome).toEqual({ kind: 'MISSING_BRANCH_OVERRIDE', controlNodeId: 'node:root:2' });
    expect(missing.events.at(-1)).toMatchObject({ kind: 'CONDITION_EVALUATED', controlNodeId: 'node:root:2' });
  });

  it('enforces maxSteps and maxCallDepth limits with LIMIT_REACHED outcomes', () => {
    const stepsFixture = buildFixture({
      entry: 'root',
      methods: { root: { nodes: [['BLOCK']], edges: [['NEXT', 1, 2], ['NEXT', 2, 3]] } },
      behavior: {
        root: [
          { id: 'st:a', kind: 'SET_LOCAL', controlNodeId: 'node:root:2', name: 'a', value: { kind: 'LITERAL', value: 1 } },
          { id: 'st:b', kind: 'SET_LOCAL', controlNodeId: 'node:root:2', name: 'b', value: { kind: 'LITERAL', value: 2 } },
          { id: 'st:c', kind: 'SET_LOCAL', controlNodeId: 'node:root:2', name: 'c', value: { kind: 'LITERAL', value: 3 } },
        ],
      },
      limits: { maxSteps: 2 },
    });
    const steps = run(stepsFixture);
    stepsFixture.validate(steps);
    expect(steps.outcome).toEqual({ kind: 'LIMIT_REACHED', limit: 'maxSteps' });
    expect(steps.events.at(-1)).toMatchObject({ kind: 'LIMIT_REACHED' });

    const depthFixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CALL', { callSiteId: 'cs:self' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3]],
        },
      },
      callSites: { self: { id: 'cs:self', caller: 'root', target: 'root' } },
      behavior: {
        root: [{ id: 'st:recurse', kind: 'CALL', controlNodeId: 'node:root:2', callSiteId: 'cs:self', args: [], dispatch: { kind: 'INTERNAL', relationId: 'relation:cs:self', targetMethodId: 'root' } }],
      },
      limits: { maxCallDepth: 3 },
    });
    const depth = run(depthFixture);
    depthFixture.validate(depth);
    expect(depth.outcome).toEqual({ kind: 'LIMIT_REACHED', limit: 'maxCallDepth' });
    expect(depth.events.filter(event => event.kind === 'METHOD_ENTER')).toHaveLength(3);
  });

  it('enforces maxEvents', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: { root: { nodes: [], edges: [['NEXT', 1, 2]] } },
      behavior: { root: [] },
      limits: { maxEvents: 1 },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.outcome).toEqual({ kind: 'LIMIT_REACHED', limit: 'maxEvents' });
    expect(trace.events).toHaveLength(2);
    expect(trace.events[1]).toMatchObject({ kind: 'LIMIT_REACHED' });
  });

  it('is deterministic for the same model, scenario, and stubs', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CONDITION'], ['BLOCK'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['TRUE', 2, 3], ['FALSE', 2, 4], ['NEXT', 3, 5], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:if', kind: 'IF', controlNodeId: 'node:root:2',
          condition: { kind: 'UNARY', operator: 'NOT', operand: { kind: 'LITERAL', value: false } },
          trueEdgeId: 'edge:root:2', falseEdgeId: 'edge:root:3',
          thenBody: [{ id: 'st:then', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:3', effectKind: 'write' }],
          elseBody: [],
        }],
      },
    });
    const input = {
      snapshot: fixture.context.snapshot,
      behaviorModel: fixture.context.behaviorModel!,
      scenario: fixture.scenario,
      stubs: [] as StubDefinition[],
    };

    const first = runScenario(input);
    const second = runScenario(input);

    expect(second).toEqual(first);
    expect(first.events[2]).toMatchObject({ kind: 'BRANCH_TAKEN', controlEdgeId: 'edge:root:2' });
  });

  it('runs finally when the throw matches no catch', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['THROW'], ['CATCH', { exceptionTypeFqn: 'example.Other' }], ['FINALLY'], ['BLOCK']],
          edges: [
            ['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.Other' }],
            ['FINALLY', 4, 5], ['NEXT', 5, 6], ['NEXT', 6, 7],
          ],
        },
      },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:root:3', errorType: 'example.Failure', value: { kind: 'LITERAL', value: 'boom' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [] }],
          finallyBody: [{ id: 'st:finally', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:5', effectKind: 'cleanup' }],
        }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'THROW', 'FINALLY', 'SIDE_EFFECT', 'METHOD_EXIT']);
    expect(trace.outcome).toEqual({ kind: 'THREW', errorType: 'example.Failure', value: 'boom' });
  });

  it('runs finally when the catch handler throws again', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['THROW'], ['CATCH', { exceptionTypeFqn: 'example.Failure' }], ['FINALLY'], ['BLOCK']],
          edges: [
            ['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.Failure' }],
            ['FINALLY', 4, 5], ['NEXT', 5, 6], ['NEXT', 6, 7],
          ],
        },
      },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:root:3', errorType: 'example.Failure', value: { kind: 'LITERAL', value: 'first' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [{ id: 'st:rethrow', kind: 'THROW', controlNodeId: 'node:root:4', errorType: 'example.Secondary', value: { kind: 'LITERAL', value: 'second' } }] }],
          finallyBody: [{ id: 'st:finally', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:5', effectKind: 'cleanup' }],
        }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'THROW', 'CATCH', 'THROW', 'FINALLY', 'SIDE_EFFECT', 'METHOD_EXIT']);
    expect(trace.outcome).toEqual({ kind: 'THREW', errorType: 'example.Secondary', value: 'second' });
  });

  it('exits the callee frame when a throw crosses a method boundary', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['CALL', { callSiteId: 'cs:run' }], ['CATCH', { exceptionTypeFqn: 'example.Failure' }]],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.Failure' }], ['NEXT', 4, 5]],
        },
        helper: {
          nodes: [['THROW']],
          edges: [['NEXT', 1, 2], ['NEXT', 2, 3]],
        },
      },
      callSites: { run: { id: 'cs:run', caller: 'root', target: 'helper' } },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:call', kind: 'CALL', controlNodeId: 'node:root:3', callSiteId: 'cs:run', args: [], dispatch: { kind: 'INTERNAL', relationId: 'relation:cs:run', targetMethodId: 'helper' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [{ id: 'st:handle', kind: 'SET_LOCAL', controlNodeId: 'node:root:4', name: 'recovered', value: { kind: 'LITERAL', value: true } }] }],
          finallyBody: [],
        }],
        helper: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:helper:2', errorType: 'example.Failure', value: { kind: 'LITERAL', value: 'boom' } }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'CALL', 'METHOD_ENTER', 'THROW', 'METHOD_EXIT', 'CATCH', 'METHOD_EXIT']);
    expect(trace.events[3]).toMatchObject({ kind: 'THROW', methodId: 'helper', errorType: 'example.Failure' });
    expect(trace.events[4]).toMatchObject({ kind: 'METHOD_EXIT', methodId: 'helper' });
    expect(trace.outcome).toEqual({ kind: 'RETURNED' });
  });

  it('keeps LIMIT_REACHED as the terminal event when a limit trips between a condition and its branch', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['CONDITION'], ['BLOCK'], ['BLOCK']],
          edges: [['NEXT', 1, 2], ['TRUE', 2, 3], ['FALSE', 2, 4], ['NEXT', 3, 5], ['NEXT', 4, 5]],
        },
      },
      behavior: {
        root: [{
          id: 'st:if', kind: 'IF', controlNodeId: 'node:root:2',
          condition: { kind: 'LITERAL', value: true },
          trueEdgeId: 'edge:root:2', falseEdgeId: 'edge:root:3',
          thenBody: [{ id: 'st:then', kind: 'SIDE_EFFECT', controlNodeId: 'node:root:3', effectKind: 'write' }],
          elseBody: [],
        }],
      },
      limits: { maxEvents: 2 },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(trace.outcome).toEqual({ kind: 'LIMIT_REACHED', limit: 'maxEvents' });
    expect(trace.events.at(-1)).toMatchObject({ kind: 'LIMIT_REACHED' });
    expect(trace.events.map(event => event.kind)).toEqual(['METHOD_ENTER', 'CONDITION_EVALUATED', 'LIMIT_REACHED']);
  });

  it('replaces the pending error when finally throws, without rerunning finally', () => {
    const fixture = buildFixture({
      entry: 'root',
      methods: {
        root: {
          nodes: [['TRY'], ['THROW'], ['CATCH', { exceptionTypeFqn: 'example.First' }], ['FINALLY'], ['BLOCK']],
          edges: [
            ['NEXT', 1, 2], ['NEXT', 2, 3], ['EXCEPTION', 3, 4, { exceptionTypeFqn: 'example.First' }],
            ['FINALLY', 4, 5], ['NEXT', 5, 6], ['NEXT', 6, 7],
          ],
        },
      },
      behavior: {
        root: [{
          id: 'st:try', kind: 'TRY', controlNodeId: 'node:root:2',
          tryBody: [{ id: 'st:throw', kind: 'THROW', controlNodeId: 'node:root:3', errorType: 'example.First', value: { kind: 'LITERAL', value: 'first' } }],
          catches: [{ controlNodeId: 'node:root:4', body: [{ id: 'st:handle', kind: 'SET_LOCAL', controlNodeId: 'node:root:4', name: 'handled', value: { kind: 'LITERAL', value: true } }] }],
          finallyBody: [{ id: 'st:finally-throw', kind: 'THROW', controlNodeId: 'node:root:5', errorType: 'example.Second', value: { kind: 'LITERAL', value: 'second' } }],
        }],
      },
    });

    const trace = run(fixture);

    fixture.validate(trace);
    expect(kinds(trace)).toEqual(['METHOD_ENTER', 'THROW', 'CATCH', 'FINALLY', 'THROW', 'METHOD_EXIT']);
    expect(trace.events.filter(event => event.kind === 'FINALLY')).toHaveLength(1);
    expect(trace.outcome).toEqual({ kind: 'THREW', errorType: 'example.Second', value: 'second' });
  });
});
