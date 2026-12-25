export type ProjectScopedFavoriteType = 'method' | 'chain';

export function buildFavoriteId(
  type: ProjectScopedFavoriteType,
  resourceId: string,
  project?: string | null
) {
  if (!project) return `${type}-${resourceId}`;
  return `favorite:${type}:${encodeURIComponent(project)}:${encodeURIComponent(resourceId)}`;
}

export function favoriteIdFromHref(
  type: string,
  fallbackId: string,
  href: string
) {
  if (type !== 'method' && type !== 'chain') return fallbackId;

  try {
    const url = new URL(href, 'http://local');
    const project = url.searchParams.get('project');
    const routeMatch = url.pathname.match(/^\/chain\/([^/]+)$/);
    if (!project || !routeMatch) return fallbackId;
    return buildFavoriteId(type, decodeURIComponent(routeMatch[1]), project);
  } catch {
    return fallbackId;
  }
}
