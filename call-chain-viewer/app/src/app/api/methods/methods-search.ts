import {
  searchMethods,
  searchControllersByUri,
  searchScheduledTasks,
  searchApiBySemantics,
  searchMethodBySemantics,
  searchMethodsByTags,
  getStats,
  getAllProjects,
  getApiInfo,
  getMethodSemantics,
  batchGetEntryTypes,
  getDubboInterfaceSimpleNames,
  clampInt,
  parseMethodName,
  parseClassName,
  parseProjectKeysParam,
} from '@/lib/jacg-db';

interface ParsedMethodsSearchParams {
  query: string;
  type: string;
  limit: number;
  projects: string[] | undefined;
  invalid: string[];
  tags: string[];
}

function annotateEntryTypes(methods: Record<string, unknown>[]): void {
  if (methods.length === 0) return;

  const hashes = methods.map(m => m.methodHash as string);
  const entryTypeMap = batchGetEntryTypes(hashes);
  const dubboSimpleNames = getDubboInterfaceSimpleNames();

  for (const m of methods) {
    const hash = m.methodHash as string;
    const simpleName = m.simpleClassName as string;

    const directType = entryTypeMap.get(hash);
    if (directType) {
      m.entryType = directType;
    } else if (dubboSimpleNames.has(simpleName)) {
      m.entryType = 'dubbo';
    } else {
      m.entryType = null;
    }
  }
}

export function parseMethodsSearchParams(searchParams: URLSearchParams): ParsedMethodsSearchParams {
  const query = searchParams.get('q') || searchParams.get('query') || '';
  const type = searchParams.get('type') || 'all';
  const limit = clampInt(searchParams.get('limit'), 50, 1, 200);
  const projectParam = searchParams.get('project');
  const projectsParam = searchParams.get('projects');
  const tagsParam = searchParams.get('tags') || '';
  const { projects, invalid } = parseProjectKeysParam(projectsParam || projectParam);
  const tags = tagsParam ? tagsParam.split(',').filter(Boolean) : [];

  return { query, type, limit, projects, invalid, tags };
}

export function buildMethodsSearchResponse({
  query,
  type,
  limit,
  projects,
  tags,
}: ParsedMethodsSearchParams): Record<string, unknown> {
  if (tags.length > 0) {
    const tagResults = searchMethodsByTags(tags, query, limit, projects);
    const methods = tagResults.map(s => ({
      project: s.project,
      methodHash: s.methodHash,
      simpleClassName: s.simpleClassName,
      methodName: s.methodName,
      className: s.className,
      fullMethod: s.fullMethod,
      returnType: s.returnType,
      action: s.action,
      description: s.description,
    }));
    annotateEntryTypes(methods);
    return { methods, total: methods.length };
  }

  if (!query) {
    const perProject = getStats();
    const stats = {
      controllers: perProject.reduce((sum, p) => sum + p.controllers, 0),
      methods: perProject.reduce((sum, p) => sum + p.methods, 0),
      calls: perProject.reduce((sum, p) => sum + p.calls, 0),
    };
    const projectList = getAllProjects();
    return { methods: [] as unknown[], total: 0, stats, projects: projectList };
  }

  const isUriSearch = query.includes('/');
  const isJobSearch = query.startsWith('j ');

  if (isJobSearch) {
    const jobQuery = query.substring(2).trim();
    const tasks = searchScheduledTasks(jobQuery, limit, projects);
    return {
      methods: tasks.map(t => ({
        project: t.project,
        methodHash: t.methodHash,
        simpleClassName: t.simpleClassName,
        methodName: parseMethodName(t.fullMethod),
        className: parseClassName(t.fullMethod),
        fullMethod: t.fullMethod,
        returnType: t.returnType,
        showUri: null,
        jobName: t.jobName,
        entryType: 'job',
      })),
      total: tasks.length,
    };
  }

  if (isUriSearch || type === 'controller') {
    const controllers = searchControllersByUri(query, limit, projects);
    const seen = new Set<string>();
    const methods: Record<string, unknown>[] = [];

    for (const c of controllers) {
      seen.add(c.methodHash);
      const apiInfo = getApiInfo(c.methodHash);
      methods.push({
        project: c.project,
        methodHash: c.methodHash,
        simpleClassName: c.simpleClassName,
        methodName: parseMethodName(c.fullMethod),
        className: parseClassName(c.fullMethod),
        fullMethod: c.fullMethod,
        returnType: c.returnType,
        showUri: c.showUri,
        annotationName: c.annotationName,
        action: apiInfo?.action || null,
        description: apiInfo?.description || null,
      });
    }

    if (methods.length < limit) {
      const semanticResults = searchApiBySemantics(query, limit - methods.length, projects);
      for (const s of semanticResults) {
        if (seen.has(s.methodHash)) continue;
        seen.add(s.methodHash);
        methods.push({
          project: s.project,
          methodHash: s.methodHash,
          simpleClassName: s.simpleClassName,
          methodName: parseMethodName(s.fullMethod),
          className: parseClassName(s.fullMethod),
          fullMethod: s.fullMethod,
          returnType: s.returnType,
          showUri: s.showUri,
          annotationName: s.annotationName,
          action: s.action,
          description: s.description,
        });
      }
    }

    annotateEntryTypes(methods);
    return { methods, total: methods.length };
  }

  const rawMethods = searchMethods(query, limit, projects);
  const seen = new Set<string>();
  const methods: Record<string, unknown>[] = [];

  for (const m of rawMethods) {
    seen.add(m.methodHash);
    const semantics = getMethodSemantics(m.methodHash);
    methods.push({
      project: m.project,
      methodHash: m.methodHash,
      simpleClassName: m.simpleClassName,
      methodName: m.methodName,
      className: m.className,
      fullMethod: m.fullMethod,
      returnType: m.returnType,
      action: semantics?.funcDesc || null,
      description: semantics?.description || null,
    });
  }

  if (methods.length < limit) {
    const apiSemantic = searchApiBySemantics(query, limit - methods.length, projects);
    for (const s of apiSemantic) {
      if (seen.has(s.methodHash)) continue;
      seen.add(s.methodHash);
      methods.push({
        project: s.project,
        methodHash: s.methodHash,
        simpleClassName: s.simpleClassName,
        methodName: parseMethodName(s.fullMethod),
        className: parseClassName(s.fullMethod),
        fullMethod: s.fullMethod,
        returnType: s.returnType,
        showUri: s.showUri,
        annotationName: s.annotationName,
        action: s.action,
        description: s.description,
      });
    }
  }

  if (methods.length < limit) {
    const methodSemantic = searchMethodBySemantics(query, limit - methods.length, projects);
    for (const s of methodSemantic) {
      if (seen.has(s.methodHash)) continue;
      seen.add(s.methodHash);
      methods.push({
        project: s.project,
        methodHash: s.methodHash,
        simpleClassName: s.simpleClassName,
        methodName: s.methodName,
        className: s.className,
        fullMethod: s.fullMethod,
        returnType: s.returnType,
        action: s.action,
        description: s.description,
      });
    }
  }

  annotateEntryTypes(methods);
  return { methods, total: methods.length };
}
