export interface EntryItem {
  entryType: 'http' | 'dubbo' | 'job';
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

export interface CrossProjectEntryItem extends EntryItem {
  project: string;
  crossProjectHop: string;
}

export interface ImpactStats {
  targetCount: number;
  totalEntries: number;
  httpCount: number;
  dubboCount: number;
  jobCount: number;
  potentialCount?: number;
  projectsAffected: string[];
}

export interface ImpactData {
  success: boolean;
  targets: { methodHash: string; simpleClassName: string; methodName: string; project: string }[];
  entries: EntryItem[];
  crossProjectEntries: CrossProjectEntryItem[];
  potentialEntries?: EntryItem[];
  dubboInterface?: { interfaceSimpleName: string; methodName: string } | null;
  stats: ImpactStats;
  error?: string;
}

export interface SelectedImpactEvidence {
  key: string;
  entry: EntryItem | CrossProjectEntryItem;
  category: 'confirmed' | 'cross_project' | 'potential';
}
