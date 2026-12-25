
import { getAllProjects } from '@/lib/jacg-db';
import { ok, fail } from '@/lib/api-response';
import { createLogger } from '@/lib/logger';

const log = createLogger('projects');

export async function GET() {
  try {
    const projects = getAllProjects();
    return ok({ projects });
  } catch (error) {
    const message = error instanceof Error ? error.message : 'Unknown error';
    log.error('Failed to get projects:', error);
    return fail(`Failed to get projects: ${message}`);
  }
}
