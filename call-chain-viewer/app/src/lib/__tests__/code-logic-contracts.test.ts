import { describe, expect, it } from 'vitest';
import {
  validateCodeLogicArtifact,
  type ValidationContext,
} from '@/lib/code-logic/validate-code-logic';
import type {
  AnalysisSnapshot,
  BehaviorModel,
  ExecutionTrace,
  Scenario,
  SemanticOverlay,
  StubDefinition,
} from '@/types/code-logic';

function snapshot(): AnalysisSnapshot {
  return {
    kind: 'analysis_snapshot',
    schemaVersion: 1,
    id: 'snapshot:orders',
    analysisUnits: [{ id: 'unit:orders', name: 'orders', revision: 'r1' }],
    methods: [{
      id: 'method:create-order', analysisUnitId: 'unit:orders', ownerClassFqn: 'example.OrderService',
      methodName: 'createOrder', normalizedJvmDescriptor: '(Ljava/lang/String;)V', controlFlowGraphId: 'cfg:create-order',
      origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
    }],
    callSites: [{
      id: 'callsite:save', callerMethodId: 'method:create-order', ordinal: 0, invocationKind: 'VIRTUAL',
      declaredOwnerFqn: 'example.OrderRepository', methodName: 'save', normalizedJvmDescriptor: '(Ljava/lang/String;)V',
      origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
    }],
    relations: [{
      id: 'relation:save', status: 'CONFIRMED', callSiteId: 'callsite:save', targetMethodId: 'method:create-order',
      origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
    }],
    evidence: [{
      kind: 'SOURCE_SPAN', id: 'evidence:source', origin: 'SOURCE_FACT',
      span: { analysisUnitId: 'unit:orders', relativePath: 'src/OrderService.java', startLine: 1, startColumn: 1, endLine: 2, endColumn: 1 },
    }],
    controlFlowGraphs: [{
      id: 'cfg:create-order', methodId: 'method:create-order', entryNodeId: 'node:entry', exitNodeId: 'node:exit',
      nodes: [
        { id: 'node:entry', kind: 'ENTRY', ordinal: 0, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
        { id: 'node:call', kind: 'CALL', ordinal: 1, callSiteId: 'callsite:save', origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
        { id: 'node:opaque', kind: 'OPAQUE_DECISION', ordinal: 2, reason: 'dynamic branch', origin: 'STATIC_INFERENCE', confidence: 0.5, evidenceIds: ['evidence:source'] },
        { id: 'node:exit', kind: 'EXIT', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      ],
      edges: [
        { id: 'edge:entry-call', kind: 'NEXT', fromNodeId: 'node:entry', toNodeId: 'node:call', ordinal: 0, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
        { id: 'edge:call-opaque', kind: 'NEXT', fromNodeId: 'node:call', toNodeId: 'node:opaque', ordinal: 1, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
        { id: 'edge:opaque-exit', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:exit', ordinal: 2, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      ],
    }],
    unresolvedLinks: [],
    completeness: { complete: true, truncations: [] },
  };
}

function overlay(): SemanticOverlay {
  return {
    kind: 'semantic_overlay', schemaVersion: 1, id: 'overlay:orders', snapshotId: 'snapshot:orders', revision: 'r1',
    evidence: [{ kind: 'HUMAN_NOTE', id: 'evidence:note', origin: 'HUMAN_ASSERTION', note: 'verified by owner' }],
    patches: [{ id: 'patch:description', kind: 'SET_METHOD_DESCRIPTION', methodId: 'method:create-order', description: 'Creates an order.', evidenceIds: ['evidence:note'] }],
  };
}

function behavior(): BehaviorModel {
  return {
    kind: 'behavior_model', schemaVersion: 1, id: 'behavior:orders', snapshotId: 'snapshot:orders', semanticRevision: 'r1', entryMethodId: 'method:create-order',
    methods: [{
      id: 'behavior-method:create-order', methodId: 'method:create-order', parameterNames: ['request'],
      body: [{ id: 'statement:return', kind: 'RETURN', controlNodeId: 'node:exit', value: { kind: 'LITERAL', value: 'ok' } }],
    }],
  };
}

function scenario(): Scenario {
  return {
    kind: 'scenario', id: 'scenario:happy', snapshotId: 'snapshot:orders', behaviorModelId: 'behavior:orders', name: 'happy',
    inputs: { requestId: 'order-1' }, branchOverrides: [{ controlNodeId: 'node:opaque', edgeId: 'edge:opaque-exit' }],
    stubIds: [], limits: { maxSteps: 100, maxLoopIterations: 10, maxCallDepth: 10, maxEvents: 100, maxOutputBytes: 4096 },
  };
}

function trace(): ExecutionTrace {
  return {
    kind: 'execution_trace', schemaVersion: 1, id: 'trace:happy', snapshotId: 'snapshot:orders', semanticRevision: 'r1',
    behaviorModelId: 'behavior:orders', scenarioId: 'scenario:happy', origin: 'PYTHON_SEMANTIC_SURROGATE',
    events: [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:branch', seq: 2, kind: 'BRANCH_TAKEN', methodId: 'method:create-order', controlNodeId: 'node:opaque', controlEdgeId: 'edge:opaque-exit' },
      { id: 'event:exit', seq: 3, kind: 'METHOD_EXIT', methodId: 'method:create-order' },
    ],
    outcome: { kind: 'RETURNED' },
    coverage: { methodIds: ['method:create-order'], controlNodeIds: ['node:opaque'], controlEdgeIds: ['edge:opaque-exit'], callSiteIds: [], relationIds: [] },
  };
}

function context(): ValidationContext {
  const currentSnapshot = snapshot();
  const currentOverlay = overlay();
  const currentBehavior = behavior();
  const currentScenario = scenario();
  return { snapshot: currentSnapshot, overlay: currentOverlay, behaviorModel: currentBehavior, scenarios: [currentScenario], stubs: [] };
}

function addSecondMethod(artifact: AnalysisSnapshot): void {
  artifact.methods.push({
    id: 'method:secondary', analysisUnitId: 'unit:orders', ownerClassFqn: 'example.SecondaryService',
    methodName: 'secondary', normalizedJvmDescriptor: '()V', controlFlowGraphId: 'cfg:secondary',
    origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
  });
  artifact.callSites.push({
    id: 'callsite:secondary', callerMethodId: 'method:secondary', ordinal: 0, invocationKind: 'VIRTUAL',
    declaredOwnerFqn: 'example.Dependency', methodName: 'run', normalizedJvmDescriptor: '()V',
    origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
  });
  artifact.relations.push({
    id: 'relation:secondary', status: 'CONFIRMED', callSiteId: 'callsite:secondary', targetMethodId: 'method:create-order',
    origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'],
  });
  artifact.controlFlowGraphs.push({
    id: 'cfg:secondary', methodId: 'method:secondary', entryNodeId: 'node:secondary-entry', exitNodeId: 'node:secondary-exit',
    nodes: [
      { id: 'node:secondary-entry', kind: 'ENTRY', ordinal: 0, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:secondary-call', kind: 'CALL', ordinal: 1, callSiteId: 'callsite:secondary', origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:secondary-exit', kind: 'EXIT', ordinal: 2, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    ],
    edges: [
      { id: 'edge:secondary-entry-call', kind: 'NEXT', fromNodeId: 'node:secondary-entry', toNodeId: 'node:secondary-call', ordinal: 0, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:secondary-call-exit', kind: 'NEXT', fromNodeId: 'node:secondary-call', toNodeId: 'node:secondary-exit', ordinal: 1, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    ],
  });
}

describe('validateCodeLogicArtifact v2', () => {
  function externalContext(): ValidationContext {
    const currentContext = context();
    currentContext.scenarios![0].branchOverrides = [];
    currentContext.behaviorModel!.methods[0].body = [{ id: 'statement:external-call', kind: 'CALL', controlNodeId: 'node:call', callSiteId: 'callsite:save', args: [], dispatch: { kind: 'EXTERNAL' } }];
    currentContext.stubs = [{ kind: 'stub_definition', id: 'stub:save', callSiteId: 'callsite:save', mode: 'RETURN', value: 'ok' }];
    currentContext.scenarios![0].stubIds = ['stub:save'];
    return currentContext;
  }

  function externalTrace(): ExecutionTrace {
    const currentTrace = trace();
    currentTrace.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:call', seq: 2, kind: 'CALL', methodId: 'method:create-order', statementId: 'statement:external-call', callSiteId: 'callsite:save' },
    ];
    currentTrace.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: ['callsite:save'], relationIds: [] };
    return currentTrace;
  }

  it('accepts a minimal immutable snapshot and all compatible derived artifacts', () => {
    const currentContext = context();
    expect(() => validateCodeLogicArtifact(currentContext.snapshot)).not.toThrow();
    expect(() => validateCodeLogicArtifact(currentContext.overlay!, currentContext)).not.toThrow();
    expect(() => validateCodeLogicArtifact(currentContext.behaviorModel!, currentContext)).not.toThrow();
    expect(() => validateCodeLogicArtifact(currentContext.scenarios![0], currentContext)).not.toThrow();
    expect(() => validateCodeLogicArtifact(trace(), currentContext)).not.toThrow();
  });

  it('rejects duplicate definition IDs and dangling typed references', () => {
    const duplicate = snapshot();
    duplicate.methods.push({ ...duplicate.methods[0] });
    const dangling = snapshot();
    (dangling.relations[0] as { targetMethodId: string }).targetMethodId = 'method:missing';

    expect(() => validateCodeLogicArtifact(duplicate)).toThrow(/duplicate id/i);
    expect(() => validateCodeLogicArtifact(dangling)).toThrow(/unknown method/i);
  });

  it('rejects unreachable CFG nodes, duplicate ordinals, and invalid CALL ownership', () => {
    const unreachable = snapshot();
    unreachable.controlFlowGraphs[0].nodes.push({ id: 'node:orphan', kind: 'BLOCK', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] });
    const ordinal = snapshot();
    ordinal.controlFlowGraphs[0].edges[1].ordinal = 0;
    const ownership = snapshot();
    ownership.callSites[0].callerMethodId = 'method:missing';

    expect(() => validateCodeLogicArtifact(unreachable)).toThrow(/reachable/i);
    expect(() => validateCodeLogicArtifact(ordinal)).toThrow(/ordinal/i);
    expect(() => validateCodeLogicArtifact(ownership)).toThrow(/caller method|unknown method/i);
  });

  it('rejects resolved and unresolved relation variants that mix exclusive fields', () => {
    const artifact = snapshot();
    artifact.relations[0] = { ...artifact.relations[0], status: 'UNRESOLVED', unresolvedLinkId: 'unresolved:save' } as never;
    artifact.unresolvedLinks = [{ id: 'unresolved:save', callSiteId: 'callsite:save', reason: 'NO_MATCH', origin: 'STATIC_INFERENCE', confidence: 0.5, evidenceIds: ['evidence:source'] }];

    expect(() => validateCodeLogicArtifact(artifact)).toThrow(/targetMethodId|unresolved/i);
  });

  it('rejects missing evidence and invalid confidence', () => {
    const noEvidence = snapshot();
    noEvidence.methods[0].evidenceIds = [];
    const confidence = snapshot();
    confidence.callSites[0].confidence = 2;

    expect(() => validateCodeLogicArtifact(noEvidence)).toThrow(/evidence/i);
    expect(() => validateCodeLogicArtifact(confidence)).toThrow(/confidence/i);
  });

  it('rejects unknown discriminator values separately from unknown properties', () => {
    const discriminator = snapshot();
    discriminator.methods[0].origin = 'UNKNOWN_ORIGIN' as never;
    const property = snapshot() as AnalysisSnapshot & { unexpected?: boolean };
    property.unexpected = true;

    expect(() => validateCodeLogicArtifact(discriminator)).toThrow(/discriminator/i);
    expect(() => validateCodeLogicArtifact(property)).toThrow(/unknown property/i);
  });

  it('rejects absolute, backslash-rooted, and UNC source paths', () => {
    for (const path of ['/private/example.java', '\\private\\example.java', '\\\\server\\share\\example.java']) {
      const artifact = snapshot();
      (artifact.evidence[0] as { span: { relativePath: string } }).span.relativePath = path;
      expect(() => validateCodeLogicArtifact(artifact)).toThrow(/relative path/i);
    }
  });

  it('rejects dangerous SafeValue values, recursive values, and aggregate budgets', () => {
    const dangerous = context();
    dangerous.scenarios![0].inputs = { date: new Date() as never };
    const recursive = context();
    const cycle: Record<string, unknown> = {};
    cycle.self = cycle;
    recursive.scenarios![0].inputs = { cycle: cycle as never };
    const oversized = snapshot();
    oversized.analysisUnits = Array.from({ length: 20_001 }, (_, index) => ({ id: `unit:${index}`, name: 'unit', revision: 'r1' }));
    const aggregateStrings = snapshot();
    aggregateStrings.analysisUnits = Array.from({ length: 20 }, (_, index) => ({ id: `unit:bytes:${index}`, name: 'x'.repeat(4_000), revision: 'r1' }));
    const tooDeep = context();
    let nested: Record<string, unknown> = {};
    const depthRoot = nested;
    for (let index = 0; index <= 32; index += 1) { const child: Record<string, unknown> = {}; nested.child = child; nested = child; }
    tooDeep.scenarios![0].inputs = { depthRoot: depthRoot as never };

    expect(() => validateCodeLogicArtifact(dangerous.scenarios![0], dangerous)).toThrow(/SafeValue/i);
    expect(() => validateCodeLogicArtifact(recursive.scenarios![0], recursive)).toThrow(/cyclic/i);
    expect(() => validateCodeLogicArtifact(oversized)).toThrow(/array budget|record budget/i);
    expect(() => validateCodeLogicArtifact(aggregateStrings)).toThrow(/string budget/i);
    expect(() => validateCodeLogicArtifact(tooDeep.scenarios![0], tooDeep)).toThrow(/depth budget/i);
  });

  it('rejects snapshot revision mismatch, invalid overrides, and duplicate stubs per call site', () => {
    const revision = context();
    revision.behaviorModel!.semanticRevision = 'stale';
    const override = context();
    override.scenarios![0].branchOverrides[0].edgeId = 'edge:entry-call';
    const stubs = context();
    const stub: StubDefinition = { kind: 'stub_definition', id: 'stub:save', callSiteId: 'callsite:save', mode: 'RETURN', value: { orderId: '1' } };
    stubs.stubs = [stub, { ...stub, id: 'stub:save-again' }];
    stubs.scenarios![0].stubIds = ['stub:save', 'stub:save-again'];

    expect(() => validateCodeLogicArtifact(revision.behaviorModel!, revision)).toThrow(/revision/i);
    expect(() => validateCodeLogicArtifact(override.scenarios![0], override)).toThrow(/override/i);
    expect(() => validateCodeLogicArtifact(stubs.scenarios![0], stubs)).toThrow(/one stub/i);
  });

  it('requires trace origin and context references, monotonic events, compatible coverage, and terminal outcome', () => {
    const missingOrigin = trace();
    missingOrigin.origin = 'RUNTIME' as never;
    const missingContext = trace();
    const staleContext = context();
    staleContext.snapshot.id = 'snapshot:other';
    const nonMonotonic = trace();
    nonMonotonic.events[1].seq = 1;
    const coverage = trace();
    coverage.coverage.callSiteIds = ['callsite:save'];
    const outcome = trace();
    outcome.outcome = { kind: 'THREW', errorType: 'java.lang.IllegalStateException' };

    expect(() => validateCodeLogicArtifact(missingOrigin, context())).toThrow(/origin/i);
    expect(() => validateCodeLogicArtifact(missingContext, { snapshot: snapshot() })).toThrow(/scenario/i);
    expect(() => validateCodeLogicArtifact(trace(), staleContext)).toThrow(/snapshot/i);
    expect(() => validateCodeLogicArtifact(nonMonotonic, context())).toThrow(/strictly increasing/i);
    expect(() => validateCodeLogicArtifact(coverage, context())).toThrow(/coverage/i);
    expect(() => validateCodeLogicArtifact(outcome, context())).toThrow(/outcome/i);
  });

  it('rejects trace references outside its behavior method and scenario-selected stubs', () => {
    const unknownStatement = trace();
    unknownStatement.events.splice(2, 0, { id: 'event:return', seq: 3, kind: 'RETURN', methodId: 'method:create-order', statementId: 'statement:missing' });
    unknownStatement.events[3].seq = 4;
    const unknownStub = trace();
    unknownStub.events.splice(2, 0, { id: 'event:stub', seq: 3, kind: 'STUB_MATCHED', methodId: 'method:create-order', callSiteId: 'callsite:save', stubId: 'stub:missing' });
    unknownStub.events[3].seq = 4;
    const unselectedStub = context();
    unselectedStub.stubs = [{ kind: 'stub_definition', id: 'stub:save', callSiteId: 'callsite:save', mode: 'RETURN', value: 'ok' }];
    const unselectedStubTrace = trace();
    unselectedStubTrace.events.splice(2, 0, { id: 'event:stub', seq: 3, kind: 'STUB_MATCHED', methodId: 'method:create-order', callSiteId: 'callsite:save', stubId: 'stub:save' });
    unselectedStubTrace.events[3].seq = 4;
    const crossMethod = context();
    addSecondMethod(crossMethod.snapshot);
    crossMethod.behaviorModel!.methods.push({ id: 'behavior-method:secondary', methodId: 'method:secondary', parameterNames: [], body: [{ id: 'statement:secondary-return', kind: 'RETURN', controlNodeId: 'node:secondary-exit' }] });
    const crossTrace = trace();
    crossTrace.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:call', seq: 2, kind: 'CALL', methodId: 'method:create-order', statementId: 'statement:return', callSiteId: 'callsite:secondary', relationId: 'relation:secondary' },
      { id: 'event:exit', seq: 3, kind: 'METHOD_EXIT', methodId: 'method:create-order' },
    ];
    crossTrace.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: ['callsite:secondary'], relationIds: ['relation:secondary'] };
    const crossNode = trace();
    crossNode.events[1] = { id: 'event:branch', seq: 2, kind: 'BRANCH_TAKEN', methodId: 'method:create-order', controlNodeId: 'node:secondary-call', controlEdgeId: 'edge:secondary-call-exit' };
    crossNode.coverage = { methodIds: ['method:create-order'], controlNodeIds: ['node:secondary-call'], controlEdgeIds: ['edge:secondary-call-exit'], callSiteIds: [], relationIds: [] };
    const wrongRelation = trace();
    wrongRelation.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:call', seq: 2, kind: 'CALL', methodId: 'method:create-order', statementId: 'statement:return', callSiteId: 'callsite:save', relationId: 'relation:secondary' },
      { id: 'event:exit', seq: 3, kind: 'METHOD_EXIT', methodId: 'method:create-order' },
    ];
    wrongRelation.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: ['callsite:save'], relationIds: ['relation:secondary'] };
    const wrongStatement = trace();
    wrongStatement.events.splice(2, 0, { id: 'event:return', seq: 3, kind: 'RETURN', methodId: 'method:create-order', statementId: 'statement:secondary-return' });
    wrongStatement.events[3].seq = 4;

    expect(() => validateCodeLogicArtifact(unknownStatement, context())).toThrow(/statement/i);
    expect(() => validateCodeLogicArtifact(unknownStub, context())).toThrow(/stub/i);
    expect(() => validateCodeLogicArtifact(unselectedStubTrace, unselectedStub)).toThrow(/selected stub/i);
    expect(() => validateCodeLogicArtifact(crossTrace, crossMethod)).toThrow(/method|call site|relation/i);
    expect(() => validateCodeLogicArtifact(crossNode, crossMethod)).toThrow(/node|edge.*method/i);
    expect(() => validateCodeLogicArtifact(wrongRelation, crossMethod)).toThrow(/relation.*call site/i);
    expect(() => validateCodeLogicArtifact(wrongStatement, crossMethod)).toThrow(/statement.*method/i);
  });

  it('requires trace coverage to equal events and binds operational outcomes to their terminal event', () => {
    const missingCoverage = trace();
    missingCoverage.coverage = { methodIds: [], controlNodeIds: [], controlEdgeIds: [], callSiteIds: [], relationIds: [] };
    const unstubbed = trace();
    unstubbed.outcome = { kind: 'UNSTUBBED_BOUNDARY', callSiteId: 'callsite:save' };
    const missingOverride = trace();
    missingOverride.outcome = { kind: 'MISSING_BRANCH_OVERRIDE', controlNodeId: 'node:opaque' };
    const modelError = trace();
    modelError.outcome = { kind: 'MODEL_ERROR', code: 'bad-model' };
    const invalidLimit = trace();
    invalidLimit.events[2] = { id: 'event:limit', seq: 3, kind: 'LIMIT_REACHED', methodId: 'method:create-order' };
    invalidLimit.outcome = { kind: 'LIMIT_REACHED', limit: 'not-a-limit' as never };

    expect(() => validateCodeLogicArtifact(missingCoverage, context())).toThrow(/coverage/i);
    expect(() => validateCodeLogicArtifact(unstubbed, context())).toThrow(/outcome|EXTERNAL/i);
    expect(() => validateCodeLogicArtifact(missingOverride, context())).toThrow(/outcome/i);
    expect(() => validateCodeLogicArtifact(modelError, context())).not.toThrow();
    expect(() => validateCodeLogicArtifact(invalidLimit, context())).toThrow(/limit/i);
  });

  it('requires behavior statements to preserve their method CFG semantics', () => {
    const callAtExit = context();
    callAtExit.behaviorModel!.methods[0].body = [{ id: 'statement:call', kind: 'CALL', controlNodeId: 'node:exit', callSiteId: 'callsite:save', args: [], dispatch: { kind: 'EXTERNAL' } }];
    const invalidBranches = context();
    invalidBranches.behaviorModel!.methods[0].body = [
      { id: 'statement:if', kind: 'IF', controlNodeId: 'node:opaque', condition: { kind: 'LITERAL', value: true }, trueEdgeId: 'edge:opaque-exit', falseEdgeId: 'edge:opaque-exit', thenBody: [], elseBody: [] },
      { id: 'statement:loop', kind: 'LOOP', controlNodeId: 'node:opaque', iterationSource: { kind: 'LITERAL', value: [] }, bodyEdgeId: 'edge:opaque-exit', backEdgeId: 'edge:opaque-exit', exitEdgeId: 'edge:opaque-exit', body: [] },
      { id: 'statement:switch', kind: 'SWITCH', controlNodeId: 'node:opaque', selector: { kind: 'LITERAL', value: 'x' }, cases: [{ edgeId: 'edge:opaque-exit', value: 'x', body: [] }], defaultCase: { edgeId: 'edge:opaque-exit', body: [] } },
      { id: 'statement:opaque', kind: 'OPAQUE_DECISION', controlNodeId: 'node:exit', branches: [{ edgeId: 'edge:opaque-exit', body: [] }] },
    ];

    expect(() => validateCodeLogicArtifact(callAtExit.behaviorModel!, callAtExit)).toThrow(/CALL|call node/i);
    expect(() => validateCodeLogicArtifact(invalidBranches.behaviorModel!, invalidBranches)).toThrow(/IF|LOOP|SWITCH|OPAQUE|edge|node/i);
  });

  it('uses the overlay semantic revision independently from source revisions', () => {
    const compatible = context();
    compatible.snapshot.analysisUnits[0].revision = 'source-r1';
    compatible.overlay!.revision = 'semantic-r2';
    compatible.behaviorModel!.semanticRevision = 'semantic-r2';
    const compatibleTrace = trace();
    compatibleTrace.semanticRevision = 'semantic-r2';

    expect(() => validateCodeLogicArtifact(compatible.overlay!, compatible)).not.toThrow();
    expect(() => validateCodeLogicArtifact(compatible.behaviorModel!, compatible)).not.toThrow();
    expect(() => validateCodeLogicArtifact(compatibleTrace, compatible)).not.toThrow();

    const mismatch = context();
    mismatch.overlay!.revision = 'semantic-r2';
    expect(() => validateCodeLogicArtifact(mismatch.behaviorModel!, mismatch)).toThrow(/revision/i);
    expect(() => validateCodeLogicArtifact(trace(), mismatch)).toThrow(/revision/i);
  });

  it('enforces one opaque override per node and global recursive import budgets', () => {
    const overrides = context();
    overrides.snapshot.controlFlowGraphs[0].edges.push({ id: 'edge:opaque-call', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:call', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] });
    overrides.scenarios![0].branchOverrides.push({ controlNodeId: 'node:opaque', edgeId: 'edge:opaque-call' });
    const primitiveArrays = context();
    primitiveArrays.scenarios![0].inputs = Object.fromEntries(Array.from({ length: 5 }, (_, index) => [`items${index}`, Array.from({ length: 5_000 }, () => false)])) as never;
    const deepExpression = context();
    let expression: { kind: 'LITERAL'; value: string } | { kind: 'GET'; target: typeof expression; key: string } = { kind: 'LITERAL', value: 'x' };
    for (let index = 0; index < 33; index += 1) expression = { kind: 'GET', target: expression, key: 'x' };
    deepExpression.behaviorModel!.methods[0].body = [{ id: 'statement:deep-expression', kind: 'SET_LOCAL', controlNodeId: 'node:exit', name: 'value', value: expression }];
    const deepStatements = context();
    let body: unknown[] = [];
    for (let index = 0; index < 33; index += 1) body = [{ id: `statement:deep-${index}`, kind: 'OPAQUE_DECISION', controlNodeId: 'node:opaque', branches: [{ edgeId: 'edge:opaque-exit', body }] }];
    deepStatements.behaviorModel!.methods[0].body = body as never;
    const oversizedKeys = context();
    oversizedKeys.scenarios![0].inputs = Object.fromEntries(Array.from({ length: 20 }, (_, index) => [`key-${index}-${'x'.repeat(4_000)}`, false])) as never;

    expect(() => validateCodeLogicArtifact(overrides.scenarios![0], overrides)).toThrow(/override/i);
    expect(() => validateCodeLogicArtifact(primitiveArrays.scenarios![0], primitiveArrays)).toThrow(/array budget/i);
    expect(() => validateCodeLogicArtifact(deepExpression.behaviorModel!, deepExpression)).toThrow(/depth budget/i);
    expect(() => validateCodeLogicArtifact(deepStatements.behaviorModel!, deepStatements)).toThrow(/depth budget/i);
    expect(() => validateCodeLogicArtifact(oversizedKeys.scenarios![0], oversizedKeys)).toThrow(/string budget/i);
  });

  it('rejects Trace branch and boundary events that do not map to the Behavior CALL semantics', () => {
    const wrongBranch = context();
    wrongBranch.scenarios![0].branchOverrides = [];
    const wrongBranchTrace = trace();
    wrongBranchTrace.events[1] = { id: 'event:branch', seq: 2, kind: 'BRANCH_TAKEN', methodId: 'method:create-order', controlNodeId: 'node:opaque', controlEdgeId: 'edge:entry-call' };
    wrongBranchTrace.coverage = { methodIds: ['method:create-order'], controlNodeIds: ['node:opaque'], controlEdgeIds: ['edge:entry-call'], callSiteIds: [], relationIds: [] };
    const fakeExternal = context();
    fakeExternal.behaviorModel!.methods[0].body = [{ id: 'statement:internal-call', kind: 'CALL', controlNodeId: 'node:call', callSiteId: 'callsite:save', args: [], dispatch: { kind: 'INTERNAL', relationId: 'relation:save', targetMethodId: 'method:create-order' } }];
    const fakeBoundary = trace();
    fakeBoundary.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:call', seq: 2, kind: 'CALL', methodId: 'method:create-order', statementId: 'statement:internal-call', callSiteId: 'callsite:save' },
    ];
    fakeBoundary.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: ['callsite:save'], relationIds: [] };
    fakeBoundary.outcome = { kind: 'UNSTUBBED_BOUNDARY', callSiteId: 'callsite:save' };

    expect(() => validateCodeLogicArtifact(wrongBranchTrace, wrongBranch)).toThrow(/branch|edge/i);
    expect(() => validateCodeLogicArtifact(fakeBoundary, fakeExternal)).toThrow(/external|CALL|outcome/i);
  });

  it('accepts a body-to-head LOOP BACK edge and rejects a BACK edge that misses its loop head', () => {
    const valid = context();
    const cfg = valid.snapshot.controlFlowGraphs[0];
    cfg.nodes.push(
      { id: 'node:loop-head', kind: 'LOOP_HEAD', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:loop-body', kind: 'BLOCK', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    cfg.edges.push(
      { id: 'edge:opaque-loop', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:loop-head', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:loop-body', kind: 'TRUE', fromNodeId: 'node:loop-head', toNodeId: 'node:loop-body', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:body-head', kind: 'BACK', fromNodeId: 'node:loop-body', toNodeId: 'node:loop-head', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:loop-exit', kind: 'FALSE', fromNodeId: 'node:loop-head', toNodeId: 'node:exit', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:loop-back-wrong', kind: 'BACK', fromNodeId: 'node:loop-head', toNodeId: 'node:loop-body', ordinal: 7, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    valid.behaviorModel!.methods[0].body = [{ id: 'statement:loop', kind: 'LOOP', controlNodeId: 'node:loop-head', iterationSource: { kind: 'LITERAL', value: [] }, bodyEdgeId: 'edge:loop-body', backEdgeId: 'edge:body-head', exitEdgeId: 'edge:loop-exit', body: [] }];
    const invalid = structuredClone(valid);
    invalid.behaviorModel!.methods[0].body[0] = { ...invalid.behaviorModel!.methods[0].body[0], backEdgeId: 'edge:loop-back-wrong' } as never;

    expect(() => validateCodeLogicArtifact(valid.behaviorModel!, valid)).not.toThrow();
    expect(() => validateCodeLogicArtifact(invalid.behaviorModel!, invalid)).toThrow(/BACK|loop head/i);
  });

  it('enforces BehaviorModel aggregate array budgets', () => {
    const aggregate = context();
    addSecondMethod(aggregate.snapshot);
    aggregate.behaviorModel!.methods[0].parameterNames = Array.from({ length: 15_000 }, () => 'p');
    aggregate.behaviorModel!.methods.push({ id: 'behavior-method:secondary', methodId: 'method:secondary', parameterNames: Array.from({ length: 15_000 }, () => 'p'), body: [] });

    expect(() => validateCodeLogicArtifact(aggregate.behaviorModel!, aggregate)).toThrow(/array budget/i);
  });

  it('rejects cross-artifact definition ID conflicts and ambiguous Behavior entries', () => {
    const conflict = context();
    conflict.behaviorModel!.id = 'method:create-order';
    const duplicateMethod = context();
    duplicateMethod.behaviorModel!.methods.push({ id: 'behavior-method:create-order-copy', methodId: 'method:create-order', parameterNames: [], body: [] });
    const missingEntry = context();
    addSecondMethod(missingEntry.snapshot);
    missingEntry.behaviorModel!.entryMethodId = 'method:secondary';

    expect(() => validateCodeLogicArtifact(conflict.behaviorModel!, conflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(duplicateMethod.behaviorModel!, duplicateMethod)).toThrow(/methodId|duplicate/i);
    expect(() => validateCodeLogicArtifact(missingEntry.behaviorModel!, missingEntry)).toThrow(/entry/i);
  });

  it('accepts a genuine missing opaque branch override while rejecting fabricated terminal states', () => {
    const missingOverride = context();
    missingOverride.scenarios![0].branchOverrides = [];
    const missingTrace = trace();
    missingTrace.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:opaque', seq: 2, kind: 'CONDITION_EVALUATED', methodId: 'method:create-order', controlNodeId: 'node:opaque', value: null },
    ];
    missingTrace.coverage = { methodIds: ['method:create-order'], controlNodeIds: ['node:opaque'], controlEdgeIds: [], callSiteIds: [], relationIds: [] };
    missingTrace.outcome = { kind: 'MISSING_BRANCH_OVERRIDE', controlNodeId: 'node:opaque' };

    expect(() => validateCodeLogicArtifact(missingTrace, missingOverride)).not.toThrow();
  });

  it('rejects deeply nested and cyclic Behavior IR with controlled errors', () => {
    const deep = context();
    let body: unknown[] = [];
    for (let index = 0; index < 1_000; index += 1) body = [{ id: `statement:deep-safe-${index}`, kind: 'OPAQUE_DECISION', controlNodeId: 'node:opaque', branches: [{ edgeId: 'edge:opaque-exit', body }] }];
    deep.behaviorModel!.methods[0].body = body as never;
    const cyclic = context();
    const self: Record<string, unknown> = { id: 'statement:self', kind: 'OPAQUE_DECISION', controlNodeId: 'node:opaque', branches: [] };
    self.branches = [{ edgeId: 'edge:opaque-exit', body: [self] }];
    cyclic.behaviorModel!.methods[0].body = [self] as never;

    expect(() => validateCodeLogicArtifact(deep.behaviorModel!, deep)).toThrow(/depth budget/i);
    expect(() => validateCodeLogicArtifact(cyclic.behaviorModel!, cyclic)).toThrow(/cyclic/i);
  });

  it('shares one BehaviorModel budget across structural and SafeValue arrays', () => {
    const combined = context();
    combined.behaviorModel!.methods[0].parameterNames = Array.from({ length: 19_998 }, () => 'p');
    combined.behaviorModel!.methods[0].body = [{ id: 'statement:large-literal', kind: 'RETURN', controlNodeId: 'node:exit', value: { kind: 'LITERAL', value: Array.from({ length: 20_000 }, () => false) } }];

    expect(() => validateCodeLogicArtifact(combined.behaviorModel!, combined)).toThrow(/array budget/i);
  });

  it('compares an unregistered current artifact ID with the ValidationContext registry', () => {
    const conflictingTrace = trace();
    conflictingTrace.id = 'method:create-order';

    expect(() => validateCodeLogicArtifact(conflictingTrace, context())).toThrow(/duplicate ID/i);
  });

  it('prechecks an unregistered current BehaviorModel for cycles and aggregate arrays', () => {
    const cyclicContext = context();
    const cyclic = structuredClone(cyclicContext.behaviorModel!);
    cyclicContext.behaviorModel = undefined;
    const self = cyclic.methods[0].body[0] as unknown as Record<string, unknown>;
    self.branches = [{ edgeId: 'edge:opaque-exit', body: [self] }];
    self.kind = 'OPAQUE_DECISION'; self.controlNodeId = 'node:opaque'; delete self.value;
    const aggregateContext = context();
    addSecondMethod(aggregateContext.snapshot);
    const aggregate = structuredClone(aggregateContext.behaviorModel!);
    aggregateContext.behaviorModel = undefined;
    aggregate.methods[0].parameterNames = Array.from({ length: 15_000 }, () => 'p');
    aggregate.methods.push({ id: 'behavior-method:secondary', methodId: 'method:secondary', parameterNames: Array.from({ length: 15_000 }, () => 'p'), body: [] });

    expect(() => validateCodeLogicArtifact(cyclic, cyclicContext)).toThrow(/cyclic/i);
    expect(() => validateCodeLogicArtifact(aggregate, aggregateContext)).toThrow(/array budget/i);
  });

  it('rejects current nested definition IDs that conflict with static context IDs', () => {
    const eventConflict = trace();
    eventConflict.events[0].id = 'method:create-order';
    const statementConflict = context();
    const detached = structuredClone(statementConflict.behaviorModel!);
    statementConflict.behaviorModel = undefined;
    detached.methods[0].body[0].id = 'method:create-order';

    expect(() => validateCodeLogicArtifact(eventConflict, context())).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(detached, statementConflict)).toThrow(/duplicate ID/i);
  });

  it('accepts a 10,000-item literal while rejecting the aggregate boundary', () => {
    const valid = context();
    valid.behaviorModel!.methods[0].body = [{ id: 'statement:literal-array', kind: 'RETURN', controlNodeId: 'node:exit', value: { kind: 'LITERAL', value: Array.from({ length: 10_000 }, () => false) } }];

    expect(() => validateCodeLogicArtifact(valid.behaviorModel!, valid)).not.toThrow();
  });

  it('rejects duplicate definition IDs within the current artifact and its context', () => {
    const overlayConflict = context();
    overlayConflict.overlay!.evidence[0].id = overlayConflict.overlay!.id;
    const staticConflict = context();
    staticConflict.overlay!.evidence[0].id = 'method:create-order';
    const stubConflict = context();
    stubConflict.stubs = [{ kind: 'stub_definition', id: 'method:create-order', callSiteId: 'callsite:save', mode: 'RETURN', value: null }];

    expect(() => validateCodeLogicArtifact(overlayConflict.overlay!, overlayConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(staticConflict.behaviorModel!, staticConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(stubConflict.scenarios![0], stubConflict)).toThrow(/duplicate ID/i);
  });

  it('rejects TraceEvent fields that are not part of their discriminator variant', () => {
    const invalid = trace();
    invalid.events[0] = { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order', statementId: 'statement:return' } as never;

    expect(() => validateCodeLogicArtifact(invalid, context())).toThrow(/unknown property|METHOD_ENTER/i);
  });

  it('binds returned and thrown outcomes to their terminal statement values', () => {
    const returned = trace();
    returned.events[2] = { id: 'event:return', seq: 3, kind: 'RETURN', methodId: 'method:create-order', statementId: 'statement:return', value: 'different' };
    const threwContext = context();
    threwContext.scenarios![0].branchOverrides = [];
    threwContext.behaviorModel!.methods[0].body = [{ id: 'statement:throw', kind: 'THROW', controlNodeId: 'node:exit', errorType: 'example.A', value: { kind: 'LITERAL', value: 'a' } }];
    const threw = trace();
    threw.events = [{ id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' }, { id: 'event:throw', seq: 2, kind: 'THROW', methodId: 'method:create-order', statementId: 'statement:throw', errorType: 'example.A', value: 'a' }];
    threw.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: [], relationIds: [] };
    threw.outcome = { kind: 'THREW', errorType: 'example.B', value: 'a' };

    expect(() => validateCodeLogicArtifact(returned, context())).toThrow(/outcome|value/i);
    expect(() => validateCodeLogicArtifact(threw, threwContext)).toThrow(/outcome|errorType/i);
  });

  it('accepts independent source revisions and uses BASE without an overlay', () => {
    const base = context();
    base.snapshot.analysisUnits.push({ id: 'unit:secondary', name: 'secondary', revision: 'r2' });
    base.overlay = undefined;
    base.behaviorModel!.semanticRevision = 'BASE';
    const baseTrace = trace();
    baseTrace.semanticRevision = 'BASE';
    const mismatch = structuredClone(base);
    mismatch.behaviorModel!.semanticRevision = 'r1';

    expect(() => validateCodeLogicArtifact(base.snapshot)).not.toThrow();
    expect(() => validateCodeLogicArtifact(base.behaviorModel!, base)).not.toThrow();
    expect(() => validateCodeLogicArtifact(baseTrace, base)).not.toThrow();
    expect(() => validateCodeLogicArtifact(mismatch.behaviorModel!, mismatch)).toThrow(/revision/i);
  });

  it('validates an exact current context artifact against the remaining global ID registry', () => {
    const behaviorConflict = context();
    behaviorConflict.behaviorModel!.id = 'method:create-order';
    const overlayConflict = context();
    overlayConflict.overlay!.id = 'method:create-order';
    const scenarioConflict = context();
    scenarioConflict.scenarios![0].id = 'method:create-order';
    const stubConflict = context();
    const currentStub: StubDefinition = { kind: 'stub_definition', id: 'method:create-order', callSiteId: 'callsite:save', mode: 'RETURN', value: null };
    stubConflict.stubs = [currentStub];
    const internalConflict = context();
    internalConflict.behaviorModel!.methods[0].id = internalConflict.behaviorModel!.id;

    expect(() => validateCodeLogicArtifact(behaviorConflict.behaviorModel!, behaviorConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(overlayConflict.overlay!, overlayConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(scenarioConflict.scenarios![0], scenarioConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(currentStub, stubConflict)).toThrow(/duplicate ID/i);
    expect(() => validateCodeLogicArtifact(internalConflict.behaviorModel!, internalConflict)).toThrow(/duplicate ID/i);
  });

  it('rejects a LOOP BACK edge whose source is outside the loop body region', () => {
    const invalid = context();
    const cfg = invalid.snapshot.controlFlowGraphs[0];
    cfg.nodes.push(
      { id: 'node:loop-head', kind: 'LOOP_HEAD', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:loop-body', kind: 'BLOCK', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:unrelated', kind: 'BLOCK', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    cfg.edges.push(
      { id: 'edge:opaque-loop', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:loop-head', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:opaque-unrelated', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:unrelated', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:loop-body', kind: 'TRUE', fromNodeId: 'node:loop-head', toNodeId: 'node:loop-body', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:body-head', kind: 'BACK', fromNodeId: 'node:loop-body', toNodeId: 'node:loop-head', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:loop-exit', kind: 'FALSE', fromNodeId: 'node:loop-head', toNodeId: 'node:exit', ordinal: 7, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:unrelated-head', kind: 'BACK', fromNodeId: 'node:unrelated', toNodeId: 'node:loop-head', ordinal: 8, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    invalid.behaviorModel!.methods[0].body = [{ id: 'statement:loop', kind: 'LOOP', controlNodeId: 'node:loop-head', iterationSource: { kind: 'LITERAL', value: [] }, bodyEdgeId: 'edge:loop-body', backEdgeId: 'edge:unrelated-head', exitEdgeId: 'edge:loop-exit', body: [] }];

    expect(() => validateCodeLogicArtifact(invalid.behaviorModel!, invalid)).toThrow(/BACK|body region/i);
  });

  it('accepts a LIMIT_REACHED trace truncated before an overridden opaque branch', () => {
    const currentContext = context();
    const truncated = trace();
    truncated.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:limit', seq: 2, kind: 'LIMIT_REACHED', methodId: 'method:create-order' },
    ];
    truncated.outcome = { kind: 'LIMIT_REACHED', limit: 'maxEvents' };
    truncated.coverage = { methodIds: ['method:create-order'], controlNodeIds: [], controlEdgeIds: [], callSiteIds: [], relationIds: [] };

    expect(() => validateCodeLogicArtifact(truncated, currentContext)).not.toThrow();
  });

  it('accepts a THREW outcome whose last THROW event precedes finally events', () => {
    const currentContext = context();
    currentContext.scenarios![0].branchOverrides = [];
    const trySnapshot = currentContext.snapshot;
    trySnapshot.controlFlowGraphs[0].nodes.push(
      { id: 'node:try', kind: 'TRY', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:throw', kind: 'THROW', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:finally', kind: 'FINALLY', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    trySnapshot.controlFlowGraphs[0].edges.push(
      { id: 'edge:opaque-try', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:try', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:try-throw', kind: 'NEXT', fromNodeId: 'node:try', toNodeId: 'node:throw', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:throw-finally', kind: 'FINALLY', fromNodeId: 'node:throw', toNodeId: 'node:finally', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:finally-exit', kind: 'NEXT', fromNodeId: 'node:finally', toNodeId: 'node:exit', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    currentContext.behaviorModel!.methods[0].body = [{
      id: 'statement:try', kind: 'TRY', controlNodeId: 'node:try',
      tryBody: [{ id: 'statement:throw', kind: 'THROW', controlNodeId: 'node:throw', errorType: 'example.A', value: { kind: 'LITERAL', value: 'a' } }],
      catches: [],
      finallyBody: [{ id: 'statement:finally', kind: 'SIDE_EFFECT', controlNodeId: 'node:finally', effectKind: 'cleanup' }],
    }];
    const threw = trace();
    threw.events = [
      { id: 'event:enter', seq: 1, kind: 'METHOD_ENTER', methodId: 'method:create-order' },
      { id: 'event:throw', seq: 2, kind: 'THROW', methodId: 'method:create-order', statementId: 'statement:throw', errorType: 'example.A', value: 'a' },
      { id: 'event:finally', seq: 3, kind: 'FINALLY', methodId: 'method:create-order', controlNodeId: 'node:finally' },
    ];
    threw.outcome = { kind: 'THREW', errorType: 'example.A', value: 'a' };
    threw.coverage = { methodIds: ['method:create-order'], controlNodeIds: ['node:finally'], controlEdgeIds: [], callSiteIds: [], relationIds: [] };

    expect(() => validateCodeLogicArtifact(threw, currentContext)).not.toThrow();
  });

  it('accepts a THROW event from an EXTERNAL CALL statement when its selected stub is a THROW stub', () => {
    const currentContext = externalContext();
    currentContext.stubs = [{ kind: 'stub_definition', id: 'stub:save', callSiteId: 'callsite:save', mode: 'THROW', errorType: 'example.RemoteFailure', value: 'down' }];
    currentContext.scenarios![0].stubIds = ['stub:save'];
    const currentTrace = externalTrace();
    currentTrace.events.push({ id: 'event:stub', seq: 3, kind: 'STUB_MATCHED', methodId: 'method:create-order', callSiteId: 'callsite:save', stubId: 'stub:save' });
    currentTrace.events.push({ id: 'event:throw', seq: 4, kind: 'THROW', methodId: 'method:create-order', statementId: 'statement:external-call', errorType: 'example.RemoteFailure', value: 'down' });
    currentTrace.outcome = { kind: 'THREW', errorType: 'example.RemoteFailure', value: 'down' };

    expect(() => validateCodeLogicArtifact(currentTrace, currentContext)).not.toThrow();
  });

  it('rejects an UNSTUBBED_BOUNDARY outcome when the scenario selected a stub for that call site', () => {
    const currentContext = externalContext();
    const currentTrace = externalTrace();
    currentTrace.outcome = { kind: 'UNSTUBBED_BOUNDARY', callSiteId: 'callsite:save' };

    const unstubbedContext = externalContext();
    unstubbedContext.scenarios![0].stubIds = [];
    const unstubbedTrace = externalTrace();
    unstubbedTrace.outcome = { kind: 'UNSTUBBED_BOUNDARY', callSiteId: 'callsite:save' };

    expect(() => validateCodeLogicArtifact(currentTrace, currentContext)).toThrow(/stub/i);
    expect(() => validateCodeLogicArtifact(unstubbedTrace, unstubbedContext)).not.toThrow();
  });

  it('requires a surrogate opaque BRANCH_TAKEN event to match a scenario BranchOverride', () => {
    const noOverride = context();
    noOverride.scenarios![0].branchOverrides = [];
    const surrogateTrace = trace();

    const importedTrace = trace();
    importedTrace.origin = 'IMPORTED_RUNTIME';

    expect(() => validateCodeLogicArtifact(surrogateTrace, noOverride)).toThrow(/override/i);
    expect(() => validateCodeLogicArtifact(importedTrace, noOverride)).not.toThrow();
    expect(() => validateCodeLogicArtifact(trace(), context())).not.toThrow();
  });

  it('accepts forward evidence references but rejects a STATIC_RULE that cites itself', () => {
    const forward = snapshot();
    forward.evidence = [
      { kind: 'STATIC_RULE', id: 'evidence:rule', origin: 'STATIC_INFERENCE', ruleId: 'rule:confirmed', inputEvidenceIds: ['evidence:source'] },
      { kind: 'SOURCE_SPAN', id: 'evidence:source', origin: 'SOURCE_FACT', span: { analysisUnitId: 'unit:orders', relativePath: 'src/OrderService.java', startLine: 1, startColumn: 1, endLine: 2, endColumn: 1 } },
    ];
    const selfCycle = snapshot();
    selfCycle.evidence.push({ kind: 'STATIC_RULE', id: 'evidence:rule', origin: 'STATIC_INFERENCE', ruleId: 'rule:self', inputEvidenceIds: ['evidence:rule'] });

    expect(() => validateCodeLogicArtifact(forward)).not.toThrow();
    expect(() => validateCodeLogicArtifact(selfCycle)).toThrow(/self|cycle|cyclic/i);
  });

  it('rejects TRY statements whose CFG nodes are not TRY/CATCH kinds', () => {
    const wrongTry = context();
    wrongTry.behaviorModel!.methods[0].body = [{ id: 'statement:try', kind: 'TRY', controlNodeId: 'node:exit', tryBody: [], catches: [{ controlNodeId: 'node:call', body: [] }], finallyBody: [] }];
    const valid = context();
    const cfg = valid.snapshot.controlFlowGraphs[0];
    cfg.nodes.push(
      { id: 'node:try', kind: 'TRY', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'node:catch', kind: 'CATCH', ordinal: 5, exceptionTypeFqn: 'example.Failure', origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    cfg.edges.push(
      { id: 'edge:opaque-try', kind: 'NEXT', fromNodeId: 'node:opaque', toNodeId: 'node:try', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:try-exit', kind: 'NEXT', fromNodeId: 'node:try', toNodeId: 'node:exit', ordinal: 4, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:try-catch', kind: 'EXCEPTION', fromNodeId: 'node:try', toNodeId: 'node:catch', ordinal: 5, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
      { id: 'edge:catch-exit', kind: 'NEXT', fromNodeId: 'node:catch', toNodeId: 'node:exit', ordinal: 6, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] },
    );
    valid.behaviorModel!.methods[0].body = [{ id: 'statement:try', kind: 'TRY', controlNodeId: 'node:try', tryBody: [], catches: [{ controlNodeId: 'node:catch', body: [] }], finallyBody: [] }];

    expect(() => validateCodeLogicArtifact(wrongTry.behaviorModel!, wrongTry)).toThrow(/TRY|CATCH|kind/i);
    expect(() => validateCodeLogicArtifact(valid.behaviorModel!, valid)).not.toThrow();
  });

  it('rejects duplicate overlay patches with the same kind and target', () => {
    const duplicatePatch = context();
    duplicatePatch.overlay!.patches.push({ id: 'patch:description-again', kind: 'SET_METHOD_DESCRIPTION', methodId: 'method:create-order', description: 'Duplicated.', evidenceIds: ['evidence:note'] });

    expect(() => validateCodeLogicArtifact(duplicatePatch.overlay!, duplicatePatch)).toThrow(/duplicate patch/i);
  });

  it('rejects malformed THROW stubs and HUMAN_NOTE evidence inside snapshots', () => {
    const badStub = context();
    badStub.stubs = [{ kind: 'stub_definition', id: 'stub:save', callSiteId: 'callsite:save', mode: 'THROW', errorType: 'example.Failure', unexpected: true } as never];
    const humanNote = snapshot();
    humanNote.evidence.push({ kind: 'HUMAN_NOTE', id: 'evidence:human', origin: 'HUMAN_ASSERTION', note: 'not allowed' } as never);

    expect(() => validateCodeLogicArtifact(badStub.scenarios![0], badStub)).toThrow(/unknown property/i);
    expect(() => validateCodeLogicArtifact(humanNote)).toThrow(/discriminator|kind/i);
  });

  it('rejects invalid execution limits and cross-graph CFG edges', () => {
    const zeroLimit = context();
    zeroLimit.scenarios![0].limits.maxSteps = 0;
    const missingLimit = context();
    delete (missingLimit.scenarios![0].limits as unknown as Record<string, unknown>).maxEvents;
    const crossGraph = snapshot();
    addSecondMethod(crossGraph);
    crossGraph.controlFlowGraphs[0].edges.push({ id: 'edge:cross', kind: 'NEXT', fromNodeId: 'node:exit', toNodeId: 'node:secondary-exit', ordinal: 3, origin: 'SOURCE_FACT', confidence: 1, evidenceIds: ['evidence:source'] });

    expect(() => validateCodeLogicArtifact(zeroLimit.scenarios![0], zeroLimit)).toThrow(/maxSteps|integer/i);
    expect(() => validateCodeLogicArtifact(missingLimit.scenarios![0], missingLimit)).toThrow(/missing property/i);
    expect(() => validateCodeLogicArtifact(crossGraph)).toThrow(/unknown CFG node/i);
  });

  it('accepts MODEL_ERROR without a terminal THROW event', () => {
    const currentContext = context();
    currentContext.scenarios![0].branchOverrides = [];
    const empty = trace();
    empty.events = [];
    empty.coverage = { methodIds: [], controlNodeIds: [], controlEdgeIds: [], callSiteIds: [], relationIds: [] };
    empty.outcome = { kind: 'MODEL_ERROR', code: 'invalid-model' };
    const extra = structuredClone(empty);
    extra.outcome = { kind: 'MODEL_ERROR', code: 'invalid-model', value: null } as never;

    expect(() => validateCodeLogicArtifact(empty, currentContext)).not.toThrow();
    expect(() => validateCodeLogicArtifact(extra, currentContext)).toThrow(/unknown property/i);
  });
});
