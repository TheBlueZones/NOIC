import { parseNodeTags } from '@/lib/tag-utils';
import type {
  ChainInstance,
  ChainInstanceId,
  ChainProjection,
  ChainProjectionOptions,
  ChainProjectionRow,
  NormalizedChain,
} from '@/types/chain-workspace';

function orderedInstanceIds(model: NormalizedChain): ChainInstanceId[] {
  const ordered: ChainInstanceId[] = [];
  const visited = new Set<ChainInstanceId>();
  const pending: ChainInstanceId[] = ['entry'];

  while (pending.length > 0) {
    const instanceId = pending.pop();
    if (!instanceId || visited.has(instanceId)) continue;

    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;

    visited.add(instanceId);
    ordered.push(instanceId);
    for (let index = instance.childInstanceIds.length - 1; index >= 0; index -= 1) {
      pending.push(instance.childInstanceIds[index]);
    }
  }

  return ordered;
}

function searchableValues(instance: ChainInstance): Array<string | undefined> {
  if (instance.kind === 'entry') {
    return [
      instance.entry.handler,
      instance.entry.path,
      instance.entry.type,
      instance.entry.description,
      instance.entry.funcDesc,
      instance.entry.file,
    ];
  }

  return [
    instance.node.call,
    instance.node.fullMethod,
    instance.node.desc,
    instance.node.funcDesc,
    instance.node.type,
    instance.node.file,
    instance.sourceProject,
    instance.targetProject,
  ];
}

function tagsFor(instance: ChainInstance): string[] {
  return instance.kind === 'call' ? parseNodeTags(String(instance.node.type || '')) : [];
}

function intersects(tags: readonly string[], selected: ReadonlySet<string>): boolean {
  return tags.some((tag) => selected.has(tag));
}

export function searchChainInstances(
  model: NormalizedChain,
  query: string,
): ChainInstanceId[] {
  const normalizedQuery = query.trim().toLocaleLowerCase();
  if (!normalizedQuery) return [];

  return orderedInstanceIds(model).filter((instanceId) => {
    const instance = model.instancesById.get(instanceId);
    if (!instance) return false;
    return searchableValues(instance).some((value) =>
      value?.toLocaleLowerCase().includes(normalizedQuery),
    );
  });
}

export function getAncestorInstanceIds(
  model: NormalizedChain,
  instanceId: ChainInstanceId,
): ChainInstanceId[] {
  const instance = model.instancesById.get(instanceId);
  if (!instance) return [];

  const closestFirst: ChainInstanceId[] = [];
  const visited = new Set<ChainInstanceId>([instanceId]);
  let parentInstanceId = instance.parentInstanceId;

  while (parentInstanceId && !visited.has(parentInstanceId)) {
    const parent = model.instancesById.get(parentInstanceId);
    if (!parent) break;
    closestFirst.push(parentInstanceId);
    visited.add(parentInstanceId);
    parentInstanceId = parent.parentInstanceId;
  }

  return closestFirst.reverse();
}

function excludedInstanceIds(
  model: NormalizedChain,
  orderedIds: readonly ChainInstanceId[],
  excludeTags: ReadonlySet<string>,
): Set<ChainInstanceId> {
  const excluded = new Set<ChainInstanceId>();
  if (excludeTags.size === 0) return excluded;

  for (const instanceId of orderedIds) {
    if (instanceId === 'entry') continue;
    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;

    const parentExcluded = instance.parentInstanceId
      ? excluded.has(instance.parentInstanceId)
      : false;
    if (parentExcluded || intersects(tagsFor(instance), excludeTags)) {
      excluded.add(instanceId);
    }
  }

  return excluded;
}

function positiveMatches(
  model: NormalizedChain,
  orderedIds: readonly ChainInstanceId[],
  excludedIds: ReadonlySet<ChainInstanceId>,
  searchMatches: ReadonlySet<ChainInstanceId>,
  options: ChainProjectionOptions,
): Set<ChainInstanceId> {
  const queryActive = options.query.trim().length > 0;
  const includeActive = options.includeTags.size > 0;
  const matches = new Set<ChainInstanceId>();

  if (!queryActive && !includeActive) return matches;

  for (const instanceId of orderedIds) {
    if (excludedIds.has(instanceId)) continue;
    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;

    const matchesQuery = !queryActive || searchMatches.has(instanceId);
    const matchesInclude =
      !includeActive || intersects(tagsFor(instance), options.includeTags);
    if (matchesQuery && matchesInclude) matches.add(instanceId);
  }

  return matches;
}

function retainMatchesAndAncestors(
  model: NormalizedChain,
  orderedIds: readonly ChainInstanceId[],
  excludedIds: ReadonlySet<ChainInstanceId>,
  matches: ReadonlySet<ChainInstanceId>,
  positiveFilterActive: boolean,
): Set<ChainInstanceId> {
  if (!positiveFilterActive) {
    return new Set(orderedIds.filter((instanceId) => !excludedIds.has(instanceId)));
  }

  const retained = new Set<ChainInstanceId>(['entry', ...matches]);
  for (let index = orderedIds.length - 1; index >= 0; index -= 1) {
    const instanceId = orderedIds[index];
    if (!retained.has(instanceId)) continue;

    const parentInstanceId = model.instancesById.get(instanceId)?.parentInstanceId;
    if (parentInstanceId && !excludedIds.has(parentInstanceId)) {
      retained.add(parentInstanceId);
    }
  }
  return retained;
}

function forcedAncestorIds(
  model: NormalizedChain,
  orderedIds: readonly ChainInstanceId[],
  matchedIds: ReadonlySet<ChainInstanceId>,
): Set<ChainInstanceId> {
  const propagatingIds = new Set(matchedIds);
  const ancestors = new Set<ChainInstanceId>();

  for (let index = orderedIds.length - 1; index >= 0; index -= 1) {
    const instanceId = orderedIds[index];
    if (!propagatingIds.has(instanceId)) continue;

    const parentInstanceId = model.instancesById.get(instanceId)?.parentInstanceId;
    if (!parentInstanceId) continue;
    propagatingIds.add(parentInstanceId);
    ancestors.add(parentInstanceId);
  }

  return new Set(orderedIds.filter((instanceId) => ancestors.has(instanceId)));
}

function retainKeyNodes(
  model: NormalizedChain,
  orderedIds: readonly ChainInstanceId[],
  filteredIds: ReadonlySet<ChainInstanceId>,
  excludedIds: ReadonlySet<ChainInstanceId>,
  positiveMatches: ReadonlySet<ChainInstanceId>,
  keyNodeTags: ReadonlySet<string>,
): Set<ChainInstanceId> {
  const retained = new Set<ChainInstanceId>(['entry']);

  for (const rootId of model.entry.childInstanceIds) {
    if (!excludedIds.has(rootId)) retained.add(rootId);
  }

  for (const instanceId of orderedIds) {
    if (!filteredIds.has(instanceId) || retained.has(instanceId)) continue;
    const instance = model.instancesById.get(instanceId);
    if (!instance || instance.kind !== 'call') continue;
    if (
      positiveMatches.has(instanceId) ||
      intersects(tagsFor(instance), keyNodeTags)
    ) {
      retained.add(instanceId);
    }
  }

  return retained;
}

export function deriveChainProjection(
  model: NormalizedChain,
  options: ChainProjectionOptions,
): ChainProjection {
  const orderedIds = orderedInstanceIds(model);
  const queryActive = options.query.trim().length > 0;
  const positiveFilterActive = queryActive || options.includeTags.size > 0;
  const rawSearchMatches = new Set(searchChainInstances(model, options.query));
  const excludedIds = excludedInstanceIds(model, orderedIds, options.excludeTags);
  const matches = positiveMatches(
    model,
    orderedIds,
    excludedIds,
    rawSearchMatches,
    options,
  );
  const filteredIds = retainMatchesAndAncestors(
    model,
    orderedIds,
    excludedIds,
    matches,
    positiveFilterActive,
  );
  const matchedIds = new Set<ChainInstanceId>();
  if (queryActive) {
    for (const instanceId of matches) matchedIds.add(instanceId);
  }

  const retainedIds = options.keyNodeOnly
    ? retainKeyNodes(
        model,
        orderedIds,
        filteredIds,
        excludedIds,
        matches,
        options.keyNodeTags,
      )
    : filteredIds;

  const displayParents = new Map<ChainInstanceId, ChainInstanceId | null>();
  const displayDepths = new Map<ChainInstanceId, number>();
  const displayChildren = new Map<ChainInstanceId, ChainInstanceId[]>();
  const nearestRetainedOnPath = new Map<
    ChainInstanceId,
    ChainInstanceId | null
  >();

  for (const instanceId of orderedIds) {
    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;
    const normalizedParentInstanceId = instance.parentInstanceId;
    const nearestRetainedParentInstanceId = normalizedParentInstanceId
      ? (nearestRetainedOnPath.get(normalizedParentInstanceId) ?? null)
      : null;

    if (!retainedIds.has(instanceId)) {
      nearestRetainedOnPath.set(instanceId, nearestRetainedParentInstanceId);
      continue;
    }

    const parentInstanceId =
      instanceId === 'entry'
        ? null
        : options.keyNodeOnly
          ? nearestRetainedParentInstanceId
          : normalizedParentInstanceId;
    const depth = parentInstanceId
      ? (displayDepths.get(parentInstanceId) ?? -1) + 1
      : 0;
    displayParents.set(instanceId, parentInstanceId);
    displayDepths.set(instanceId, depth);
    displayChildren.set(instanceId, []);
    if (parentInstanceId) displayChildren.get(parentInstanceId)?.push(instanceId);
    nearestRetainedOnPath.set(instanceId, instanceId);
  }

  const forcedExpandedIds = forcedAncestorIds(model, orderedIds, matchedIds);
  const effectiveExpandedIds = new Set(options.expandedIds);
  for (const instanceId of forcedExpandedIds) effectiveExpandedIds.add(instanceId);

  const rows: ChainProjectionRow[] = [];
  const pending: ChainInstanceId[] = retainedIds.has('entry') ? ['entry'] : [];
  while (pending.length > 0) {
    const instanceId = pending.pop();
    if (!instanceId) continue;
    const instance = model.instancesById.get(instanceId);
    if (!instance) continue;

    const childIds = displayChildren.get(instanceId) ?? [];
    const hasChildren = childIds.length > 0;
    const expanded = hasChildren && effectiveExpandedIds.has(instanceId);
    rows.push({
      instanceId,
      displayDepth: displayDepths.get(instanceId) ?? 0,
      displayParentInstanceId: displayParents.get(instanceId) ?? null,
      expanded,
      hasChildren,
      matched: matchedIds.has(instanceId),
      dimmed: positiveFilterActive && !matches.has(instanceId),
      ...(instance.kind === 'call' && instance.via.kind === 'condition'
        ? { branchLabel: instance.via.label }
        : {}),
    });

    if (!expanded) continue;
    for (let index = childIds.length - 1; index >= 0; index -= 1) {
      pending.push(childIds[index]);
    }
  }

  return {
    rows,
    visibleIds: new Set(rows.map((row) => row.instanceId)),
    matchedIds,
    forcedExpandedIds,
    hiddenCount: orderedIds.length - retainedIds.size,
  };
}
