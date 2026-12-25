import { describe, expect, it } from 'vitest';
import {
  allProjectsSelection,
  filterProjectList,
  isAllProjectsSelected,
  nextProjectSelection,
  parseProjectSelection,
  projectsParam,
  serializeProjectSelection,
} from '@/lib/project-selection';

const allProjectKeys = ['alpha', 'beta', 'gamma'];

describe('project-selection', () => {
  it('deduplicates and filters stale project keys', () => {
    expect(filterProjectList(['beta', 'stale', 'beta', 'alpha'], allProjectKeys)).toEqual(['beta', 'alpha']);
  });

  it('keeps search-compatible empty-set all selection semantics', () => {
    const selectedProjects = new Set<string>();

    expect(isAllProjectsSelected(selectedProjects, allProjectKeys, 'empty')).toBe(true);
    expect(serializeProjectSelection({ selectedProjects, allProjectKeys, allSelectionMode: 'empty' })).toBe('__all__');
    expect(projectsParam(selectedProjects, allProjectKeys, 'empty')).toBeUndefined();
  });

  it('supports explicit all selection for pages that pass full project lists downstream', () => {
    const selectedProjects = parseProjectSelection('__all__', {
      allProjectKeys,
      allSelectionMode: 'explicit',
    });

    expect(selectedProjects).toEqual(new Set(allProjectKeys));
    expect(isAllProjectsSelected(selectedProjects, allProjectKeys, 'explicit')).toBe(true);
    expect(serializeProjectSelection({
      selectedProjects,
      allProjectKeys,
      allSelectionMode: 'explicit',
      format: 'json',
    })).toBe('__all__');
  });

  it('parses legacy csv values and json array values', () => {
    expect(parseProjectSelection('alpha,gamma,stale', {
      allProjectKeys,
      allSelectionMode: 'empty',
    })).toEqual(new Set(['alpha', 'gamma']));

    expect(parseProjectSelection(JSON.stringify(['gamma', 'stale', 'beta']), {
      allProjectKeys,
      allSelectionMode: 'explicit',
    })).toEqual(new Set(['gamma', 'beta']));
  });

  it('falls back to the page all-selection representation when persisted projects are invalid', () => {
    expect(parseProjectSelection('stale', {
      allProjectKeys,
      allSelectionMode: 'empty',
    })).toEqual(allProjectsSelection(allProjectKeys, 'empty'));

    expect(parseProjectSelection(JSON.stringify(['stale']), {
      allProjectKeys,
      allSelectionMode: 'explicit',
    })).toEqual(allProjectsSelection(allProjectKeys, 'explicit'));
  });

  it('toggles from all to one project and back to all without empty visible selections', () => {
    const single = nextProjectSelection('beta', {
      current: allProjectsSelection(allProjectKeys, 'explicit'),
      allProjectKeys,
      allSelectionMode: 'explicit',
    });
    expect(single).toEqual(new Set(['beta']));

    const all = nextProjectSelection('beta', {
      current: single,
      allProjectKeys,
      allSelectionMode: 'explicit',
    });
    expect(all).toEqual(new Set(allProjectKeys));
  });

  it('returns api project params only for partial selections', () => {
    expect(projectsParam(new Set(['alpha', 'gamma']), allProjectKeys, 'explicit')).toBe('alpha,gamma');
    expect(projectsParam(new Set(allProjectKeys), allProjectKeys, 'explicit')).toBeUndefined();
  });
});
