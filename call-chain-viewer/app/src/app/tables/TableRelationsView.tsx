'use client';

import { useCallback, useEffect, useMemo } from 'react';
import {
  ReactFlow,
  Background,
  Controls,
  type Node,
  type Edge,
  Position,
  MarkerType,
  useNodesState,
  useEdgesState,
} from '@xyflow/react';
import '@xyflow/react/dist/style.css';
import { LoadingState } from '@/components/ui/LoadingState';
import type { RelationsData, TableRelation } from '@/types/table-workspace';

const RELATION_COLORS = {
  sql_join: {
    bg: 'bg-cyan-50 dark:bg-cyan-900/20',
    border: 'border-cyan-300 dark:border-cyan-700',
    text: 'text-cyan-700 dark:text-cyan-300',
    badge: 'bg-cyan-100 dark:bg-cyan-900/40 text-cyan-700 dark:text-cyan-300',
    edge: '#06b6d4',
  },
  column_hint: {
    bg: 'bg-violet-50 dark:bg-violet-900/20',
    border: 'border-violet-300 dark:border-violet-700',
    text: 'text-violet-700 dark:text-violet-300',
    badge:
      'bg-violet-100 dark:bg-violet-900/40 text-violet-700 dark:text-violet-300',
    edge: '#8b5cf6',
  },
} as const;

function buildRelationGraph(
  tableName: string,
  relations: TableRelation[]
): { nodes: Node[]; edges: Edge[] } {
  const nodes: Node[] = [];
  const edges: Edge[] = [];

  nodes.push({
    id: 'center',
    type: 'default',
    position: { x: 0, y: 0 },
    data: { label: tableName },
    style: {
      background: '#1e293b',
      color: '#fff',
      border: '2px solid #3b82f6',
      borderRadius: '10px',
      padding: '12px 24px',
      fontSize: '13px',
      fontWeight: 700,
      fontFamily: 'monospace',
      boxShadow: '0 4px 12px rgba(59,130,246,0.3)',
    },
    sourcePosition: Position.Right,
    targetPosition: Position.Left,
  });

  const count = relations.length;
  const radius = Math.max(220, count * 28);

  relations.forEach((rel, i) => {
    const angle = (2 * Math.PI * i) / count - Math.PI / 2;
    const x = Math.cos(angle) * radius;
    const y = Math.sin(angle) * radius;

    const colors = RELATION_COLORS[rel.relationType];
    const isSqlJoin = rel.relationType === 'sql_join';

    nodes.push({
      id: `rel-${i}`,
      type: 'default',
      position: { x, y },
      data: { label: rel.relatedTable },
      style: {
        background: isSqlJoin ? '#ecfeff' : '#f5f3ff',
        color: isSqlJoin ? '#0e7490' : '#6d28d9',
        border: `2px solid ${isSqlJoin ? '#06b6d4' : '#8b5cf6'}`,
        borderRadius: '8px',
        padding: '8px 16px',
        fontSize: '12px',
        fontWeight: 600,
        fontFamily: 'monospace',
        cursor: 'pointer',
      },
      sourcePosition: Position.Left,
      targetPosition: Position.Right,
    });

    const edgeLabel = isSqlJoin
      ? rel.detail + (rel.count > 1 ? ` ×${rel.count}` : '')
      : rel.detail;

    edges.push({
      id: `e-${i}`,
      source: 'center',
      target: `rel-${i}`,
      label: edgeLabel,
      labelStyle: { fontSize: 10, fill: '#6b7280' },
      labelBgStyle: { fill: '#fff', fillOpacity: 0.85 },
      labelBgPadding: [4, 6] as [number, number],
      style: {
        stroke: colors.edge,
        strokeWidth: isSqlJoin ? 2 : 1.5,
        strokeDasharray: isSqlJoin ? undefined : '5 3',
      },
      markerEnd: {
        type: MarkerType.ArrowClosed,
        color: colors.edge,
        width: 16,
        height: 16,
      },
      animated: isSqlJoin,
    });
  });

  return { nodes, edges };
}

export function TableRelationsView({
  data,
  loading,
  tableName,
  onNavigateTable,
  onSelectRelation,
}: {
  data: RelationsData | null;
  loading: boolean;
  tableName: string;
  onNavigateTable: (tableName: string) => void;
  onSelectRelation?: (relation: TableRelation) => void;
}) {
  const graphData = useMemo(() => {
    if (!data || data.relations.length === 0) return null;
    return buildRelationGraph(tableName, data.relations);
  }, [data, tableName]);

  const [nodes, setNodes, onNodesChange] = useNodesState(
    graphData?.nodes || []
  );
  const [edges, setEdges, onEdgesChange] = useEdgesState(
    graphData?.edges || []
  );

  useEffect(() => {
    if (graphData) {
      setNodes(graphData.nodes);
      setEdges(graphData.edges);
    }
  }, [graphData, setNodes, setEdges]);

  const onNodeClick = useCallback(
    (_: React.MouseEvent, node: Node) => {
      if (node.id !== 'center') {
        const relation = data?.relations.find(
          (item) => item.relatedTable === node.data.label
        );
        if (relation) onSelectRelation?.(relation);
        onNavigateTable(node.data.label as string);
      }
    },
    [data?.relations, onNavigateTable, onSelectRelation]
  );

  if (loading) {
    return <LoadingState label="正在分析关联关系" />;
  }

  if (!data) return null;

  if (data.relations.length === 0) {
    return (
      <div className="flex items-center justify-center h-full text-gray-400">
        <div className="flex flex-col items-center gap-3">
          <svg
            className="w-12 h-12 opacity-30"
            fill="none"
            viewBox="0 0 24 24"
            stroke="currentColor"
          >
            <path
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeWidth={1.5}
              d="M13.828 10.172a4 4 0 00-5.656 0l-4 4a4 4 0 105.656 5.656l1.102-1.101m-.758-4.899a4 4 0 005.656 0l4-4a4 4 0 00-5.656-5.656l-1.1 1.1"
            />
          </svg>
          <span className="text-sm">未找到该表的关联关系</span>
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col h-full">
      <div className="flex items-center gap-4 px-6 py-3 border-b border-gray-200 dark:border-gray-800 bg-gray-50/50 dark:bg-gray-900/30">
        <span className="text-xs text-gray-500">
          共{' '}
          <span className="font-medium text-gray-700 dark:text-gray-300">
            {data.stats.total}
          </span>{' '}
          张关联表
        </span>
        {data.stats.sqlJoinCount > 0 && (
          <span
            className={`text-[10px] px-2 py-0.5 rounded-full ${RELATION_COLORS.sql_join.badge}`}
          >
            SQL JOIN: {data.stats.sqlJoinCount}
          </span>
        )}
        {data.stats.columnHintCount > 0 && (
          <span
            className={`text-[10px] px-2 py-0.5 rounded-full ${RELATION_COLORS.column_hint.badge}`}
          >
            字段推导: {data.stats.columnHintCount}
          </span>
        )}
        <span className="text-[10px] text-gray-400 ml-auto">
          点击关联表节点可跳转 · 实线=SQL JOIN · 虚线=字段推导
        </span>
      </div>

      <div className="flex-1 min-h-0">
        <ReactFlow
          nodes={nodes}
          edges={edges}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onNodeClick={onNodeClick}
          fitView
          fitViewOptions={{ padding: 0.3 }}
          minZoom={0.3}
          maxZoom={2}
          proOptions={{ hideAttribution: true }}
        >
          <Background color="#e5e7eb" gap={20} size={1} />
          <Controls showInteractive={false} />
        </ReactFlow>
      </div>

      <div className="border-t border-gray-200 dark:border-gray-800 max-h-48 overflow-auto">
        <table className="w-full text-xs">
          <thead className="bg-gray-50 dark:bg-gray-900/50 sticky top-0">
            <tr>
              <th className="px-4 py-2 text-left font-medium text-gray-500 dark:text-gray-400">
                关联表
              </th>
              <th className="px-4 py-2 text-left font-medium text-gray-500 dark:text-gray-400">
                来源
              </th>
              <th className="px-4 py-2 text-left font-medium text-gray-500 dark:text-gray-400">
                详情
              </th>
              <th className="px-4 py-2 text-left font-medium text-gray-500 dark:text-gray-400">
                备注
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-gray-100 dark:divide-gray-800">
            {data.relations.map((rel, idx) => {
              const colors = RELATION_COLORS[rel.relationType];
              return (
                <tr
                  key={idx}
                  className="hover:bg-gray-50 dark:hover:bg-gray-800/50 transition-colors"
                >
                  <td className="px-4 py-2 font-mono font-medium text-gray-900 dark:text-gray-100">
                    <button
                      type="button"
                      onClick={() => {
                        onSelectRelation?.(rel);
                        onNavigateTable(rel.relatedTable);
                      }}
                      className="font-mono font-medium underline-offset-2 hover:underline"
                    >
                      {rel.relatedTable}
                    </button>
                  </td>
                  <td className="px-4 py-2">
                    <span
                      className={`px-1.5 py-0.5 rounded text-[10px] font-medium ${colors.badge}`}
                    >
                      {rel.relationType === 'sql_join'
                        ? 'SQL JOIN'
                        : '字段推导'}
                    </span>
                  </td>
                  <td className="px-4 py-2 text-gray-600 dark:text-gray-400 font-mono">
                    {rel.detail}
                    {rel.relationType === 'sql_join' && rel.count > 1
                      ? ` ×${rel.count}`
                      : ''}
                  </td>
                  <td
                    className="px-4 py-2 text-gray-500 dark:text-gray-500 truncate max-w-[200px]"
                    title={rel.extra}
                  >
                    {rel.extra}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}
