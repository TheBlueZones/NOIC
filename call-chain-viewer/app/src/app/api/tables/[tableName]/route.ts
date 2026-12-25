
import { NextRequest } from 'next/server';
import {
  getBusinessTableColumns,
  updateTableDescription,
  updateTableColumnComment,
  isKnownProjectKey,
  normalizeProjectKey,
  getProjectKeys,
} from '@/lib/jacg-db';
import { ok, fail, badRequest } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('tables-detail');

export async function GET(
  req: NextRequest,
  { params }: { params: Promise<{ tableName: string }> }
) {
  try {
    const { tableName } = await params;
    const { searchParams } = new URL(req.url);
    const projectParam = searchParams.get('project') || getProjectKeys()[0];

    if (!projectParam) {
      return badRequest('No project configured');
    }

    if (!isKnownProjectKey(projectParam)) {
      return badRequest(`Invalid project: ${projectParam}`);
    }
    const project = normalizeProjectKey(projectParam);

    const columns = getBusinessTableColumns(tableName, project);
    return ok({ columns });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get table columns:', error);
    return fail(`Failed to get table columns: ${message}`);
  }
}

export async function PUT(
  req: NextRequest,
  { params }: { params: Promise<{ tableName: string }> }
) {
  try {
    const { tableName } = await params;
    const body = await req.json();
    const { project, description, columns } = body;

    if (!project || !isKnownProjectKey(project)) {
      return badRequest(`Invalid project: ${project}`);
    }
    const normalizedProject = normalizeProjectKey(project);

    if (description !== undefined) {
      if (typeof description !== 'string') return badRequest('description must be a string');
      updateTableDescription(tableName, normalizedProject, description);
    }

    if (Array.isArray(columns)) {
      for (const col of columns) {
        if (!col.name || typeof col.name !== 'string') continue;
        if (typeof col.comment !== 'string') continue;
        updateTableColumnComment(tableName, normalizedProject, col.name, col.comment);
      }
    }

    return ok({ updated: true });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to update table info:', error);
    return fail(`Failed to update table info: ${message}`);
  }
}
