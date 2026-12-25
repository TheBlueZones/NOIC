export type StableId = string;
export type Confidence = number;
export type RelationStatus = 'CONFIRMED' | 'PROBABLE' | 'CANDIDATE' | 'UNRESOLVED';
export type FactOrigin = 'SOURCE_FACT' | 'STATIC_INFERENCE' | 'HUMAN_ASSERTION';
export type SafeValue = null | boolean | number | string | readonly SafeValue[] | { readonly [key: string]: SafeValue };

export interface AnalysisUnit { id: StableId; name: string; revision: string; }
export interface SourceSpan { analysisUnitId: StableId; relativePath: string; startLine: number; startColumn: number; endLine: number; endColumn: number; }
export type Evidence =
  | { kind: 'SOURCE_SPAN'; id: StableId; origin: 'SOURCE_FACT'; span: SourceSpan }
  | { kind: 'STATIC_RULE'; id: StableId; origin: 'STATIC_INFERENCE'; ruleId: string; inputEvidenceIds: StableId[] };
export type HumanEvidence = { kind: 'HUMAN_NOTE'; id: StableId; origin: 'HUMAN_ASSERTION'; note: string };
export interface MethodNode { id: StableId; analysisUnitId: StableId; ownerClassFqn: string; methodName: string; normalizedJvmDescriptor: string; controlFlowGraphId: StableId; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[]; }
export interface CallSite { id: StableId; callerMethodId: StableId; ordinal: number; invocationKind: 'STATIC' | 'VIRTUAL' | 'INTERFACE' | 'SPECIAL' | 'CONSTRUCTOR'; declaredOwnerFqn: string; methodName: string; normalizedJvmDescriptor: string; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[]; }
export type CallRelation =
  | { id: StableId; status: 'CONFIRMED' | 'PROBABLE' | 'CANDIDATE'; callSiteId: StableId; targetMethodId: StableId; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; status: 'UNRESOLVED'; callSiteId: StableId; unresolvedLinkId: StableId; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] };
export interface UnresolvedLink { id: StableId; callSiteId: StableId; reason: 'NO_MATCH' | 'INCOMPLETE_CLASSPATH' | 'DYNAMIC_TARGET' | 'UNSUPPORTED_SYNTAX'; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[]; }
export type ControlNodeKind = 'ENTRY' | 'EXIT' | 'BLOCK' | 'CALL' | 'CONDITION' | 'LOOP_HEAD' | 'RETURN' | 'THROW' | 'TRY' | 'CATCH' | 'FINALLY' | 'OPAQUE_DECISION';
export type ControlFlowNode =
  | { id: StableId; kind: Exclude<ControlNodeKind, 'CALL' | 'CATCH' | 'OPAQUE_DECISION'>; ordinal: number; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; kind: 'CALL'; ordinal: number; callSiteId: StableId; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; kind: 'CATCH'; ordinal: number; exceptionTypeFqn: string; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; kind: 'OPAQUE_DECISION'; ordinal: number; reason: string; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] };
export type ControlEdgeKind = 'NEXT' | 'TRUE' | 'FALSE' | 'CASE' | 'DEFAULT' | 'BACK' | 'EXCEPTION' | 'FINALLY' | 'RETURN';
export type ControlFlowEdge =
  | { id: StableId; kind: Exclude<ControlEdgeKind, 'CASE' | 'EXCEPTION'>; fromNodeId: StableId; toNodeId: StableId; ordinal: number; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; kind: 'CASE'; fromNodeId: StableId; toNodeId: StableId; ordinal: number; caseValue: SafeValue; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] }
  | { id: StableId; kind: 'EXCEPTION'; fromNodeId: StableId; toNodeId: StableId; ordinal: number; exceptionTypeFqn?: string; origin: Exclude<FactOrigin, 'HUMAN_ASSERTION'>; confidence: Confidence; evidenceIds: StableId[] };
export interface ControlFlowGraph { id: StableId; methodId: StableId; entryNodeId: StableId; exitNodeId: StableId; nodes: ControlFlowNode[]; edges: ControlFlowEdge[]; }
export interface Truncation { id: StableId; reason: string; omittedCount: number; }
export interface AnalysisSnapshot { kind: 'analysis_snapshot'; schemaVersion: 1; id: StableId; analysisUnits: AnalysisUnit[]; methods: MethodNode[]; callSites: CallSite[]; relations: CallRelation[]; evidence: Evidence[]; controlFlowGraphs: ControlFlowGraph[]; unresolvedLinks: UnresolvedLink[]; completeness: { complete: boolean; truncations: Truncation[] }; }

export type SemanticPatch =
  | { id: StableId; kind: 'SET_METHOD_DESCRIPTION'; methodId: StableId; description: string; evidenceIds: StableId[] }
  | { id: StableId; kind: 'SET_CONTROL_DESCRIPTION'; controlNodeId: StableId; description: string; evidenceIds: StableId[] }
  | { id: StableId; kind: 'SELECT_CALL_RELATION'; callSiteId: StableId; relationId: StableId; evidenceIds: StableId[] }
  | { id: StableId; kind: 'MARK_EXTERNAL_BOUNDARY'; callSiteId: StableId; evidenceIds: StableId[] };
export interface SemanticOverlay { kind: 'semantic_overlay'; schemaVersion: 1; id: StableId; snapshotId: StableId; revision: string; evidence: HumanEvidence[]; patches: SemanticPatch[]; }

export type Expression =
  | { kind: 'LITERAL'; value: SafeValue }
  | { kind: 'INPUT'; name: string }
  | { kind: 'ARGUMENT'; index: number }
  | { kind: 'LOCAL'; name: string }
  | { kind: 'GET'; target: Expression; key: string }
  | { kind: 'UNARY'; operator: 'NOT' | 'NEGATE' | 'IS_NULL' | 'IS_NOT_NULL'; operand: Expression }
  | { kind: 'BINARY'; operator: 'EQ' | 'NE' | 'LT' | 'LTE' | 'GT' | 'GTE' | 'AND' | 'OR' | 'ADD' | 'SUBTRACT' | 'MULTIPLY' | 'DIVIDE' | 'IN'; left: Expression; right: Expression };
export type Statement =
  | { id: StableId; kind: 'SET_LOCAL'; controlNodeId: StableId; name: string; value: Expression }
  | { id: StableId; kind: 'CALL'; controlNodeId: StableId; callSiteId: StableId; args: Expression[]; assignTo?: string; dispatch: { kind: 'INTERNAL'; relationId: StableId; targetMethodId: StableId } | { kind: 'EXTERNAL' } }
  | { id: StableId; kind: 'IF'; controlNodeId: StableId; condition: Expression; trueEdgeId: StableId; falseEdgeId: StableId; thenBody: Statement[]; elseBody: Statement[] }
  | { id: StableId; kind: 'SWITCH'; controlNodeId: StableId; selector: Expression; cases: { edgeId: StableId; value: SafeValue; body: Statement[] }[]; defaultCase: { edgeId: StableId; body: Statement[] } }
  | { id: StableId; kind: 'LOOP'; controlNodeId: StableId; iterationSource: Expression; bodyEdgeId: StableId; backEdgeId: StableId; exitEdgeId: StableId; itemLocal?: string; body: Statement[] }
  | { id: StableId; kind: 'TRY'; controlNodeId: StableId; tryBody: Statement[]; catches: { controlNodeId: StableId; body: Statement[] }[]; finallyBody: Statement[] }
  | { id: StableId; kind: 'RETURN'; controlNodeId: StableId; value?: Expression }
  | { id: StableId; kind: 'THROW'; controlNodeId: StableId; errorType: string; value?: Expression }
  | { id: StableId; kind: 'SIDE_EFFECT'; controlNodeId: StableId; effectKind: string; payload?: SafeValue }
  | { id: StableId; kind: 'OPAQUE_DECISION'; controlNodeId: StableId; branches: { edgeId: StableId; body: Statement[] }[] };
export interface BehaviorMethod { id: StableId; methodId: StableId; parameterNames: string[]; body: Statement[]; }
export interface BehaviorModel { kind: 'behavior_model'; schemaVersion: 1; id: StableId; snapshotId: StableId; semanticRevision: string; entryMethodId: StableId; methods: BehaviorMethod[]; }
export interface BranchOverride { controlNodeId: StableId; edgeId: StableId; }
export interface ExecutionLimits { maxSteps: number; maxLoopIterations: number; maxCallDepth: number; maxEvents: number; maxOutputBytes: number; }
export interface Scenario { kind: 'scenario'; id: StableId; snapshotId: StableId; behaviorModelId: StableId; name: string; inputs: Record<string, SafeValue>; branchOverrides: BranchOverride[]; stubIds: StableId[]; limits: ExecutionLimits; }
export type StubDefinition = { kind: 'stub_definition'; id: StableId; callSiteId: StableId; mode: 'RETURN'; value: SafeValue } | { kind: 'stub_definition'; id: StableId; callSiteId: StableId; mode: 'THROW'; errorType: string; value?: SafeValue };

export type TraceOrigin = 'PYTHON_SEMANTIC_SURROGATE' | 'IMPORTED_RUNTIME';
export type TraceEventKind = 'METHOD_ENTER' | 'METHOD_EXIT' | 'CONDITION_EVALUATED' | 'BRANCH_TAKEN' | 'LOOP_ENTER' | 'LOOP_ITERATION' | 'LOOP_EXIT' | 'CALL' | 'RETURN' | 'STUB_MATCHED' | 'THROW' | 'CATCH' | 'FINALLY' | 'SIDE_EFFECT' | 'LIMIT_REACHED';
interface TraceEventBase { id: StableId; seq: number; methodId: StableId; }
export type TraceEvent =
  | (TraceEventBase & { kind: 'METHOD_ENTER' | 'METHOD_EXIT' | 'LIMIT_REACHED' })
  | (TraceEventBase & { kind: 'CONDITION_EVALUATED'; controlNodeId: StableId; value: SafeValue })
  | (TraceEventBase & { kind: 'BRANCH_TAKEN'; controlNodeId: StableId; controlEdgeId: StableId })
  | (TraceEventBase & { kind: 'LOOP_ENTER' | 'LOOP_ITERATION' | 'LOOP_EXIT'; controlNodeId: StableId })
  | (TraceEventBase & { kind: 'CALL'; statementId: StableId; callSiteId: StableId; relationId?: StableId })
  | (TraceEventBase & { kind: 'RETURN'; statementId: StableId; value?: SafeValue })
  | (TraceEventBase & { kind: 'STUB_MATCHED'; callSiteId: StableId; stubId: StableId })
  | (TraceEventBase & { kind: 'THROW'; statementId: StableId; errorType: string; value?: SafeValue })
  | (TraceEventBase & { kind: 'CATCH' | 'FINALLY'; controlNodeId: StableId })
  | (TraceEventBase & { kind: 'SIDE_EFFECT'; statementId: StableId; value?: SafeValue });
export type ExecutionOutcome = { kind: 'RETURNED'; value?: SafeValue } | { kind: 'THREW'; errorType: string; value?: SafeValue } | { kind: 'UNSTUBBED_BOUNDARY'; callSiteId: StableId } | { kind: 'MISSING_BRANCH_OVERRIDE'; controlNodeId: StableId } | { kind: 'LIMIT_REACHED'; limit: keyof ExecutionLimits } | { kind: 'MODEL_ERROR'; code: string };
export interface ExecutionCoverage { methodIds: StableId[]; controlNodeIds: StableId[]; controlEdgeIds: StableId[]; callSiteIds: StableId[]; relationIds: StableId[]; }
export interface ExecutionTrace { kind: 'execution_trace'; schemaVersion: 1; id: StableId; snapshotId: StableId; semanticRevision: string; behaviorModelId: StableId; scenarioId: StableId; origin: TraceOrigin; events: TraceEvent[]; outcome: ExecutionOutcome; coverage: ExecutionCoverage; }
export type CodeLogicArtifact = AnalysisSnapshot | SemanticOverlay | BehaviorModel | Scenario | StubDefinition | ExecutionTrace;
