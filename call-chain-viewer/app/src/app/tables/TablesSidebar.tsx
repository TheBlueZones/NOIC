'use client';

import { ProjectSelector } from '@/components/ProjectSelector';
import type { WorkbenchProject } from '@/components/workbench/WorkbenchDataProvider';
import type { UsePresetsResult } from '@/hooks/usePresets';
import type { BusinessTable, SearchResult } from '@/types/table-workspace';

interface TablesSidebarProps {
  projects: WorkbenchProject[];
  presetState: UsePresetsResult;
  selectedProjects: Set<string>;
  isAllSelected: boolean;
  tableSearch: string;
  searchResult: SearchResult | null;
  searchLoading: boolean;
  filteredTables: BusinessTable[];
  tables: BusinessTable[];
  selectedTable: BusinessTable | null;
  loading: boolean;
  onSearchChange: (value: string) => void;
  onSelectTable: (table: BusinessTable) => void;
}

function TableListItem({
  table,
  active,
  onSelect,
}: {
  table: BusinessTable;
  active: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      aria-current={active ? 'true' : undefined}
      onClick={onSelect}
      className={`w-full border-b border-[var(--line)] px-3 py-2.5 text-left transition-colors ${
        active ? 'bg-[var(--accent-light)]' : 'hover:bg-[var(--panel-raised)]'
      }`}
    >
      <span
        className={`block truncate font-mono text-xs ${
          active
            ? 'font-semibold text-[var(--accent-hover)]'
            : 'text-[var(--text)]'
        }`}
        title={table.tableName}
      >
        {table.tableName}
      </span>
      {table.description ? (
        <span
          className="mt-0.5 block truncate text-[11px] text-[var(--text-muted)]"
          title={table.description}
        >
          {table.description}
        </span>
      ) : null}
    </button>
  );
}

export function TablesSidebar({
  projects,
  presetState,
  selectedProjects,
  isAllSelected,
  tableSearch,
  searchResult,
  searchLoading,
  filteredTables,
  tables,
  selectedTable,
  loading,
  onSearchChange,
  onSelectTable,
}: TablesSidebarProps) {
  const selectTable = (table: BusinessTable) => {
    const knownTable = tables.find(
      (candidate) =>
        candidate.tableName === table.tableName &&
        candidate.project === table.project
    );
    onSelectTable(knownTable || table);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <section className="border-b border-[var(--line)] pb-3">
        <h3 className="text-xs font-semibold text-[var(--text)]">项目</h3>
        <div className="mt-2">
          <ProjectSelector
            projects={projects}
            presets={presetState.presets}
            selectedProjects={selectedProjects}
            isAllSelected={isAllSelected}
            toggleProject={presetState.toggleProject}
            toggleAll={presetState.toggleAll}
            applyPreset={presetState.applyPreset}
            matchingPreset={presetState.matchingPreset}
          />
        </div>
      </section>

      <section className="border-b border-[var(--line)] py-3">
        <h3 className="text-xs font-semibold text-[var(--text)]">
          {searchResult ? '搜索结果' : `业务表 (${filteredTables.length})`}
        </h3>
        <div className="relative mt-2">
          <input
            type="search"
            aria-label="搜索业务表"
            placeholder="搜索表名或字段名..."
            value={tableSearch}
            onChange={(event) => onSearchChange(event.target.value)}
            className="w-full rounded-md border border-[var(--line)] bg-[var(--canvas)] px-2 py-1.5 pr-8 text-xs text-[var(--text)]"
          />
          {searchLoading ? (
            <span
              aria-label="正在搜索"
              className="absolute right-2 top-2 text-xs text-[var(--text-muted)]"
            >
              …
            </span>
          ) : null}
          {tableSearch && !searchLoading ? (
            <button
              type="button"
              aria-label="清除表搜索"
              onClick={() => onSearchChange('')}
              className="absolute right-2 top-1.5 text-xs text-[var(--text-muted)] hover:text-[var(--text)]"
            >
              ×
            </button>
          ) : null}
        </div>
      </section>

      <div className="min-h-0 flex-1 overflow-y-auto">
        {searchResult ? (
          <>
            {searchResult.tableMatches.length > 0 ? (
              <section aria-label="表名匹配">
                <h3 className="border-b border-[var(--line)] px-3 py-2 text-[11px] font-semibold text-[var(--text-muted)]">
                  表名匹配 ({searchResult.tableMatches.length})
                </h3>
                {searchResult.tableMatches.map((table) => (
                  <TableListItem
                    key={`table:${table.project}:${table.tableName}`}
                    table={table}
                    active={
                      selectedTable?.tableName === table.tableName &&
                      selectedTable.project === table.project
                    }
                    onSelect={() => selectTable(table)}
                  />
                ))}
              </section>
            ) : null}
            {searchResult.columnMatches.length > 0 ? (
              <section aria-label="字段匹配">
                <h3 className="border-b border-[var(--line)] px-3 py-2 text-[11px] font-semibold text-[var(--text-muted)]">
                  字段匹配 ({searchResult.columnMatches.length})
                </h3>
                {searchResult.columnMatches.map((column, index) => {
                  const active =
                    selectedTable?.tableName === column.tableName &&
                    selectedTable.project === column.project;
                  const matchedTable = tables.find(
                    (table) =>
                      table.tableName === column.tableName &&
                      table.project === column.project
                  );
                  return (
                    <button
                      key={`column:${column.project}:${column.tableName}:${column.columnName}:${index}`}
                      type="button"
                      aria-current={active ? 'true' : undefined}
                      onClick={() => {
                        if (matchedTable) onSelectTable(matchedTable);
                      }}
                      className="w-full border-b border-[var(--line)] px-3 py-2.5 text-left hover:bg-[var(--panel-raised)]"
                    >
                      <span className="block truncate font-mono text-xs font-semibold text-[var(--accent-hover)]">
                        {column.columnName}{' '}
                        <span className="text-[var(--text-muted)]">→</span>{' '}
                        {column.tableName}
                      </span>
                      {column.columnComment ? (
                        <span className="mt-0.5 block truncate text-[11px] text-[var(--text-muted)]">
                          {column.columnComment}
                        </span>
                      ) : null}
                    </button>
                  );
                })}
              </section>
            ) : null}
            {searchResult.tableMatches.length === 0 &&
            searchResult.columnMatches.length === 0 &&
            !searchLoading ? (
              <p className="p-4 text-center text-xs text-[var(--text-muted)]">
                无匹配结果
              </p>
            ) : null}
          </>
        ) : (
          <>
            {filteredTables.map((table) => (
              <TableListItem
                key={`${table.project}:${table.tableName}`}
                table={table}
                active={
                  selectedTable?.tableName === table.tableName &&
                  selectedTable.project === table.project
                }
                onSelect={() => onSelectTable(table)}
              />
            ))}
            {filteredTables.length === 0 && !loading ? (
              <p className="p-4 text-center text-xs text-[var(--text-muted)]">
                无匹配结果
              </p>
            ) : null}
            {loading && filteredTables.length === 0 ? (
              <p className="p-4 text-center text-xs text-[var(--text-muted)]">
                加载中...
              </p>
            ) : null}
          </>
        )}
      </div>
    </div>
  );
}
