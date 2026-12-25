import { createHash } from 'node:crypto';
import type { AnalysisSnapshot, BehaviorModel, ExecutionTrace, Scenario, StubDefinition } from '@/types/code-logic';
import { projectPseudocode } from '@/lib/code-logic/pseudocode-projection';

export interface ExportInput {
  snapshot: AnalysisSnapshot;
  behaviorModel: BehaviorModel;
  scenarios: Scenario[];
  stubs: StubDefinition[];
  traces: ExecutionTrace[];
}

export interface ExportFile {
  name: string;
  content: string;
}

export interface ExportManifestEntry {
  name: string;
  sha256: string;
  bytes: number;
}

export interface ExportManifest {
  schemaVersion: 1;
  snapshotId: string;
  digest: string;
  completeness: { methodCount: number; callSiteCount: number; relationCount: number; scenarioCount: number; traceCount: number };
  files: ExportManifestEntry[];
}

export interface ExportPackage {
  manifest: ExportManifest;
  files: ExportFile[];
}

function sha256(content: string): string {
  return createHash('sha256').update(content, 'utf8').digest('hex');
}

function stableJson(value: unknown): string {
  return JSON.stringify(value, null, 2);
}

function markdownProjection(input: ExportInput): string {
  const blocks = projectPseudocode({ snapshot: input.snapshot, behaviorModel: input.behaviorModel });
  const methods = new Map(input.snapshot.methods.map(method => [method.id, method]));
  const lines: string[] = [
    '<!-- derived projection from stable IDs; not an authority model -->',
    '# Pseudocode (derived projection)',
    '',
  ];
  let currentMethod = '';
  for (const block of blocks) {
    const method = methods.get(block.methodId);
    if (method && method.id !== currentMethod) {
      currentMethod = method.id;
      lines.push('', `## ${method.ownerClassFqn.split('.').pop()}#${method.methodName}`, '');
    }
    lines.push(`${'  '.repeat(block.depth)}- \`${block.text}\``);
  }
  return lines.join('\n');
}

function mermaidProjection(input: ExportInput): string {
  const methods = new Map(input.snapshot.methods.map(method => [method.id, method]));
  const callSites = new Map(input.snapshot.callSites.map(site => [site.id, site]));
  const lines: string[] = ['graph LR'];
  const seen = new Set<string>();
  for (const relation of input.snapshot.relations) {
    if (relation.status === 'UNRESOLVED') continue;
    const site = callSites.get(relation.callSiteId);
    const target = methods.get(relation.targetMethodId);
    if (!site || !target) continue;
    const caller = methods.get(site.callerMethodId);
    if (!caller) continue;
    const edge = `  ${caller.methodName} -->|${site.methodName}| ${target.methodName}`;
    if (!seen.has(edge)) {
      seen.add(edge);
      lines.push(edge);
    }
  }
  return lines.join('\n');
}

export function buildExportPackage(input: ExportInput): ExportPackage {
  const files: ExportFile[] = [
    { name: 'behavior.json', content: stableJson(input.behaviorModel) },
    { name: 'graph.mmd', content: mermaidProjection(input) },
    { name: 'pseudocode.md', content: markdownProjection(input) },
    { name: 'scenarios.json', content: stableJson(input.scenarios) },
    { name: 'snapshot.json', content: stableJson(input.snapshot) },
    { name: 'stubs.json', content: stableJson(input.stubs) },
    ...input.traces.map(trace => ({ name: `traces/${trace.scenarioId}.json`, content: stableJson(trace) })),
  ].sort((left, right) => left.name.localeCompare(right.name));

  const entries: ExportManifestEntry[] = files.map(file => ({
    name: file.name,
    sha256: sha256(file.content),
    bytes: Buffer.byteLength(file.content, 'utf8'),
  }));
  const digest = sha256(entries.map(entry => `${entry.name}:${entry.sha256}`).join('\n'));

  const manifest: ExportManifest = {
    schemaVersion: 1,
    snapshotId: input.snapshot.id,
    digest,
    completeness: {
      methodCount: input.snapshot.methods.length,
      callSiteCount: input.snapshot.callSites.length,
      relationCount: input.snapshot.relations.length,
      scenarioCount: input.scenarios.length,
      traceCount: input.traces.length,
    },
    files: entries,
  };
  return { manifest, files };
}
