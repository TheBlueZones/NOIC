// 骨架屏组件 - 用于页面加载状态

'use client';

/** 单个骨架条 */
export function SkeletonLine({ width = '100%', height = '1rem', className = '' }: {
  width?: string;
  height?: string;
  className?: string;
}) {
  return (
    <div
      className={`rounded-md skeleton-shimmer ${className}`}
      style={{ width, height, background: 'var(--card-hover)' }}
    />
  );
}

/** 调用链骨架屏 */
export function ChainSkeleton() {
  return (
    <div className="p-6 space-y-4 animate-fade-in">
      {/* 标题区 */}
      <div className="flex items-center gap-3 mb-6">
        <SkeletonLine width="3rem" height="1.5rem" />
        <SkeletonLine width="60%" height="1.5rem" />
      </div>
      {/* 树形节点 */}
      {[0, 1, 2, 3, 4].map(i => (
        <div key={i} className="flex items-center gap-2" style={{ paddingLeft: `${i * 24}px` }}>
          <SkeletonLine width="1rem" height="1rem" />
          <SkeletonLine width={`${70 - i * 8}%`} height="2.5rem" />
        </div>
      ))}
    </div>
  );
}

/** 表格/列表骨架屏 */
export function ListSkeleton({ rows = 8 }: { rows?: number }) {
  const widths = [65, 80, 55, 72, 60, 85, 50, 75, 68, 82];
  return (
    <div className="p-6 space-y-3 animate-fade-in">
      <SkeletonLine width="30%" height="1.5rem" className="mb-4" />
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex items-center gap-3">
          <SkeletonLine width="4rem" height="1.5rem" />
          <SkeletonLine width={`${widths[i % widths.length]}%`} height="1.5rem" />
        </div>
      ))}
    </div>
  );
}

/** Dashboard 卡片骨架屏 */
export function DashboardSkeleton() {
  return (
    <div className="p-6 animate-fade-in">
      <SkeletonLine width="12rem" height="2rem" className="mb-6" />
      {/* 统计卡片 */}
      <div className="grid grid-cols-4 gap-4 mb-8">
        {[0, 1, 2, 3].map(i => (
          <div key={i} className="glass-card p-4 space-y-2">
            <SkeletonLine width="60%" height="0.875rem" />
            <SkeletonLine width="40%" height="1.75rem" />
          </div>
        ))}
      </div>
      {/* 表格 */}
      <div className="glass-card p-4 space-y-3">
        <SkeletonLine width="8rem" height="1.25rem" className="mb-2" />
        {[0, 1, 2, 3, 4].map(i => (
          <div key={i} className="flex gap-4">
            <SkeletonLine width="5rem" height="1.25rem" />
            <SkeletonLine width="3rem" height="1.25rem" />
            <SkeletonLine width="4rem" height="1.25rem" />
            <SkeletonLine width="3rem" height="1.25rem" />
          </div>
        ))}
      </div>
    </div>
  );
}

/** 图表骨架屏（血缘图/ER图） */
export function GraphSkeleton() {
  return (
    <div className="flex items-center justify-center h-full animate-fade-in">
      <div className="text-center space-y-4">
        <div className="flex items-center justify-center gap-6">
          <SkeletonLine width="8rem" height="3rem" className="rounded-lg" />
          <SkeletonLine width="4rem" height="0.25rem" />
          <SkeletonLine width="8rem" height="3rem" className="rounded-lg" />
          <SkeletonLine width="4rem" height="0.25rem" />
          <SkeletonLine width="8rem" height="3rem" className="rounded-lg" />
        </div>
        <p className="text-sm" style={{ color: 'var(--muted)' }}>加载中...</p>
      </div>
    </div>
  );
}
