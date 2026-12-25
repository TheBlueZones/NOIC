'use client';

import { useEffect, useState, type ReactNode } from 'react';
import Link from 'next/link';
import { usePathname } from 'next/navigation';

export interface GlobalNavigationItem {
  id: 'search' | 'dashboard' | 'tables' | 'impact' | 'favorites' | 'prompts';
  label: string;
  href: string;
  icon: ReactNode;
}

function NavigationIcon({ children }: { children: ReactNode }) {
  return (
    <svg
      aria-hidden="true"
      className="h-5 w-5"
      fill="none"
      viewBox="0 0 24 24"
      strokeWidth={1.7}
      stroke="currentColor"
    >
      {children}
    </svg>
  );
}

export const GLOBAL_NAV_ITEMS: readonly GlobalNavigationItem[] = [
  {
    id: 'search',
    label: '搜索',
    href: '/',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="m21 21-4.35-4.35m1.1-5.15a6.25 6.25 0 1 1-12.5 0 6.25 6.25 0 0 1 12.5 0Z" /></NavigationIcon>,
  },
  {
    id: 'dashboard',
    label: '大盘',
    href: '/dashboard',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="M4 19V9m5 10V5m5 14v-7m5 7V3" /></NavigationIcon>,
  },
  {
    id: 'tables',
    label: '表结构',
    href: '/tables',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="M4 5.5h16v13H4zM4 10h16M10 5.5v13" /></NavigationIcon>,
  },
  {
    id: 'impact',
    label: '影响面',
    href: '/impact',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="M12 4v5m0 0-4 3m4-3 4 3M8 12v5m8-5v5M5 20h6v-3H5zm8 0h6v-3h-6z" /></NavigationIcon>,
  },
  {
    id: 'favorites',
    label: '收藏',
    href: '/favorites',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="m12 3 2.7 5.47 6.03.88-4.36 4.25 1.03 6-5.4-2.84-5.4 2.84 1.03-6-4.36-4.25 6.03-.88z" /></NavigationIcon>,
  },
  {
    id: 'prompts',
    label: '提示词',
    href: '/prompts',
    icon: <NavigationIcon><path strokeLinecap="round" strokeLinejoin="round" d="M5 5h14v11H9l-4 3zm4 4h6m-6 3h4" /></NavigationIcon>,
  },
];

export interface NavigationRailProps {
  utilities?: ReactNode;
}

function navigationLayout(width: number) {
  return width < 960 ? 'top-toolbar' : 'rail';
}

function isCurrentRoute(pathname: string, href: string) {
  if (href === '/') return pathname === '/';
  return pathname === href || pathname.startsWith(`${href}/`);
}

export function NavigationRail({ utilities }: NavigationRailProps) {
  const pathname = usePathname();
  const [layout, setLayout] = useState<'rail' | 'top-toolbar'>('rail');

  useEffect(() => {
    const updateLayout = () => setLayout(navigationLayout(window.innerWidth));
    updateLayout();
    window.addEventListener('resize', updateLayout);
    return () => window.removeEventListener('resize', updateLayout);
  }, []);

  const isToolbar = layout === 'top-toolbar';

  return (
    <nav
      aria-label="主导航"
      data-layout={layout}
      className={isToolbar
        ? 'relative z-40 flex h-14 w-full shrink-0 items-center gap-2 border-b border-[var(--sidebar-border)] bg-[var(--sidebar-bg)] px-2'
        : 'relative z-40 flex h-full w-14 shrink-0 flex-col border-r border-[var(--sidebar-border)] bg-[var(--sidebar-bg)] py-3'}
    >
      <div className={isToolbar
        ? 'flex min-w-0 flex-1 items-center gap-1 overflow-x-auto'
        : 'flex min-h-0 flex-1 flex-col items-center gap-1 overflow-y-auto'}
      >
        {GLOBAL_NAV_ITEMS.map((item) => {
          const active = isCurrentRoute(pathname, item.href);
          return (
            <Link
              key={item.id}
              href={item.href}
              aria-current={active ? 'page' : undefined}
              title={item.label}
              className={`sidebar-nav-link flex h-10 w-10 shrink-0 items-center justify-center rounded-md transition-colors ${active ? 'sidebar-nav-active' : ''}`}
              style={{
                background: active ? 'var(--sidebar-active)' : 'transparent',
                color: active ? 'var(--sidebar-active-text)' : 'var(--sidebar-text)',
              }}
            >
              {item.icon}
              <span className="sr-only">{item.label}</span>
            </Link>
          );
        })}
      </div>
      {utilities ? (
        <div
          aria-label="全局工具"
          className={isToolbar
            ? 'flex shrink-0 items-center gap-1 border-l border-[var(--sidebar-border)] pl-2'
            : 'flex shrink-0 flex-col items-center gap-1 border-t border-[var(--sidebar-border)] pt-2'}
        >
          {utilities}
        </div>
      ) : null}
    </nav>
  );
}
