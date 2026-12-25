export interface BusinessTable {
  tableName: string;
  project: string;
  description: string | null;
  entityClass: string | null;
  mapperClass: string | null;
}

export interface BusinessColumn {
  name: string;
  comment: string;
}

export interface FlowEntry {
  entryType: 'http' | 'dubbo' | 'job';
  methodHash: string;
  simpleClassName: string;
  methodName: string;
  fullMethod: string;
  project: string;
  showUri?: string;
  jobName?: string;
}

export interface MapperOpWithEntries {
  mapperClassName: string;
  mapperMethodName: string;
  methodHash: string | null;
  entries: FlowEntry[];
}

export interface FlowData {
  table: string;
  project: string;
  operations: {
    select: MapperOpWithEntries[];
    insert: MapperOpWithEntries[];
    update: MapperOpWithEntries[];
    delete: MapperOpWithEntries[];
  };
  stats: {
    selectCount: number;
    insertCount: number;
    updateCount: number;
    deleteCount: number;
    totalEntries: number;
  };
}

export interface ColumnMatch {
  tableName: string;
  project: string;
  description: string | null;
  columnName: string;
  columnComment: string;
}

export interface SearchResult {
  tableMatches: BusinessTable[];
  columnMatches: ColumnMatch[];
}

export interface TableRelation {
  relatedTable: string;
  relationType: 'sql_join' | 'column_hint';
  detail: string;
  extra: string;
  count: number;
}

export interface RelationsData {
  table: string;
  project: string;
  relations: TableRelation[];
  stats: {
    total: number;
    sqlJoinCount: number;
    columnHintCount: number;
  };
}

export type TableWorkspaceTab = 'columns' | 'flow' | 'relations';
