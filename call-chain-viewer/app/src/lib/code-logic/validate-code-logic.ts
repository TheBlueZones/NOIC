import type {
  AnalysisSnapshot,
  BehaviorModel,
  CodeLogicArtifact,
  ExecutionTrace,
  Scenario,
  SemanticOverlay,
  StubDefinition,
} from '@/types/code-logic';

export interface ValidationContext {
  snapshot: AnalysisSnapshot;
  overlay?: SemanticOverlay;
  behaviorModel?: BehaviorModel;
  scenarios?: Scenario[];
  stubs?: StubDefinition[];
}

type ObjectRecord = Record<string, unknown>;
let activeBehaviorBudget: Budget | undefined;

const LIMITS = { array: 20_000, records: 10_000, stringBytes: 65_536, depth: 32 };
const stableId = /^[A-Za-z][A-Za-z0-9._:-]*$/;
const sourceOrigins = new Set(['SOURCE_FACT', 'STATIC_INFERENCE']);
const nodeKinds = new Set(['ENTRY', 'EXIT', 'BLOCK', 'CALL', 'CONDITION', 'LOOP_HEAD', 'RETURN', 'THROW', 'TRY', 'CATCH', 'FINALLY', 'OPAQUE_DECISION']);
const edgeKinds = new Set(['NEXT', 'TRUE', 'FALSE', 'CASE', 'DEFAULT', 'BACK', 'EXCEPTION', 'FINALLY', 'RETURN']);
const eventKinds = new Set(['METHOD_ENTER', 'METHOD_EXIT', 'CONDITION_EVALUATED', 'BRANCH_TAKEN', 'LOOP_ENTER', 'LOOP_ITERATION', 'LOOP_EXIT', 'CALL', 'RETURN', 'STUB_MATCHED', 'THROW', 'CATCH', 'FINALLY', 'SIDE_EFFECT', 'LIMIT_REACHED']);
const dangerousKeys = new Set(['__proto__', 'prototype', 'constructor']);

class Budget {
  records = 0;
  arrayItems = 0;
  bytes = 0;
  addObject(): void { if (++this.records > LIMITS.records) throw new Error('record budget exceeded'); }
  addArrayItems(length: number): void { this.arrayItems += length; if (this.arrayItems > LIMITS.array) throw new Error('array budget exceeded'); }
  addString(value: string): void { this.bytes += new TextEncoder().encode(value).length; if (this.bytes > LIMITS.stringBytes) throw new Error('string budget exceeded'); }
}

function object(value: unknown, field: string, budget: Budget): asserts value is ObjectRecord {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) throw new Error(`${field} must be a plain object`);
  const prototype = Object.getPrototypeOf(value);
  if (prototype !== Object.prototype && prototype !== null) throw new Error(`${field} must not use a dangerous prototype`);
  budget.addObject();
}
function keys(value: ObjectRecord, field: string, required: readonly string[], optional: readonly string[] = []): void {
  const allowed = new Set([...required, ...optional]);
  for (const key of Object.keys(value)) if (!allowed.has(key)) throw new Error(`${field} contains unknown property ${key}`);
  for (const key of required) if (!Object.hasOwn(value, key)) throw new Error(`${field} is missing property ${key}`);
}
function string(value: unknown, field: string, budget: Budget): asserts value is string {
  if (typeof value !== 'string') throw new Error(`${field} must be a string`);
  budget.addString(value);
}
function id(value: unknown, field: string, budget: Budget): asserts value is string {
  string(value, field, budget);
  if (!stableId.test(value) || value.length > 128) throw new Error(`${field} must be a stable ID`);
}
function array(value: unknown, field: string, budget?: Budget): asserts value is unknown[] {
  if (!Array.isArray(value)) throw new Error(`${field} must be an array`);
  if (value.length > LIMITS.array) throw new Error(`${field} exceeds array budget`);
  (budget ?? (field.startsWith('behaviorModel') ? activeBehaviorBudget : undefined))?.addArrayItems(value.length);
}
function enumValue(value: unknown, field: string, allowed: Set<string>): asserts value is string {
  if (typeof value !== 'string' || !allowed.has(value)) throw new Error(`${field} has an unknown discriminator value`);
}
function integer(value: unknown, field: string, min = 0): asserts value is number {
  if (!Number.isInteger(value) || (value as number) < min) throw new Error(`${field} must be an integer >= ${min}`);
}
function confidence(value: unknown, field: string): void {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0 || value > 1) throw new Error(`${field}.confidence must be between 0 and 1`);
}
function relativePath(value: unknown, field: string, budget: Budget): void {
  string(value, field, budget);
  if (!value || value.startsWith('/') || value.startsWith('\\') || value.startsWith('~') || value.startsWith('file:') || /^[A-Za-z]:[\\/]/.test(value) || value.split(/[\\/]/).includes('..')) {
    throw new Error(`${field} must be a repository-relative path`);
  }
}
function unique(values: readonly string[], field: string): void { if (new Set(values).size !== values.length) throw new Error(`${field} must not contain duplicates`); }
function reference(value: unknown, field: string, values: Set<string>, type: string, budget: Budget): string {
  id(value, field, budget); if (!values.has(value)) throw new Error(`${field} references an unknown ${type}`); return value;
}
function evidenceIds(value: unknown, field: string, known: Set<string>, budget: Budget): void {
  array(value, field, budget); if (!value.length) throw new Error(`${field} requires at least one evidence ID`);
  const ids = value.map((item, index) => reference(item, `${field}[${index}]`, known, 'evidence', budget)); unique(ids, field);
}
function fact(value: ObjectRecord, field: string, knownEvidence: Set<string>, budget: Budget): void {
  enumValue(value.origin, `${field}.origin`, sourceOrigins); confidence(value.confidence, field); evidenceIds(value.evidenceIds, `${field}.evidenceIds`, knownEvidence, budget);
}
function register(ids: Set<string>, value: unknown, field: string, budget: Budget): string { id(value, field, budget); if (ids.has(value)) throw new Error(`duplicate ID: ${value}`); ids.add(value); return value; }

function safeValue(value: unknown, field: string, budget: Budget, seen = new Set<object>(), depth = 0): void {
  if (depth > LIMITS.depth) throw new Error(`${field} exceeds SafeValue depth budget`);
  if (value === null || typeof value === 'boolean') return;
  if (typeof value === 'string') return string(value, field, budget);
  if (typeof value === 'number') { if (!Number.isFinite(value)) throw new Error(`${field} must contain a finite SafeValue number`); return; }
  if (Array.isArray(value)) { array(value, field, budget); if (seen.has(value)) throw new Error(`${field} contains a cyclic SafeValue`); seen.add(value); value.forEach((item, index) => safeValue(item, `${field}[${index}]`, budget, seen, depth + 1)); seen.delete(value); return; }
  if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
    const prototype = Object.getPrototypeOf(value);
    if (prototype !== Object.prototype && prototype !== null) throw new Error(`${field} must contain only SafeValue plain objects`);
  }
  object(value, field, budget);
  if (seen.has(value)) throw new Error(`${field} contains a cyclic SafeValue`);
  seen.add(value);
  for (const [key, child] of Object.entries(value)) { if (dangerousKeys.has(key)) throw new Error(`${field} contains dangerous SafeValue key`); string(key, `${field} key`, budget); safeValue(child, `${field}.${key}`, budget, seen, depth + 1); }
  seen.delete(value);
}

function sameSafeValue(left: unknown, right: unknown): boolean {
  if (Object.is(left, right)) return true;
  if (left === null || right === null || typeof left !== 'object' || typeof right !== 'object' || Array.isArray(left) !== Array.isArray(right)) return false;
  if (Array.isArray(left) && Array.isArray(right)) return left.length === right.length && left.every((item, index) => sameSafeValue(item, right[index]));
  if (Array.isArray(left) || Array.isArray(right)) return false;
  const leftRecord = left as ObjectRecord; const rightRecord = right as ObjectRecord; const keys = Object.keys(leftRecord); return keys.length === Object.keys(rightRecord).length && keys.every(key => Object.hasOwn(rightRecord, key) && sameSafeValue(leftRecord[key], rightRecord[key]));
}

interface StaticIndex { units: Set<string>; methods: Set<string>; callSites: Map<string, ObjectRecord>; relations: Map<string, ObjectRecord>; nodes: Map<string, ObjectRecord>; edges: Map<string, ObjectRecord>; cfgByMethod: Map<string, ObjectRecord>; revision: string; }

function validateEvidence(value: unknown, ids: Set<string>, units: Set<string>, evidence: Set<string>, budget: Budget, field: string): void {
  object(value, field, budget); register(ids, value.id, `${field}.id`, budget); evidence.add(value.id as string);
  if (value.kind === 'SOURCE_SPAN') {
    keys(value, field, ['kind', 'id', 'origin', 'span']); if (value.origin !== 'SOURCE_FACT') throw new Error(`${field}.origin must be SOURCE_FACT`);
    object(value.span, `${field}.span`, budget); keys(value.span, `${field}.span`, ['analysisUnitId', 'relativePath', 'startLine', 'startColumn', 'endLine', 'endColumn']);
    reference(value.span.analysisUnitId, `${field}.span.analysisUnitId`, units, 'analysis unit', budget); relativePath(value.span.relativePath, `${field}.span.relativePath`, budget);
    for (const key of ['startLine', 'startColumn', 'endLine', 'endColumn']) integer(value.span[key], `${field}.span.${key}`, 1);
    return;
  }
  if (value.kind === 'STATIC_RULE') {
    keys(value, field, ['kind', 'id', 'origin', 'ruleId', 'inputEvidenceIds']); if (value.origin !== 'STATIC_INFERENCE') throw new Error(`${field}.origin must be STATIC_INFERENCE`);
    string(value.ruleId, `${field}.ruleId`, budget); array(value.inputEvidenceIds, `${field}.inputEvidenceIds`, budget);
    value.inputEvidenceIds.forEach((item, index) => { id(item, `${field}.inputEvidenceIds[${index}]`, budget); if (item === value.id) throw new Error(`${field} must not cite itself as input evidence`); });
    return;
  }
  throw new Error(`${field}.kind has an unknown discriminator value`);
}

function validateCfg(cfg: ObjectRecord, index: StaticIndex, ids: Set<string>, evidence: Set<string>, budget: Budget, field: string): void {
  keys(cfg, field, ['id', 'methodId', 'entryNodeId', 'exitNodeId', 'nodes', 'edges']); register(ids, cfg.id, `${field}.id`, budget);
  const methodId = reference(cfg.methodId, `${field}.methodId`, index.methods, 'method', budget);
  if (index.cfgByMethod.has(methodId)) throw new Error('each method must have exactly one CFG'); index.cfgByMethod.set(methodId, cfg);
  array(cfg.nodes, `${field}.nodes`, budget); array(cfg.edges, `${field}.edges`, budget);
  const graphNodes = new Set<string>(); const nodeOrdinals = new Set<number>(); const edgeOrdinals = new Set<number>();
  for (const [position, raw] of cfg.nodes.entries()) {
    const nodeField = `${field}.nodes[${position}]`; object(raw, nodeField, budget); enumValue(raw.kind, `${nodeField}.kind`, nodeKinds);
    const base = ['id', 'kind', 'ordinal', 'origin', 'confidence', 'evidenceIds']; const required = raw.kind === 'CALL' ? [...base, 'callSiteId'] : raw.kind === 'CATCH' ? [...base, 'exceptionTypeFqn'] : raw.kind === 'OPAQUE_DECISION' ? [...base, 'reason'] : base;
    keys(raw, nodeField, required); const nodeId = register(ids, raw.id, `${nodeField}.id`, budget); graphNodes.add(nodeId); index.nodes.set(nodeId, raw); integer(raw.ordinal, `${nodeField}.ordinal`); if (nodeOrdinals.has(raw.ordinal as number)) throw new Error('CFG node ordinal must be unique'); nodeOrdinals.add(raw.ordinal as number); fact(raw, nodeField, evidence, budget);
    if (raw.kind === 'CALL') { const callSiteId = reference(raw.callSiteId, `${nodeField}.callSiteId`, new Set(index.callSites.keys()), 'call site', budget); if (index.callSites.get(callSiteId)?.callerMethodId !== methodId) throw new Error(`call site ${callSiteId} caller method does not match CFG method`); }
    if (raw.kind === 'CATCH') string(raw.exceptionTypeFqn, `${nodeField}.exceptionTypeFqn`, budget); if (raw.kind === 'OPAQUE_DECISION') string(raw.reason, `${nodeField}.reason`, budget);
  }
  reference(cfg.entryNodeId, `${field}.entryNodeId`, graphNodes, 'CFG node', budget); reference(cfg.exitNodeId, `${field}.exitNodeId`, graphNodes, 'CFG node', budget);
  if (index.nodes.get(cfg.entryNodeId as string)?.kind !== 'ENTRY' || index.nodes.get(cfg.exitNodeId as string)?.kind !== 'EXIT') throw new Error('CFG entry and exit node kinds are invalid');
  const outgoing = new Map<string, string[]>();
  for (const [position, raw] of cfg.edges.entries()) {
    const edgeField = `${field}.edges[${position}]`; object(raw, edgeField, budget); enumValue(raw.kind, `${edgeField}.kind`, edgeKinds);
    const base = ['id', 'kind', 'fromNodeId', 'toNodeId', 'ordinal', 'origin', 'confidence', 'evidenceIds']; const required = raw.kind === 'CASE' ? [...base, 'caseValue'] : base; const optional = raw.kind === 'EXCEPTION' ? ['exceptionTypeFqn'] : [];
    keys(raw, edgeField, required, optional); const edgeId = register(ids, raw.id, `${edgeField}.id`, budget); index.edges.set(edgeId, raw); integer(raw.ordinal, `${edgeField}.ordinal`); if (edgeOrdinals.has(raw.ordinal as number)) throw new Error('CFG edge ordinal must be unique'); edgeOrdinals.add(raw.ordinal as number); fact(raw, edgeField, evidence, budget);
    reference(raw.fromNodeId, `${edgeField}.fromNodeId`, graphNodes, 'CFG node', budget); reference(raw.toNodeId, `${edgeField}.toNodeId`, graphNodes, 'CFG node', budget); if (raw.kind === 'CASE') safeValue(raw.caseValue, `${edgeField}.caseValue`, budget); if (raw.exceptionTypeFqn !== undefined) string(raw.exceptionTypeFqn, `${edgeField}.exceptionTypeFqn`, budget);
    const children = outgoing.get(raw.fromNodeId as string) ?? []; children.push(raw.toNodeId as string); outgoing.set(raw.fromNodeId as string, children);
  }
  const reached = new Set<string>([cfg.entryNodeId as string]); const queue = [cfg.entryNodeId as string]; while (queue.length) for (const next of outgoing.get(queue.shift()!) ?? []) if (!reached.has(next)) { reached.add(next); queue.push(next); }
  for (const nodeId of graphNodes) if (!reached.has(nodeId)) throw new Error(`CFG node ${nodeId} is not reachable from ENTRY`);
  const calls = new Map<string, number>();
  for (const nodeId of graphNodes) { const node = index.nodes.get(nodeId)!; if (node.kind === 'CALL') calls.set(node.callSiteId as string, (calls.get(node.callSiteId as string) ?? 0) + 1); }
  for (const [callSiteId, callSite] of index.callSites) if (callSite.callerMethodId === methodId && (calls.get(callSiteId) ?? 0) !== 1) throw new Error(`call site ${callSiteId} must be referenced by exactly one CALL node`);
}

function validateSnapshot(value: unknown): AnalysisSnapshot {
  const budget = new Budget(); object(value, 'snapshot', budget); keys(value, 'snapshot', ['kind', 'schemaVersion', 'id', 'analysisUnits', 'methods', 'callSites', 'relations', 'evidence', 'controlFlowGraphs', 'unresolvedLinks', 'completeness']);
  if (value.kind !== 'analysis_snapshot') throw new Error('kind has an unknown discriminator value'); if (value.schemaVersion !== 1) throw new Error('schemaVersion must be 1');
  const ids = new Set<string>(); register(ids, value.id, 'snapshot.id', budget); for (const name of ['analysisUnits', 'methods', 'callSites', 'relations', 'evidence', 'controlFlowGraphs', 'unresolvedLinks']) array(value[name], `snapshot.${name}`, budget);
  const analysisUnits = value.analysisUnits as unknown[]; const methodsInput = value.methods as unknown[]; const callSitesInput = value.callSites as unknown[]; const relationsInput = value.relations as unknown[]; const evidenceInput = value.evidence as unknown[]; const cfgInput = value.controlFlowGraphs as unknown[]; const unresolvedInput = value.unresolvedLinks as unknown[];
  const units = new Set<string>(); for (const [position, raw] of analysisUnits.entries()) { const field = `analysisUnits[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'name', 'revision']); units.add(register(ids, raw.id, `${field}.id`, budget)); string(raw.name, `${field}.name`, budget); string(raw.revision, `${field}.revision`, budget); }
  const evidence = new Set<string>(); for (const [position, raw] of evidenceInput.entries()) validateEvidence(raw, ids, units, evidence, budget, `evidence[${position}]`);
  for (const [position, raw] of evidenceInput.entries()) {
    const record = raw as ObjectRecord;
    if (record.kind === 'STATIC_RULE') (record.inputEvidenceIds as unknown[]).forEach((item, index) => { if (typeof item !== 'string' || !evidence.has(item)) throw new Error(`evidence[${position}].inputEvidenceIds[${index}] references an unknown evidence`); });
  }
  const methods = new Set<string>(); const methodRecords = new Map<string, ObjectRecord>();
  for (const [position, raw] of methodsInput.entries()) { const field = `methods[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'analysisUnitId', 'ownerClassFqn', 'methodName', 'normalizedJvmDescriptor', 'controlFlowGraphId', 'origin', 'confidence', 'evidenceIds']); const methodId = register(ids, raw.id, `${field}.id`, budget); methods.add(methodId); methodRecords.set(methodId, raw); reference(raw.analysisUnitId, `${field}.analysisUnitId`, units, 'analysis unit', budget); for (const key of ['ownerClassFqn', 'methodName', 'normalizedJvmDescriptor', 'controlFlowGraphId']) string(raw[key], `${field}.${key}`, budget); fact(raw, field, evidence, budget); }
  const callSites = new Map<string, ObjectRecord>(); const callOrdinals = new Map<string, Set<number>>();
  for (const [position, raw] of callSitesInput.entries()) { const field = `callSites[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'callerMethodId', 'ordinal', 'invocationKind', 'declaredOwnerFqn', 'methodName', 'normalizedJvmDescriptor', 'origin', 'confidence', 'evidenceIds']); const callId = register(ids, raw.id, `${field}.id`, budget); reference(raw.callerMethodId, `${field}.callerMethodId`, methods, 'method', budget); integer(raw.ordinal, `${field}.ordinal`); const ordinalSet = callOrdinals.get(raw.callerMethodId as string) ?? new Set<number>(); if (ordinalSet.has(raw.ordinal as number)) throw new Error('call site ordinal must be unique within caller'); ordinalSet.add(raw.ordinal as number); callOrdinals.set(raw.callerMethodId as string, ordinalSet); enumValue(raw.invocationKind, `${field}.invocationKind`, new Set(['STATIC', 'VIRTUAL', 'INTERFACE', 'SPECIAL', 'CONSTRUCTOR'])); for (const key of ['declaredOwnerFqn', 'methodName', 'normalizedJvmDescriptor']) string(raw[key], `${field}.${key}`, budget); fact(raw, field, evidence, budget); callSites.set(callId, raw); }
  const unresolved = new Map<string, ObjectRecord>();
  for (const [position, raw] of unresolvedInput.entries()) { const field = `unresolvedLinks[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'callSiteId', 'reason', 'origin', 'confidence', 'evidenceIds']); const linkId = register(ids, raw.id, `${field}.id`, budget); reference(raw.callSiteId, `${field}.callSiteId`, new Set(callSites.keys()), 'call site', budget); enumValue(raw.reason, `${field}.reason`, new Set(['NO_MATCH', 'INCOMPLETE_CLASSPATH', 'DYNAMIC_TARGET', 'UNSUPPORTED_SYNTAX'])); fact(raw, field, evidence, budget); unresolved.set(linkId, raw); }
  const relations = new Map<string, ObjectRecord>();
  for (const [position, raw] of relationsInput.entries()) { const field = `relations[${position}]`; object(raw, field, budget); enumValue(raw.status, `${field}.status`, new Set(['CONFIRMED', 'PROBABLE', 'CANDIDATE', 'UNRESOLVED'])); const resolved = raw.status !== 'UNRESOLVED'; keys(raw, field, resolved ? ['id', 'status', 'callSiteId', 'targetMethodId', 'origin', 'confidence', 'evidenceIds'] : ['id', 'status', 'callSiteId', 'unresolvedLinkId', 'origin', 'confidence', 'evidenceIds']); const relationId = register(ids, raw.id, `${field}.id`, budget); reference(raw.callSiteId, `${field}.callSiteId`, new Set(callSites.keys()), 'call site', budget); if (resolved) reference(raw.targetMethodId, `${field}.targetMethodId`, methods, 'method', budget); else { const linkId = reference(raw.unresolvedLinkId, `${field}.unresolvedLinkId`, new Set(unresolved.keys()), 'unresolved link', budget); if (unresolved.get(linkId)?.callSiteId !== raw.callSiteId) throw new Error('unresolved relation and link must share call site'); } fact(raw, field, evidence, budget); relations.set(relationId, raw); }
  const index: StaticIndex = { units, methods, callSites, relations, nodes: new Map(), edges: new Map(), cfgByMethod: new Map(), revision: 'BASE' };
  for (const [position, raw] of cfgInput.entries()) { const field = `controlFlowGraphs[${position}]`; object(raw, field, budget); validateCfg(raw, index, ids, evidence, budget, field); }
  for (const [methodId, method] of methodRecords) { if (index.cfgByMethod.get(methodId)?.id !== method.controlFlowGraphId) throw new Error(`method ${methodId} must reference its one CFG`); }
  object(value.completeness, 'completeness', budget); keys(value.completeness, 'completeness', ['complete', 'truncations']); if (typeof value.completeness.complete !== 'boolean') throw new Error('completeness.complete must be boolean'); array(value.completeness.truncations, 'completeness.truncations', budget); for (const [position, raw] of value.completeness.truncations.entries()) { const field = `truncations[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'reason', 'omittedCount']); register(ids, raw.id, `${field}.id`, budget); string(raw.reason, `${field}.reason`, budget); integer(raw.omittedCount, `${field}.omittedCount`); }
  return value as unknown as AnalysisSnapshot;
}

function snapshotContext(context: ValidationContext | undefined): { snapshot: AnalysisSnapshot; index: StaticIndex } {
  if (!context) throw new Error('ValidationContext is required for derived artifacts'); const snapshot = validateSnapshot(context.snapshot); const index = buildIndex(snapshot); if (context.overlay) index.revision = context.overlay.revision; return { snapshot, index };
}
function buildIndex(snapshot: AnalysisSnapshot): StaticIndex {
  const units = new Set(snapshot.analysisUnits.map(item => item.id)); const methods = new Set(snapshot.methods.map(item => item.id)); const callSites = new Map(snapshot.callSites.map(item => [item.id, item as unknown as ObjectRecord])); const relations = new Map(snapshot.relations.map(item => [item.id, item as unknown as ObjectRecord])); const nodes = new Map<string, ObjectRecord>(); const edges = new Map<string, ObjectRecord>(); const cfgByMethod = new Map<string, ObjectRecord>(); for (const cfg of snapshot.controlFlowGraphs) { cfgByMethod.set(cfg.methodId, cfg as unknown as ObjectRecord); for (const node of cfg.nodes) nodes.set(node.id, node as unknown as ObjectRecord); for (const edge of cfg.edges) edges.set(edge.id, edge as unknown as ObjectRecord); } return { units, methods, callSites, relations, nodes, edges, cfgByMethod, revision: 'BASE' };
}

type DefinitionIdSink = (value: unknown) => void;

function definitionRecord(value: unknown): ObjectRecord | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as ObjectRecord : undefined;
}

function collectSnapshotDefinitionIds(value: unknown, add: DefinitionIdSink): void {
  const snapshot = definitionRecord(value); if (!snapshot) return; add(snapshot.id);
  for (const field of ['analysisUnits', 'methods', 'callSites', 'relations', 'evidence', 'unresolvedLinks']) {
    if (Array.isArray(snapshot[field])) for (const raw of snapshot[field]) add(definitionRecord(raw)?.id);
  }
  if (Array.isArray(snapshot.controlFlowGraphs)) for (const raw of snapshot.controlFlowGraphs) {
    const cfg = definitionRecord(raw); if (!cfg) continue; add(cfg.id);
    if (Array.isArray(cfg.nodes)) for (const node of cfg.nodes) add(definitionRecord(node)?.id);
    if (Array.isArray(cfg.edges)) for (const edge of cfg.edges) add(definitionRecord(edge)?.id);
  }
  const completeness = definitionRecord(snapshot.completeness);
  if (Array.isArray(completeness?.truncations)) for (const raw of completeness.truncations) add(definitionRecord(raw)?.id);
}

function collectBehaviorDefinitionIds(value: ObjectRecord, add: DefinitionIdSink): void {
  add(value.id); const pending: Array<{ statement: unknown; depth: number }> = [];
  if (Array.isArray(value.methods)) for (const raw of value.methods) {
    const method = definitionRecord(raw); if (!method) continue; add(method.id);
    if (Array.isArray(method.body)) for (const statement of method.body) pending.push({ statement, depth: 0 });
  }
  const seen = new WeakSet<object>();
  while (pending.length) {
    const { statement: raw, depth } = pending.pop()!; if (depth > LIMITS.depth) throw new Error('statement depth budget exceeded');
    const statement = definitionRecord(raw); if (!statement) continue; if (seen.has(statement)) throw new Error('cyclic Behavior statement body'); seen.add(statement); add(statement.id);
    const nested = (body: unknown): void => { if (Array.isArray(body)) for (const child of body) pending.push({ statement: child, depth: depth + 1 }); };
    if (statement.kind === 'IF') { nested(statement.thenBody); nested(statement.elseBody); }
    else if (statement.kind === 'SWITCH') { if (Array.isArray(statement.cases)) for (const entry of statement.cases) nested(definitionRecord(entry)?.body); nested(definitionRecord(statement.defaultCase)?.body); }
    else if (statement.kind === 'LOOP') nested(statement.body);
    else if (statement.kind === 'TRY') { nested(statement.tryBody); if (Array.isArray(statement.catches)) for (const entry of statement.catches) nested(definitionRecord(entry)?.body); nested(statement.finallyBody); }
    else if (statement.kind === 'OPAQUE_DECISION' && Array.isArray(statement.branches)) for (const entry of statement.branches) nested(definitionRecord(entry)?.body);
  }
}

function collectArtifactDefinitionIds(value: unknown, add: DefinitionIdSink): void {
  const artifact = definitionRecord(value); if (!artifact) return;
  if (artifact.kind === 'behavior_model') return collectBehaviorDefinitionIds(artifact, add);
  add(artifact.id);
  if (artifact.kind === 'semantic_overlay') {
    if (Array.isArray(artifact.evidence)) for (const raw of artifact.evidence) add(definitionRecord(raw)?.id);
    if (Array.isArray(artifact.patches)) for (const raw of artifact.patches) add(definitionRecord(raw)?.id);
  } else if (artifact.kind === 'execution_trace' && Array.isArray(artifact.events)) {
    for (const raw of artifact.events) add(definitionRecord(raw)?.id);
  }
}

function assertArtifactDefinitionIds(value: ObjectRecord, context: ValidationContext): void {
  const occupied = new Set<string>();
  const addOccupied = (candidate: unknown): void => { if (typeof candidate !== 'string') return; if (occupied.has(candidate)) throw new Error(`duplicate ID: ${candidate}`); occupied.add(candidate); };
  collectSnapshotDefinitionIds(context.snapshot, addOccupied);
  const otherArtifacts: unknown[] = [context.overlay, context.behaviorModel, ...(context.scenarios ?? []), ...(context.stubs ?? [])];
  for (const artifact of otherArtifacts) if (artifact !== undefined && artifact !== value) collectArtifactDefinitionIds(artifact, addOccupied);

  const current = new Set<string>();
  const addCurrent = (candidate: unknown): void => { if (typeof candidate !== 'string') return; if (current.has(candidate)) throw new Error(`duplicate ID: ${candidate}`); current.add(candidate); };
  collectArtifactDefinitionIds(value, addCurrent);
  for (const candidate of current) if (occupied.has(candidate)) throw new Error(`duplicate ID: ${candidate}`);
}

function assertRawStatementDepth(model: BehaviorModel): void {
  if (!Array.isArray(model?.methods)) return;
  const seenBodies = new WeakSet<object>();
  const walk = (body: unknown, depth = 0): void => {
    if (depth > LIMITS.depth) throw new Error('statement depth budget exceeded');
    if (!Array.isArray(body)) return; if (seenBodies.has(body)) throw new Error('cyclic Behavior statement body'); seenBodies.add(body);
    for (const raw of body) {
      if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) continue;
      const statement = raw as ObjectRecord;
      if (statement.kind === 'IF') { walk(statement.thenBody, depth + 1); walk(statement.elseBody, depth + 1); }
      else if (statement.kind === 'SWITCH') { if (Array.isArray(statement.cases)) for (const entry of statement.cases) walk((entry as ObjectRecord).body, depth + 1); walk((statement.defaultCase as ObjectRecord | undefined)?.body, depth + 1); }
      else if (statement.kind === 'LOOP') walk(statement.body, depth + 1);
      else if (statement.kind === 'TRY') { walk(statement.tryBody, depth + 1); if (Array.isArray(statement.catches)) for (const entry of statement.catches) walk((entry as ObjectRecord).body, depth + 1); walk(statement.finallyBody, depth + 1); }
      else if (statement.kind === 'OPAQUE_DECISION' && Array.isArray(statement.branches)) for (const entry of statement.branches) walk((entry as ObjectRecord).body, depth + 1);
    }
    seenBodies.delete(body);
  };
  for (const method of model.methods) if (method !== null && typeof method === 'object' && !Array.isArray(method)) walk((method as unknown as ObjectRecord).body);
}

function validateOverlay(value: unknown, context: ValidationContext): SemanticOverlay {
  const { snapshot, index } = snapshotContext(context); const budget = new Budget(); object(value, 'overlay', budget); keys(value, 'overlay', ['kind', 'schemaVersion', 'id', 'snapshotId', 'revision', 'evidence', 'patches']); if (value.kind !== 'semantic_overlay') throw new Error('kind has an unknown discriminator value'); if (value.schemaVersion !== 1) throw new Error('schemaVersion must be 1'); id(value.id, 'overlay.id', budget); if (value.snapshotId !== snapshot.id) throw new Error('overlay snapshot mismatch'); string(value.revision, 'overlay.revision', budget); array(value.evidence, 'overlay.evidence', budget); array(value.patches, 'overlay.patches', budget); const evidence = new Set<string>(); const patches = new Set<string>();
  for (const [position, raw] of value.evidence.entries()) { const field = `overlay.evidence[${position}]`; object(raw, field, budget); keys(raw, field, ['kind', 'id', 'origin', 'note']); if (raw.kind !== 'HUMAN_NOTE' || raw.origin !== 'HUMAN_ASSERTION') throw new Error(`${field} has an unknown discriminator value`); const noteId = raw.id; id(noteId, `${field}.id`, budget); if (evidence.has(noteId)) throw new Error('duplicate ID'); evidence.add(noteId); string(raw.note, `${field}.note`, budget); }
  const targetKinds = new Set<string>();
  for (const [position, raw] of value.patches.entries()) { const field = `overlay.patches[${position}]`; object(raw, field, budget); enumValue(raw.kind, `${field}.kind`, new Set(['SET_METHOD_DESCRIPTION', 'SET_CONTROL_DESCRIPTION', 'SELECT_CALL_RELATION', 'MARK_EXTERNAL_BOUNDARY'])); const base = ['id', 'kind', 'evidenceIds']; const required = raw.kind === 'SET_METHOD_DESCRIPTION' ? [...base, 'methodId', 'description'] : raw.kind === 'SET_CONTROL_DESCRIPTION' ? [...base, 'controlNodeId', 'description'] : raw.kind === 'SELECT_CALL_RELATION' ? [...base, 'callSiteId', 'relationId'] : [...base, 'callSiteId']; keys(raw, field, required); id(raw.id, `${field}.id`, budget); if (patches.has(raw.id as string)) throw new Error('duplicate ID'); patches.add(raw.id as string); array(raw.evidenceIds, `${field}.evidenceIds`, budget); raw.evidenceIds.forEach((item, i) => reference(item, `${field}.evidenceIds[${i}]`, evidence, 'human evidence', budget)); let target = ''; if (raw.methodId) { target = raw.methodId as string; reference(raw.methodId, `${field}.methodId`, index.methods, 'method', budget); string(raw.description, `${field}.description`, budget); } if (raw.controlNodeId) { target = raw.controlNodeId as string; reference(raw.controlNodeId, `${field}.controlNodeId`, new Set(index.nodes.keys()), 'control node', budget); string(raw.description, `${field}.description`, budget); } if (raw.callSiteId) { target = raw.callSiteId as string; reference(raw.callSiteId, `${field}.callSiteId`, new Set(index.callSites.keys()), 'call site', budget); } if (raw.relationId) { const relationId = reference(raw.relationId, `${field}.relationId`, new Set(index.relations.keys()), 'relation', budget); if (index.relations.get(relationId)?.callSiteId !== raw.callSiteId) throw new Error('selected relation must belong to call site'); } const targetKind = `${raw.kind}:${target}`; if (targetKinds.has(targetKind)) throw new Error('duplicate patch target and kind'); targetKinds.add(targetKind); }
  return value as unknown as SemanticOverlay;
}

function expression(value: unknown, field: string, budget: Budget, depth = 0): void {
  if (depth > LIMITS.depth) throw new Error(`${field} exceeds expression depth budget`);
  object(value, field, budget); enumValue(value.kind, `${field}.kind`, new Set(['LITERAL', 'INPUT', 'ARGUMENT', 'LOCAL', 'GET', 'UNARY', 'BINARY']));
  if (value.kind === 'LITERAL') { keys(value, field, ['kind', 'value']); return safeValue(value.value, `${field}.value`, budget); }
  if (value.kind === 'INPUT' || value.kind === 'LOCAL') { keys(value, field, ['kind', 'name']); return string(value.name, `${field}.name`, budget); }
  if (value.kind === 'ARGUMENT') { keys(value, field, ['kind', 'index']); return integer(value.index, `${field}.index`); }
  if (value.kind === 'GET') { keys(value, field, ['kind', 'target', 'key']); expression(value.target, `${field}.target`, budget, depth + 1); return string(value.key, `${field}.key`, budget); }
  if (value.kind === 'UNARY') { keys(value, field, ['kind', 'operator', 'operand']); enumValue(value.operator, `${field}.operator`, new Set(['NOT', 'NEGATE', 'IS_NULL', 'IS_NOT_NULL'])); return expression(value.operand, `${field}.operand`, budget, depth + 1); }
  keys(value, field, ['kind', 'operator', 'left', 'right']); enumValue(value.operator, `${field}.operator`, new Set(['EQ', 'NE', 'LT', 'LTE', 'GT', 'GTE', 'AND', 'OR', 'ADD', 'SUBTRACT', 'MULTIPLY', 'DIVIDE', 'IN'])); expression(value.left, `${field}.left`, budget, depth + 1); expression(value.right, `${field}.right`, budget, depth + 1);
}

function validateBehavior(value: unknown, context: ValidationContext): BehaviorModel {
  const budget = new Budget(); assertRawStatementDepth(value as BehaviorModel); const { snapshot, index } = snapshotContext(context); if (context.overlay) validateOverlay(context.overlay, { ...context, overlay: undefined }); activeBehaviorBudget = budget;
  try {
  object(value, 'behaviorModel', budget); keys(value, 'behaviorModel', ['kind', 'schemaVersion', 'id', 'snapshotId', 'semanticRevision', 'entryMethodId', 'methods']); if (value.kind !== 'behavior_model') throw new Error('kind has an unknown discriminator value'); if (value.schemaVersion !== 1) throw new Error('schemaVersion must be 1'); id(value.id, 'behaviorModel.id', budget); if (value.snapshotId !== snapshot.id) throw new Error('behaviorModel snapshot mismatch'); string(value.semanticRevision, 'behaviorModel.semanticRevision', budget); if (value.semanticRevision !== index.revision) throw new Error('behaviorModel revision mismatch'); reference(value.entryMethodId, 'behaviorModel.entryMethodId', index.methods, 'method', budget); array(value.methods, 'behaviorModel.methods'); const behaviorMethodIds = new Set<string>(); const statementIds = new Set<string>();
  const walk = (body: unknown, methodId: string, field: string): void => { array(body, field); for (const [position, raw] of body.entries()) { const statementField = `${field}[${position}]`; object(raw, statementField, budget); enumValue(raw.kind, `${statementField}.kind`, new Set(['SET_LOCAL', 'CALL', 'IF', 'SWITCH', 'LOOP', 'TRY', 'RETURN', 'THROW', 'SIDE_EFFECT', 'OPAQUE_DECISION'])); id(raw.id, `${statementField}.id`, budget); if (statementIds.has(raw.id as string)) throw new Error('duplicate ID'); statementIds.add(raw.id as string); reference(raw.controlNodeId, `${statementField}.controlNodeId`, new Set(index.nodes.keys()), 'control node', budget); if (index.cfgByMethod.get(methodId)?.nodes instanceof Array && !(index.cfgByMethod.get(methodId)?.nodes as unknown[]).some(node => (node as ObjectRecord).id === raw.controlNodeId)) throw new Error('statement control node must belong to method'); const base = ['id', 'kind', 'controlNodeId']; if (raw.kind === 'RETURN') { keys(raw, statementField, base, ['value']); if (raw.value !== undefined) expression(raw.value, `${statementField}.value`, budget); continue; } if (raw.kind === 'THROW') { keys(raw, statementField, [...base, 'errorType'], ['value']); string(raw.errorType, `${statementField}.errorType`, budget); if (raw.value !== undefined) expression(raw.value, `${statementField}.value`, budget); continue; } if (raw.kind === 'SET_LOCAL') { keys(raw, statementField, [...base, 'name', 'value']); string(raw.name, `${statementField}.name`, budget); expression(raw.value, `${statementField}.value`, budget); continue; } if (raw.kind === 'CALL') { keys(raw, statementField, [...base, 'callSiteId', 'args', 'dispatch'], ['assignTo']); reference(raw.callSiteId, `${statementField}.callSiteId`, new Set(index.callSites.keys()), 'call site', budget); array(raw.args, `${statementField}.args`); raw.args.forEach((arg, index) => expression(arg, `${statementField}.args[${index}]`, budget)); if (raw.assignTo !== undefined) string(raw.assignTo, `${statementField}.assignTo`, budget); object(raw.dispatch, `${statementField}.dispatch`, budget); if (raw.dispatch.kind === 'INTERNAL') { keys(raw.dispatch, `${statementField}.dispatch`, ['kind', 'relationId', 'targetMethodId']); const relationId = reference(raw.dispatch.relationId, `${statementField}.dispatch.relationId`, new Set(index.relations.keys()), 'relation', budget); reference(raw.dispatch.targetMethodId, `${statementField}.dispatch.targetMethodId`, index.methods, 'method', budget); const relation = index.relations.get(relationId)!; if (relation.callSiteId !== raw.callSiteId || relation.targetMethodId !== raw.dispatch.targetMethodId) throw new Error('internal dispatch must match relation'); } else { keys(raw.dispatch, `${statementField}.dispatch`, ['kind']); if (raw.dispatch.kind !== 'EXTERNAL') throw new Error('dispatch.kind has an unknown discriminator value'); } continue; } if (raw.kind === 'IF') { keys(raw, statementField, [...base, 'condition', 'trueEdgeId', 'falseEdgeId', 'thenBody', 'elseBody']); expression(raw.condition, `${statementField}.condition`, budget); reference(raw.trueEdgeId, `${statementField}.trueEdgeId`, new Set(index.edges.keys()), 'control edge', budget); reference(raw.falseEdgeId, `${statementField}.falseEdgeId`, new Set(index.edges.keys()), 'control edge', budget); walk(raw.thenBody, methodId, `${statementField}.thenBody`); walk(raw.elseBody, methodId, `${statementField}.elseBody`); continue; } if (raw.kind === 'SWITCH') { keys(raw, statementField, [...base, 'selector', 'cases', 'defaultCase']); expression(raw.selector, `${statementField}.selector`, budget); array(raw.cases, `${statementField}.cases`); raw.cases.forEach((entry, indexValue) => { const caseField = `${statementField}.cases[${indexValue}]`; object(entry, caseField, budget); keys(entry, caseField, ['edgeId', 'value', 'body']); reference(entry.edgeId, `${caseField}.edgeId`, new Set(index.edges.keys()), 'control edge', budget); safeValue(entry.value, `${caseField}.value`, budget); walk(entry.body, methodId, `${caseField}.body`); }); object(raw.defaultCase, `${statementField}.defaultCase`, budget); keys(raw.defaultCase, `${statementField}.defaultCase`, ['edgeId', 'body']); reference(raw.defaultCase.edgeId, `${statementField}.defaultCase.edgeId`, new Set(index.edges.keys()), 'control edge', budget); walk(raw.defaultCase.body, methodId, `${statementField}.defaultCase.body`); continue; } if (raw.kind === 'LOOP') { keys(raw, statementField, [...base, 'iterationSource', 'bodyEdgeId', 'backEdgeId', 'exitEdgeId', 'body'], ['itemLocal']); expression(raw.iterationSource, `${statementField}.iterationSource`, budget); for (const key of ['bodyEdgeId', 'backEdgeId', 'exitEdgeId']) reference(raw[key], `${statementField}.${key}`, new Set(index.edges.keys()), 'control edge', budget); if (raw.itemLocal !== undefined) string(raw.itemLocal, `${statementField}.itemLocal`, budget); walk(raw.body, methodId, `${statementField}.body`); continue; } if (raw.kind === 'TRY') { keys(raw, statementField, [...base, 'tryBody', 'catches', 'finallyBody']); walk(raw.tryBody, methodId, `${statementField}.tryBody`); array(raw.catches, `${statementField}.catches`); raw.catches.forEach((entry, indexValue) => { const catchField = `${statementField}.catches[${indexValue}]`; object(entry, catchField, budget); keys(entry, catchField, ['controlNodeId', 'body']); reference(entry.controlNodeId, `${catchField}.controlNodeId`, new Set(index.nodes.keys()), 'control node', budget); walk(entry.body, methodId, `${catchField}.body`); }); walk(raw.finallyBody, methodId, `${statementField}.finallyBody`); continue; } if (raw.kind === 'SIDE_EFFECT') { keys(raw, statementField, [...base, 'effectKind'], ['payload']); string(raw.effectKind, `${statementField}.effectKind`, budget); if (raw.payload !== undefined) safeValue(raw.payload, `${statementField}.payload`, budget); continue; } keys(raw, statementField, [...base, 'branches']); array(raw.branches, `${statementField}.branches`); raw.branches.forEach((entry, indexValue) => { const branchField = `${statementField}.branches[${indexValue}]`; object(entry, branchField, budget); keys(entry, branchField, ['edgeId', 'body']); reference(entry.edgeId, `${branchField}.edgeId`, new Set(index.edges.keys()), 'control edge', budget); walk(entry.body, methodId, `${branchField}.body`); }); } };
  for (const [position, raw] of value.methods.entries()) { const field = `behaviorModel.methods[${position}]`; object(raw, field, budget); keys(raw, field, ['id', 'methodId', 'parameterNames', 'body']); id(raw.id, `${field}.id`, budget); if (behaviorMethodIds.has(raw.id as string)) throw new Error('duplicate ID'); behaviorMethodIds.add(raw.id as string); const methodId = reference(raw.methodId, `${field}.methodId`, index.methods, 'method', budget); array(raw.parameterNames, `${field}.parameterNames`); raw.parameterNames.forEach((name, indexValue) => string(name, `${field}.parameterNames[${indexValue}]`, budget)); walk(raw.body, methodId, `${field}.body`); }
  assertBehaviorMethodEntry(value as unknown as BehaviorModel);
  assertBehaviorCfgSemantics(value as unknown as BehaviorModel, index);
  return value as unknown as BehaviorModel;
  } finally { activeBehaviorBudget = undefined; }
}

function assertBehaviorMethodEntry(behavior: BehaviorModel): void {
  const methodIds = new Set<string>();
  for (const method of behavior.methods) { if (methodIds.has(method.methodId)) throw new Error('BehaviorMethod.methodId must be unique'); methodIds.add(method.methodId); }
  if ((behavior.methods.filter(method => method.methodId === behavior.entryMethodId)).length !== 1) throw new Error('entryMethodId must resolve to exactly one BehaviorMethod');
}

function assertBehaviorCfgSemantics(behavior: BehaviorModel, index: StaticIndex): void {
  const nodeFor = (methodId: string, nodeId: string, kinds?: readonly string[]): ObjectRecord => {
    const cfg = index.cfgByMethod.get(methodId);
    const node = cfg?.nodes instanceof Array ? (cfg.nodes as ObjectRecord[]).find(item => item.id === nodeId) : undefined;
    if (!node) throw new Error('statement control node must belong to method');
    if (kinds && !kinds.includes(node.kind as string)) throw new Error(`statement control node has incompatible kind for ${kinds.join('/')}`);
    return node;
  };
  const edgeFor = (methodId: string, nodeId: string, edgeId: string, kinds: readonly string[]): ObjectRecord => {
    const cfg = index.cfgByMethod.get(methodId);
    const edge = cfg?.edges instanceof Array ? (cfg.edges as ObjectRecord[]).find(item => item.id === edgeId) : undefined;
    if (!edge || edge.fromNodeId !== nodeId || !kinds.includes(edge.kind as string)) throw new Error('statement control edge has incompatible CFG semantics');
    return edge;
  };
  const backEdgeFor = (methodId: string, nodeId: string, bodyEdgeId: string, edgeId: string): ObjectRecord => {
    const cfg = index.cfgByMethod.get(methodId);
    const edges = cfg?.edges instanceof Array ? cfg.edges as ObjectRecord[] : [];
    const bodyEdge = edges.find(item => item.id === bodyEdgeId); const edge = edges.find(item => item.id === edgeId);
    if (!bodyEdge || !edge || edge.kind !== 'BACK' || edge.toNodeId !== nodeId || edge.fromNodeId === nodeId) throw new Error('LOOP BACK edge must target its loop head from the body region');
    const reached = new Set<string>(); const pending = [bodyEdge.toNodeId as string];
    while (pending.length) {
      const current = pending.pop()!; if (current === nodeId || reached.has(current)) continue; reached.add(current);
      for (const candidate of edges) if (candidate.fromNodeId === current && candidate.toNodeId !== nodeId) pending.push(candidate.toNodeId as string);
    }
    if (!reached.has(edge.fromNodeId as string)) throw new Error('LOOP BACK edge source must belong to the body region');
    return edge;
  };
  const walk = (body: readonly import('@/types/code-logic').Statement[], methodId: string, depth = 0): void => {
    if (depth > LIMITS.depth) throw new Error('statement depth budget exceeded');
    for (const statement of body) {
      if (statement.kind === 'CALL') {
        const node = nodeFor(methodId, statement.controlNodeId, ['CALL']);
        const callSite = index.callSites.get(statement.callSiteId);
        if (node.callSiteId !== statement.callSiteId || callSite?.callerMethodId !== methodId) throw new Error('CALL statement must exactly match its CALL node and caller method');
      } else if (statement.kind === 'IF') {
        nodeFor(methodId, statement.controlNodeId, ['CONDITION']);
        edgeFor(methodId, statement.controlNodeId, statement.trueEdgeId, ['TRUE']);
        edgeFor(methodId, statement.controlNodeId, statement.falseEdgeId, ['FALSE']);
        walk(statement.thenBody, methodId, depth + 1); walk(statement.elseBody, methodId, depth + 1);
      } else if (statement.kind === 'SWITCH') {
        nodeFor(methodId, statement.controlNodeId, ['CONDITION']);
        for (const entry of statement.cases) { edgeFor(methodId, statement.controlNodeId, entry.edgeId, ['CASE']); walk(entry.body, methodId, depth + 1); }
        edgeFor(methodId, statement.controlNodeId, statement.defaultCase.edgeId, ['DEFAULT']); walk(statement.defaultCase.body, methodId, depth + 1);
      } else if (statement.kind === 'LOOP') {
        nodeFor(methodId, statement.controlNodeId, ['LOOP_HEAD']);
        edgeFor(methodId, statement.controlNodeId, statement.bodyEdgeId, ['NEXT', 'TRUE']);
        backEdgeFor(methodId, statement.controlNodeId, statement.bodyEdgeId, statement.backEdgeId);
        edgeFor(methodId, statement.controlNodeId, statement.exitEdgeId, ['NEXT', 'FALSE']);
        walk(statement.body, methodId, depth + 1);
      } else if (statement.kind === 'OPAQUE_DECISION') {
        nodeFor(methodId, statement.controlNodeId, ['OPAQUE_DECISION']);
        for (const entry of statement.branches) { edgeFor(methodId, statement.controlNodeId, entry.edgeId, ['NEXT', 'TRUE', 'FALSE', 'CASE', 'DEFAULT']); walk(entry.body, methodId, depth + 1); }
      } else if (statement.kind === 'TRY') {
        nodeFor(methodId, statement.controlNodeId, ['TRY']);
        walk(statement.tryBody, methodId, depth + 1);
        for (const entry of statement.catches) { nodeFor(methodId, entry.controlNodeId, ['CATCH']); walk(entry.body, methodId, depth + 1); }
        walk(statement.finallyBody, methodId, depth + 1);
      }
    }
  };
  for (const method of behavior.methods) walk(method.body, method.methodId);
}

function validateStub(value: unknown, index: StaticIndex, budget: Budget): StubDefinition {
  object(value, 'stub', budget); enumValue(value.kind, 'stub.kind', new Set(['stub_definition'])); enumValue(value.mode, 'stub.mode', new Set(['RETURN', 'THROW'])); keys(value, 'stub', value.mode === 'RETURN' ? ['kind', 'id', 'callSiteId', 'mode', 'value'] : ['kind', 'id', 'callSiteId', 'mode', 'errorType'], value.mode === 'THROW' ? ['value'] : []); id(value.id, 'stub.id', budget); reference(value.callSiteId, 'stub.callSiteId', new Set(index.callSites.keys()), 'call site', budget); if (value.mode === 'RETURN') safeValue(value.value, 'stub.value', budget); else { string(value.errorType, 'stub.errorType', budget); if (value.value !== undefined) safeValue(value.value, 'stub.value', budget); } return value as unknown as StubDefinition;
}

function validateScenario(value: unknown, context: ValidationContext): Scenario {
  const { snapshot, index } = snapshotContext(context);
  if (!context.behaviorModel) throw new Error('behaviorModel is required in ValidationContext');
  const behavior = validateBehavior(context.behaviorModel, context);
  const budget = new Budget(); object(value, 'scenario', budget);
  keys(value, 'scenario', ['kind', 'id', 'snapshotId', 'behaviorModelId', 'name', 'inputs', 'branchOverrides', 'stubIds', 'limits']);
  if (value.kind !== 'scenario') throw new Error('kind has an unknown discriminator value');
  id(value.id, 'scenario.id', budget);
  if (value.snapshotId !== snapshot.id || value.behaviorModelId !== behavior.id) throw new Error('scenario snapshot or behavior model mismatch');
  string(value.name, 'scenario.name', budget); object(value.inputs, 'scenario.inputs', budget);
  for (const [name, input] of Object.entries(value.inputs)) {
    if (dangerousKeys.has(name)) throw new Error('scenario inputs contain dangerous SafeValue key');
    string(name, 'scenario input key', budget); safeValue(input, `scenario.inputs.${name}`, budget);
  }
  array(value.branchOverrides, 'scenario.branchOverrides', budget); const overrides = new Set<string>();
  for (const [position, raw] of value.branchOverrides.entries()) {
    const field = `scenario.branchOverrides[${position}]`; object(raw, field, budget); keys(raw, field, ['controlNodeId', 'edgeId']);
    const nodeId = reference(raw.controlNodeId, `${field}.controlNodeId`, new Set(index.nodes.keys()), 'control node', budget);
    const edgeId = reference(raw.edgeId, `${field}.edgeId`, new Set(index.edges.keys()), 'control edge', budget);
    if (index.nodes.get(nodeId)?.kind !== 'OPAQUE_DECISION' || index.edges.get(edgeId)?.fromNodeId !== nodeId) throw new Error('branch override must select an OPAQUE_DECISION outgoing edge');
    if (overrides.has(nodeId)) throw new Error('scenario may contain only one branch override per control node'); overrides.add(nodeId);
  }
  array(value.stubIds, 'scenario.stubIds', budget); const stubRecords = context.stubs ?? []; const stubs = new Map<string, StubDefinition>();
  for (const raw of stubRecords) { const stub = validateStub(raw, index, budget); if (stubs.has(stub.id)) throw new Error('duplicate ID'); stubs.set(stub.id, stub); }
  const callSiteStubs = new Set<string>();
  for (const [position, stubId] of value.stubIds.entries()) {
    const stub = stubs.get(reference(stubId, `scenario.stubIds[${position}]`, new Set(stubs.keys()), 'stub', budget))!;
    if (callSiteStubs.has(stub.callSiteId)) throw new Error('scenario may contain only one stub per call site'); callSiteStubs.add(stub.callSiteId);
  }
  object(value.limits, 'scenario.limits', budget); keys(value.limits, 'scenario.limits', ['maxSteps', 'maxLoopIterations', 'maxCallDepth', 'maxEvents', 'maxOutputBytes']);
  for (const key of Object.keys(value.limits)) integer(value.limits[key], `scenario.limits.${key}`, 1);
  return value as unknown as Scenario;
}

function validateTrace(value: unknown, context: ValidationContext): ExecutionTrace {
  const { snapshot, index } = snapshotContext(context);
  if (!context.behaviorModel || !context.scenarios) throw new Error('behaviorModel and scenarios are required in ValidationContext');
  const behavior = validateBehavior(context.behaviorModel, context);
  const scenarios = new Map(context.scenarios.map(item => [item.id, item])); const budget = new Budget(); object(value, 'trace', budget);
  keys(value, 'trace', ['kind', 'schemaVersion', 'id', 'snapshotId', 'semanticRevision', 'behaviorModelId', 'scenarioId', 'origin', 'events', 'outcome', 'coverage']);
  if (value.kind !== 'execution_trace') throw new Error('kind has an unknown discriminator value'); if (value.schemaVersion !== 1) throw new Error('schemaVersion must be 1');
  id(value.id, 'trace.id', budget); if (value.snapshotId !== snapshot.id) throw new Error('trace snapshot mismatch');
  string(value.semanticRevision, 'trace.semanticRevision', budget);
  if (value.semanticRevision !== index.revision || value.semanticRevision !== behavior.semanticRevision) throw new Error('trace revision mismatch');
  if (value.behaviorModelId !== behavior.id) throw new Error('trace behavior model mismatch');
  const scenario = scenarios.get(value.scenarioId as string); if (!scenario) throw new Error('trace scenario reference is missing'); validateScenario(scenario, context);
  enumValue(value.origin, 'trace.origin', new Set(['PYTHON_SEMANTIC_SURROGATE', 'IMPORTED_RUNTIME'])); array(value.events, 'trace.events', budget);
  const statementMethods = new Map<string, string>(); const statements = new Map<string, import('@/types/code-logic').Statement>(); const behaviorCalls = new Map<string, import('@/types/code-logic').Statement[]>();
  const collectStatements = (body: readonly import('@/types/code-logic').Statement[], methodId: string): void => {
    for (const statement of body) { statementMethods.set(statement.id, methodId); statements.set(statement.id, statement); if (statement.kind === 'CALL') { const key = `${methodId}:${statement.callSiteId}`; behaviorCalls.set(key, [...(behaviorCalls.get(key) ?? []), statement]); }
      if (statement.kind === 'IF') { collectStatements(statement.thenBody, methodId); collectStatements(statement.elseBody, methodId); }
      else if (statement.kind === 'SWITCH') { for (const entry of statement.cases) collectStatements(entry.body, methodId); collectStatements(statement.defaultCase.body, methodId); }
      else if (statement.kind === 'LOOP') collectStatements(statement.body, methodId);
      else if (statement.kind === 'TRY') { collectStatements(statement.tryBody, methodId); for (const entry of statement.catches) collectStatements(entry.body, methodId); collectStatements(statement.finallyBody, methodId); }
      else if (statement.kind === 'OPAQUE_DECISION') for (const entry of statement.branches) collectStatements(entry.body, methodId);
    }
  };
  for (const method of behavior.methods) collectStatements(method.body, method.methodId);
  const selectedStubs = new Map<string, StubDefinition>(); for (const stub of context.stubs ?? []) if (scenario.stubIds.includes(stub.id)) selectedStubs.set(stub.id, stub);
  const belongsToMethod = (methodId: string, itemId: string, property: 'nodes' | 'edges'): boolean => {
    const cfg = index.cfgByMethod.get(methodId); return cfg?.[property] instanceof Array && (cfg[property] as ObjectRecord[]).some(item => item.id === itemId);
  };
  const ids = new Set<string>(); const seen = { methods: new Set<string>(), nodes: new Set<string>(), edges: new Set<string>(), calls: new Set<string>(), relations: new Set<string>() };
  let previous = -1; let last: ObjectRecord | undefined;
  for (const [position, raw] of value.events.entries()) {
    const field = `trace.events[${position}]`; object(raw, field, budget);
    register(ids, raw.id, `${field}.id`, budget); integer(raw.seq, `${field}.seq`, 0); if ((raw.seq as number) <= previous) throw new Error('event sequence numbers must be strictly increasing'); previous = raw.seq as number;
    enumValue(raw.kind, `${field}.kind`, eventKinds); const eventFields: Record<string, string[]> = { CONDITION_EVALUATED: ['controlNodeId', 'value'], BRANCH_TAKEN: ['controlNodeId', 'controlEdgeId'], LOOP_ENTER: ['controlNodeId'], LOOP_ITERATION: ['controlNodeId'], LOOP_EXIT: ['controlNodeId'], CALL: ['statementId', 'callSiteId'], RETURN: ['statementId'], STUB_MATCHED: ['callSiteId', 'stubId'], THROW: ['statementId', 'errorType'], CATCH: ['controlNodeId'], FINALLY: ['controlNodeId'], SIDE_EFFECT: ['statementId'] }; const eventOptional: Record<string, string[]> = { CALL: ['relationId'], RETURN: ['value'], THROW: ['value'], SIDE_EFFECT: ['value'] }; keys(raw, field, ['id', 'seq', 'kind', 'methodId', ...(eventFields[raw.kind as string] ?? [])], eventOptional[raw.kind as string] ?? []);
    const methodId = reference(raw.methodId, `${field}.methodId`, index.methods, 'method', budget); seen.methods.add(methodId);
    let statement: import('@/types/code-logic').Statement | undefined; if (raw.statementId !== undefined) { const statementId = reference(raw.statementId, `${field}.statementId`, new Set(statementMethods.keys()), 'behavior statement', budget); if (statementMethods.get(statementId) !== methodId) throw new Error('trace statement must belong to event method'); statement = statements.get(statementId); }
    let controlNode: ObjectRecord | undefined; if (raw.controlNodeId !== undefined) { const nodeId = reference(raw.controlNodeId, `${field}.controlNodeId`, new Set(index.nodes.keys()), 'control node', budget); if (!belongsToMethod(methodId, nodeId, 'nodes')) throw new Error('trace control node must belong to event method'); controlNode = index.nodes.get(nodeId); seen.nodes.add(nodeId); }
    let controlEdge: ObjectRecord | undefined; if (raw.controlEdgeId !== undefined) { const edgeId = reference(raw.controlEdgeId, `${field}.controlEdgeId`, new Set(index.edges.keys()), 'control edge', budget); if (!belongsToMethod(methodId, edgeId, 'edges')) throw new Error('trace control edge must belong to event method'); controlEdge = index.edges.get(edgeId); seen.edges.add(edgeId); }
    let callSiteId: string | undefined; if (raw.callSiteId !== undefined) { callSiteId = reference(raw.callSiteId, `${field}.callSiteId`, new Set(index.callSites.keys()), 'call site', budget); if (index.callSites.get(callSiteId)?.callerMethodId !== methodId) throw new Error('trace call site must belong to event method'); seen.calls.add(callSiteId); }
    if (raw.relationId !== undefined) { const relationId = reference(raw.relationId, `${field}.relationId`, new Set(index.relations.keys()), 'relation', budget); if (raw.callSiteId === undefined || index.relations.get(relationId)?.callSiteId !== raw.callSiteId) throw new Error('trace relation must match event call site'); seen.relations.add(relationId); }
    if (raw.stubId !== undefined) { const stubId = reference(raw.stubId, `${field}.stubId`, new Set(selectedStubs.keys()), 'scenario-selected stub', budget); if (raw.callSiteId === undefined || selectedStubs.get(stubId)?.callSiteId !== raw.callSiteId) throw new Error('trace stub must match event call site'); }
    if (raw.kind === 'BRANCH_TAKEN') {
      if (controlEdge?.fromNodeId !== raw.controlNodeId || !['CONDITION', 'OPAQUE_DECISION'].includes(controlNode?.kind as string)) throw new Error('trace branch must use a decision node and its outgoing edge');
      if (value.origin === 'PYTHON_SEMANTIC_SURROGATE' && controlNode?.kind === 'OPAQUE_DECISION' && !scenario.branchOverrides.some(override => override.controlNodeId === raw.controlNodeId && override.edgeId === raw.controlEdgeId)) throw new Error('surrogate opaque branch requires a matching scenario BranchOverride');
    }
    if (raw.kind === 'CONDITION_EVALUATED' && !['CONDITION', 'OPAQUE_DECISION'].includes(controlNode?.kind as string)) throw new Error('trace condition event must use a CONDITION or OPAQUE_DECISION node');
    if (['LOOP_ENTER', 'LOOP_ITERATION', 'LOOP_EXIT'].includes(raw.kind as string) && controlNode?.kind !== 'LOOP_HEAD') throw new Error('trace loop event must use a LOOP_HEAD node');
    if (raw.kind === 'CATCH' && controlNode?.kind !== 'CATCH') throw new Error('trace catch event must use a CATCH node');
    if (raw.kind === 'FINALLY' && controlNode?.kind !== 'FINALLY') throw new Error('trace finally event must use a FINALLY node');
    if (raw.kind === 'RETURN' && statement?.kind !== 'RETURN') throw new Error('trace return event must use a RETURN statement');
    if (raw.kind === 'THROW') {
      string(raw.errorType, `${field}.errorType`, budget);
      if (statement?.kind === 'THROW') {
        if (raw.errorType !== statement.errorType) throw new Error('trace throw event must match the THROW statement error type');
      } else if (statement?.kind === 'CALL') {
        if (statement.dispatch.kind !== 'EXTERNAL') throw new Error('trace throw event must use a THROW statement or a stubbed EXTERNAL CALL');
        const stub = [...selectedStubs.values()].find(candidate => candidate.callSiteId === statement.callSiteId);
        if (!stub || stub.mode !== 'THROW' || stub.errorType !== raw.errorType) throw new Error('trace throw from a CALL requires a selected THROW stub with the same error type');
      } else throw new Error('trace throw event must use a THROW statement or a stubbed EXTERNAL CALL');
    }
    if (raw.kind === 'SIDE_EFFECT' && statement?.kind !== 'SIDE_EFFECT') throw new Error('trace side-effect event must use a SIDE_EFFECT statement');
    if (raw.kind === 'CALL') { if (statement?.kind !== 'CALL' || statement.callSiteId !== callSiteId) throw new Error('trace CALL must match a Behavior CALL statement and call site'); if (statement.dispatch.kind === 'INTERNAL' && raw.relationId !== statement.dispatch.relationId) throw new Error('trace CALL relation must match INTERNAL dispatch'); if (statement.dispatch.kind === 'EXTERNAL' && raw.relationId !== undefined) throw new Error('trace EXTERNAL CALL must not carry a relation'); }
    if (raw.kind === 'STUB_MATCHED' && !(behaviorCalls.get(`${methodId}:${callSiteId}`) ?? []).some(candidate => candidate.kind === 'CALL' && candidate.dispatch.kind === 'EXTERNAL')) throw new Error('trace stub must match an EXTERNAL Behavior CALL');
    if (Object.hasOwn(raw, 'value')) safeValue(raw.value, `${field}.value`, budget); last = raw;
  }
  for (const override of scenario.branchOverrides) if ((value.outcome as ObjectRecord).kind !== 'LIMIT_REACHED' && !value.events.some(event => (event as ObjectRecord).kind === 'BRANCH_TAKEN' && (event as ObjectRecord).controlNodeId === override.controlNodeId && (event as ObjectRecord).controlEdgeId === override.edgeId)) throw new Error('opaque override requires a BRANCH_TAKEN trace event');
  object(value.coverage, 'trace.coverage', budget); keys(value.coverage, 'trace.coverage', ['methodIds', 'controlNodeIds', 'controlEdgeIds', 'callSiteIds', 'relationIds']);
  const coverageMap: Array<[string, Set<string>]> = [['methodIds', seen.methods], ['controlNodeIds', seen.nodes], ['controlEdgeIds', seen.edges], ['callSiteIds', seen.calls], ['relationIds', seen.relations]];
  for (const [name, source] of coverageMap) { const coverage = value.coverage[name]; array(coverage, `trace.coverage.${name}`, budget); const items = coverage.map((item, position) => { id(item, `trace.coverage.${name}[${position}]`, budget); return item as string; }); unique(items, `trace.coverage.${name}`); if (items.length !== source.size || items.some(item => !source.has(item))) throw new Error('trace coverage must exactly equal event references'); }
  object(value.outcome, 'trace.outcome', budget); enumValue(value.outcome.kind, 'trace.outcome.kind', new Set(['RETURNED', 'THREW', 'UNSTUBBED_BOUNDARY', 'MISSING_BRANCH_OVERRIDE', 'LIMIT_REACHED', 'MODEL_ERROR']));
  const outcomeRequired: Record<string, string[]> = { RETURNED: ['kind'], THREW: ['kind', 'errorType'], UNSTUBBED_BOUNDARY: ['kind', 'callSiteId'], MISSING_BRANCH_OVERRIDE: ['kind', 'controlNodeId'], LIMIT_REACHED: ['kind', 'limit'], MODEL_ERROR: ['kind', 'code'] };
  const outcomeOptional = ['RETURNED', 'THREW'].includes(value.outcome.kind as string) ? ['value'] : [];
  keys(value.outcome, 'trace.outcome', outcomeRequired[value.outcome.kind as string], outcomeOptional); if (value.outcome.value !== undefined) safeValue(value.outcome.value, 'trace.outcome.value', budget);
  if (value.outcome.kind === 'THREW') { string(value.outcome.errorType, 'trace.outcome.errorType', budget); const lastThrow = [...value.events].reverse().find(event => (event as ObjectRecord).kind === 'THROW') as ObjectRecord | undefined; if (!lastThrow || value.outcome.errorType !== lastThrow.errorType || !sameSafeValue(value.outcome.value, lastThrow.value)) throw new Error('trace outcome is incompatible with terminal THROW'); }
  else if (value.outcome.kind === 'RETURNED') { if (last?.kind === 'METHOD_EXIT') { if (Object.hasOwn(value.outcome, 'value')) throw new Error('METHOD_EXIT outcome must not carry a value'); } else if (last?.kind === 'RETURN') { if (!sameSafeValue(value.outcome.value, last.value)) throw new Error('trace outcome is incompatible with terminal RETURN'); } else throw new Error('trace outcome is incompatible with terminal event'); }
  else if (value.outcome.kind === 'UNSTUBBED_BOUNDARY') { const callSiteId = reference(value.outcome.callSiteId, 'trace.outcome.callSiteId', new Set(index.callSites.keys()), 'call site', budget); const statement = last?.statementId ? statements.get(last.statementId as string) : undefined; if (last?.kind !== 'CALL' || last.callSiteId !== callSiteId || statement?.kind !== 'CALL' || statement.callSiteId !== callSiteId || statement.dispatch.kind !== 'EXTERNAL') throw new Error('UNSTUBBED_BOUNDARY must terminate at an EXTERNAL Behavior CALL'); if ([...selectedStubs.values()].some(stub => stub.callSiteId === callSiteId)) throw new Error('UNSTUBBED_BOUNDARY conflicts with a scenario-selected stub'); }
  else if (value.outcome.kind === 'MISSING_BRANCH_OVERRIDE') { const nodeId = reference(value.outcome.controlNodeId, 'trace.outcome.controlNodeId', new Set(index.nodes.keys()), 'control node', budget); if (index.nodes.get(nodeId)?.kind !== 'OPAQUE_DECISION' || scenario.branchOverrides.some(override => override.controlNodeId === nodeId) || last?.kind !== 'CONDITION_EVALUATED' || last.controlNodeId !== nodeId) throw new Error('trace outcome is incompatible with terminal event'); }
  else if (value.outcome.kind === 'LIMIT_REACHED') { enumValue(value.outcome.limit, 'trace.outcome.limit', new Set(['maxSteps', 'maxLoopIterations', 'maxCallDepth', 'maxEvents', 'maxOutputBytes'])); if (last?.kind !== 'LIMIT_REACHED') throw new Error('trace outcome is incompatible with terminal event'); }
  else string(value.outcome.code, 'trace.outcome.code', budget);
  return value as unknown as ExecutionTrace;
}

export function validateCodeLogicArtifact(value: unknown, context?: ValidationContext): CodeLogicArtifact {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) throw new Error('artifact must be a plain object'); const kind = (value as ObjectRecord).kind;
  if (kind === 'analysis_snapshot') return validateSnapshot(value);
  if (!context) throw new Error('ValidationContext is required for derived artifacts');
  assertArtifactDefinitionIds(value as ObjectRecord, context);
  if (kind === 'semantic_overlay') return validateOverlay(value, context);
  if (kind === 'behavior_model') return validateBehavior(value, context);
  if (kind === 'scenario') return validateScenario(value, context);
  if (kind === 'stub_definition') return validateStub(value, snapshotContext(context).index, new Budget());
  if (kind === 'execution_trace') return validateTrace(value, context);
  throw new Error('kind has an unknown discriminator value');
}
