import {
  getMethodByHash,
  getProjectSourceDbs,
  getSemanticsDb,
  getPreference,
  searchMethods,
  t,
  getProjectKeys,
  normalizeProjectKey,
  normalizeProjectKeys,
  normalizeEntryType,
  type EntryType,
} from '@/lib/jacg-db';
import { findCallersToEntriesCrossProject } from '@/lib/reverse-query';
import { createLogger } from '@/lib/logger';
import type { MethodInfoRow } from '@/types/db-rows';

const log = createLogger('impact');

interface RootMatcher {
  simpleClassName: string;
  methodName: string;
}

interface LookupPotentialEntry {
  entryType: string;
  simpleClassName: string;
  methodName: string;
  fallbackShowUri?: string;
  reason?: string;
}

interface StaticPotentialEntry {
  entryType: string;
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  showUri: string;
  reason?: string;
}

interface PotentialEntryRule {
  triggerRoots: RootMatcher[];
  lookupEntries?: LookupPotentialEntry[];
  staticEntries?: StaticPotentialEntry[];
}

export interface ImpactTarget {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  project: string;
}

interface EntryLike {
  entryType: EntryType;
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  showUri: string;
  path: string[];
  project?: string;
  jobName?: string;
  confidence?: 'confirmed' | 'potential';
  reason?: string;
}

interface CrossEntryLike extends EntryLike {
  project: string;
  crossProjectHop: string;
}

interface PotentialRootLike {
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  path: string[];
}

export interface CollectImpactTargetsInput {
  className: string | null;
  methodHash: string | null;
  canonicalProject: string | null;
  query: string | null;
}

export interface ImpactAnalysisResult {
  targets: ImpactTarget[];
  entries: EntryLike[];
  crossProjectEntries: CrossEntryLike[];
  potentialEntries: EntryLike[];
  dubboInterface: { interfaceSimpleName: string; methodName: string } | null;
  stats: {
    targetCount: number;
    totalEntries: number;
    httpCount: number;
    dubboCount: number;
    jobCount: number;
    potentialCount: number;
    projectsAffected: string[];
  };
}

function getPotentialEntryRules(): PotentialEntryRule[] {
  const raw = getPreference('impact.potentialEntryRules');
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw) as PotentialEntryRule[];
    return Array.isArray(parsed) ? parsed : [];
  } catch (e) {
    log.warn('invalid impact.potentialEntryRules:', e);
    return [];
  }
}

export function collectImpactTargets({
  className,
  methodHash,
  canonicalProject,
  query,
}: CollectImpactTargetsInput): ImpactTarget[] {
  const targets: ImpactTarget[] = [];

  if (methodHash && canonicalProject) {
    const method = getMethodByHash(methodHash, canonicalProject);
    if (method) {
      targets.push({
        methodHash: method.methodHash,
        simpleClassName: method.simpleClassName,
        methodName: method.methodName,
        project: canonicalProject,
      });
    }
    return targets;
  }

  if (className) {
    const targetProjects = normalizeProjectKeys(canonicalProject ? [canonicalProject] : undefined) || getProjectKeys();
    for (const proj of targetProjects) {
      try {
        for (const { db, source } of getProjectSourceDbs(proj)) {
          const methods = db.prepare(`
            SELECT method_hash, simple_class_name, method_name
            FROM ${t('jacg_method_info', proj, source)}
            WHERE simple_class_name = ?
              AND method_name NOT IN ('<init>', '<clinit>', 'toString', 'hashCode', 'equals')
          `).all(className) as MethodInfoRow[];

          for (const m of methods) {
            targets.push({
              methodHash: m.method_hash,
              simpleClassName: m.simple_class_name,
              methodName: m.method_name,
              project: normalizeProjectKey(proj),
            });
          }
        }
      } catch (e) {
        log.warn(`skip project ${proj}:`, e);
      }
    }
    return targets;
  }

  if (query) {
    const methods = searchMethods(query, 20);
    for (const m of methods) {
      targets.push({
        methodHash: m.methodHash,
        simpleClassName: m.simpleClassName,
        methodName: m.methodName,
        project: m.project,
      });
    }
  }

  return targets;
}

function buildPotentialEntries(targetProject: string, roots: PotentialRootLike[]): EntryLike[] {
  const rules = getPotentialEntryRules();
  if (rules.length === 0 || roots.length === 0) return [];

  const potential: EntryLike[] = [];
  const semanticsDb = getSemanticsDb();

  const matches = (matcher: RootMatcher) => roots.some(root =>
    root.simpleClassName === matcher.simpleClassName && root.methodName === matcher.methodName
  );

  for (const rule of rules) {
    if (!Array.isArray(rule.triggerRoots) || !rule.triggerRoots.some(matches)) continue;

    for (const lookup of rule.lookupEntries || []) {
      const entryType = normalizeEntryType(lookup.entryType);
      if (!entryType) continue;

      let method: {
        method_hash: string;
        simple_class_name: string;
        method_name: string;
        full_method: string;
      } | undefined;

      for (const { db, source } of getProjectSourceDbs(targetProject)) {
        method = db.prepare(`
          SELECT method_hash, simple_class_name, method_name, full_method
          FROM ${t('jacg_method_info', targetProject, source)}
          WHERE simple_class_name = ?
            AND method_name = ?
          LIMIT 1
        `).get(lookup.simpleClassName, lookup.methodName) as typeof method;
        if (method) break;
      }

      if (!method) continue;

      const api = semanticsDb.prepare(`
        SELECT path FROM api_info
        WHERE method_hash = ?
          AND entry_type = ?
        LIMIT 1
      `).get(method.method_hash, lookup.entryType) as { path: string } | undefined;

      potential.push({
        entryType,
        methodHash: method.method_hash,
        simpleClassName: method.simple_class_name,
        methodName: method.method_name,
        fullMethod: method.full_method,
        showUri: api?.path || lookup.fallbackShowUri || lookup.simpleClassName,
        path: [],
        confidence: 'potential',
        reason: lookup.reason,
      });
    }

    for (const entry of rule.staticEntries || []) {
      const entryType = normalizeEntryType(entry.entryType);
      if (!entryType) continue;
      potential.push({
        ...entry,
        entryType,
        path: [],
        confidence: 'potential',
      });
    }
  }

  return potential;
}

export function analyzeImpactTargets(targets: ImpactTarget[], maxDepth: number): ImpactAnalysisResult {
  const allEntries: EntryLike[] = [];
  const allCrossEntries: CrossEntryLike[] = [];
  const allPotentialEntries: EntryLike[] = [];
  const entryDedup = new Set<string>();
  const crossDedup = new Set<string>();
  const potentialDedup = new Set<string>();
  let dubboInterface: { interfaceSimpleName: string; methodName: string } | null = null;

  for (const target of targets) {
    try {
      const result = findCallersToEntriesCrossProject(target.methodHash, target.project, { maxDepth });

      for (const entry of result.entries) {
        const key = `${entry.entryType}:${entry.methodHash}`;
        if (!entryDedup.has(key)) {
          entryDedup.add(key);
          allEntries.push({ ...entry, project: target.project, confidence: 'confirmed' });
        }
      }

      for (const entry of result.crossProjectEntries) {
        const key = `cross:${entry.project}:${entry.entryType}:${entry.methodHash}`;
        if (!crossDedup.has(key)) {
          crossDedup.add(key);
          allCrossEntries.push({ ...entry, confidence: 'confirmed' });
        }
      }

      const potentialEntries = buildPotentialEntries(target.project, result.potentialRoots || []);
      for (const entry of potentialEntries) {
        const key = `potential:${entry.entryType}:${entry.methodHash}`;
        if (!potentialDedup.has(key) && !entryDedup.has(`${entry.entryType}:${entry.methodHash}`)) {
          potentialDedup.add(key);
          allPotentialEntries.push({ ...entry, project: target.project });
        }
      }

      if (!dubboInterface && result.dubboInterface) {
        dubboInterface = {
          interfaceSimpleName: result.dubboInterface.interfaceSimpleName,
          methodName: result.dubboInterface.methodName,
        };
      }
    } catch (e) {
      log.warn(`skip target ${target.simpleClassName}#${target.methodName}:`, e);
    }
  }

  const targetProjects = [...new Set(targets.map(t => t.project))];
  const crossProjects = [...new Set(allCrossEntries.map(e => e.project))];
  const allProjectsAffected = [...new Set([...targetProjects, ...crossProjects])];

  return {
    targets,
    entries: allEntries,
    crossProjectEntries: allCrossEntries,
    potentialEntries: allPotentialEntries,
    dubboInterface,
    stats: {
      targetCount: targets.length,
      totalEntries: allEntries.length + allCrossEntries.length + allPotentialEntries.length,
      httpCount: allEntries.filter(e => e.entryType === 'http').length +
                 allCrossEntries.filter(e => e.entryType === 'http').length +
                 allPotentialEntries.filter(e => e.entryType === 'http').length,
      dubboCount: allEntries.filter(e => e.entryType === 'dubbo').length +
                  allCrossEntries.filter(e => e.entryType === 'dubbo').length +
                  allPotentialEntries.filter(e => e.entryType === 'dubbo').length,
      jobCount: allEntries.filter(e => e.entryType === 'job').length +
                allCrossEntries.filter(e => e.entryType === 'job').length +
                allPotentialEntries.filter(e => e.entryType === 'job').length,
      potentialCount: allPotentialEntries.length,
      projectsAffected: allProjectsAffected,
    },
  };
}
