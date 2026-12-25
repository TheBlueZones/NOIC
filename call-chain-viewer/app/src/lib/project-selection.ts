export type AllSelectionMode = 'empty' | 'explicit';
export type SelectionStorageFormat = 'csv' | 'json';

export interface ProjectSelectionOptions {
  allProjectKeys: string[];
  allSelectionMode?: AllSelectionMode;
}

export interface NextProjectSelectionOptions extends ProjectSelectionOptions {
  current: Set<string>;
}

export interface SerializeProjectSelectionOptions extends ProjectSelectionOptions {
  selectedProjects: Set<string>;
  format?: SelectionStorageFormat;
}

function uniqueValidProjects(projects: string[], allProjectKeys: string[]): string[] {
  const validKeys = new Set(allProjectKeys);
  return [...new Set(projects.filter(project => validKeys.has(project)))];
}

export function filterProjectList(projects: string[], allProjectKeys: string[]): string[] {
  return uniqueValidProjects(projects, allProjectKeys);
}

export function isAllProjectsSelected(
  selectedProjects: Set<string>,
  allProjectKeys: string[],
  allSelectionMode: AllSelectionMode = 'empty',
): boolean {
  if (allProjectKeys.length === 0) return false;
  if (allSelectionMode === 'empty' && selectedProjects.size === 0) return true;
  return selectedProjects.size === allProjectKeys.length && allProjectKeys.every(key => selectedProjects.has(key));
}

export function allProjectsSelection(
  allProjectKeys: string[],
  allSelectionMode: AllSelectionMode = 'empty',
): Set<string> {
  return allSelectionMode === 'empty' ? new Set() : new Set(allProjectKeys);
}

export function parseProjectSelection(
  rawValue: string | null | undefined,
  { allProjectKeys, allSelectionMode = 'empty' }: ProjectSelectionOptions,
): Set<string> {
  if (!rawValue || rawValue === '__all__') {
    return allProjectsSelection(allProjectKeys, allSelectionMode);
  }

  let parsedProjects: string[];
  try {
    const parsed = JSON.parse(rawValue) as unknown;
    parsedProjects = Array.isArray(parsed)
      ? parsed.filter((project): project is string => typeof project === 'string')
      : rawValue.split(',').filter(Boolean);
  } catch {
    parsedProjects = rawValue.split(',').filter(Boolean);
  }

  const projects = uniqueValidProjects(parsedProjects, allProjectKeys);
  return projects.length > 0
    ? new Set(projects)
    : allProjectsSelection(allProjectKeys, allSelectionMode);
}

export function serializeProjectSelection({
  selectedProjects,
  allProjectKeys,
  allSelectionMode = 'empty',
  format = 'csv',
}: SerializeProjectSelectionOptions): string {
  if (isAllProjectsSelected(selectedProjects, allProjectKeys, allSelectionMode)) {
    return '__all__';
  }

  const projects = uniqueValidProjects([...selectedProjects], allProjectKeys);
  return format === 'json' ? JSON.stringify(projects) : projects.join(',');
}

export function nextProjectSelection(
  project: string,
  { current, allProjectKeys, allSelectionMode = 'empty' }: NextProjectSelectionOptions,
): Set<string> {
  if (isAllProjectsSelected(current, allProjectKeys, allSelectionMode)) {
    return new Set([project]);
  }

  if (current.size === 1 && current.has(project)) {
    return allProjectsSelection(allProjectKeys, allSelectionMode);
  }

  const next = new Set(current);
  if (next.has(project)) {
    if (next.size > 1) next.delete(project);
  } else {
    next.add(project);
  }
  return next;
}

export function projectsParam(
  selectedProjects: Set<string>,
  allProjectKeys: string[],
  allSelectionMode: AllSelectionMode = 'empty',
): string | undefined {
  if (isAllProjectsSelected(selectedProjects, allProjectKeys, allSelectionMode)) return undefined;
  if (selectedProjects.size === 0) return undefined;
  return [...selectedProjects].join(',');
}
