'use client';

import { useEffect, useState, useSyncExternalStore, type ReactNode } from 'react';
import { PresetModal } from './PresetModal';
import { PromptManager } from './PromptManager';
import { CommandPalette } from './workbench/CommandPalette';
import { NavigationRail } from './workbench/NavigationRail';
import { useWorkbenchData } from './workbench/WorkbenchDataProvider';

interface AppLayoutProps {
  children: ReactNode;
}

interface ThemeToggleProps {
  preference: string | null;
  onPreferenceChange: (value: 'dark' | 'light') => Promise<void>;
}

const SYSTEM_DARK_THEME_QUERY = '(prefers-color-scheme: dark)';

function subscribeToSystemTheme(onChange: () => void) {
  const mediaQuery = window.matchMedia(SYSTEM_DARK_THEME_QUERY);
  mediaQuery.addEventListener('change', onChange);
  return () => mediaQuery.removeEventListener('change', onChange);
}

function getSystemThemeSnapshot() {
  return window.matchMedia(SYSTEM_DARK_THEME_QUERY).matches;
}

function getServerSystemThemeSnapshot() {
  return false;
}

function ThemeToggle({ preference, onPreferenceChange }: ThemeToggleProps) {
  const systemDark = useSyncExternalStore(
    subscribeToSystemTheme,
    getSystemThemeSnapshot,
    getServerSystemThemeSnapshot,
  );
  const [sessionTheme, setSessionTheme] = useState<'dark' | 'light' | null>(null);
  const theme = sessionTheme
    ?? (preference === 'dark' || preference === 'light'
      ? preference
      : systemDark ? 'dark' : 'light');

  useEffect(() => {
    document.documentElement.classList.toggle('dark', theme === 'dark');
  }, [theme]);

  const toggle = () => {
    const next = theme === 'dark' ? 'light' : 'dark';
    setSessionTheme(next);
    document.documentElement.classList.toggle('dark', next === 'dark');
    void onPreferenceChange(next).catch(() => {
      // WorkbenchDataProvider retains the persistent write error for page-level display.
    });
  };

  const label = theme === 'dark' ? '切换亮色模式' : '切换暗色模式';

  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={toggle}
      className="sidebar-btn-hover inline-flex h-10 w-10 items-center justify-center rounded-md text-[var(--sidebar-text-muted)] transition-colors"
    >
      {theme === 'dark' ? (
        <svg aria-hidden="true" className="h-5 w-5" fill="none" viewBox="0 0 24 24" strokeWidth={1.6} stroke="currentColor">
          <path strokeLinecap="round" strokeLinejoin="round" d="M12 3v2.25m6.36.39-1.59 1.59M21 12h-2.25m-.39 6.36-1.59-1.59M12 18.75V21m-4.77-4.23-1.59 1.59M5.25 12H3m4.23-4.77L5.64 5.64M15.75 12a3.75 3.75 0 1 1-7.5 0 3.75 3.75 0 0 1 7.5 0Z" />
        </svg>
      ) : (
        <svg aria-hidden="true" className="h-5 w-5" fill="none" viewBox="0 0 24 24" strokeWidth={1.6} stroke="currentColor">
          <path strokeLinecap="round" strokeLinejoin="round" d="M21.75 15a9.7 9.7 0 0 1-3.75.75A9.75 9.75 0 0 1 8.25 6c0-1.33.27-2.6.75-3.75A9.75 9.75 0 1 0 21.75 15Z" />
        </svg>
      )}
    </button>
  );
}

function PresetTrigger({ onOpen }: { onOpen: () => void }) {
  return (
    <button
      type="button"
      aria-label="预设管理"
      title="预设管理"
      onClick={onOpen}
      className="sidebar-btn-hover inline-flex h-10 w-10 items-center justify-center rounded-md text-[var(--sidebar-text-muted)] transition-colors"
    >
      <svg aria-hidden="true" className="h-5 w-5" fill="none" viewBox="0 0 24 24" strokeWidth={1.6} stroke="currentColor">
        <path strokeLinecap="round" strokeLinejoin="round" d="m12 3 2.7 5.47 6.03.88-4.36 4.25 1.03 6-5.4-2.84-5.4 2.84 1.03-6-4.36-4.25 6.03-.88z" />
      </svg>
    </button>
  );
}

export function AppLayout({ children }: AppLayoutProps) {
  const {
    projects,
    presets,
    getPreference,
    setPreference,
    savePresets,
  } = useWorkbenchData();
  const [presetModalOpen, setPresetModalOpen] = useState(false);
  const themePreference = getPreference('ui.theme');

  const utilities = (
    <>
      <CommandPalette disabled={presetModalOpen} />
      <PresetTrigger onOpen={() => setPresetModalOpen(true)} />
      <PromptManager />
      <ThemeToggle
        key={themePreference ?? 'system'}
        preference={themePreference}
        onPreferenceChange={(value) => setPreference('ui.theme', value)}
      />
    </>
  );

  return (
    <div className="flex h-screen min-h-0 flex-col overflow-hidden bg-[var(--background)] min-[960px]:flex-row">
      <NavigationRail utilities={utilities} />
      <div className="min-h-0 min-w-0 flex-1 overflow-hidden">
        <div className="h-full w-full overflow-y-auto" data-scroll-container>
          {children}
        </div>
      </div>

      {presetModalOpen ? (
        <PresetModal
          presets={presets}
          allProjects={projects}
          onSave={async (nextPresets) => {
            await savePresets(nextPresets);
            setPresetModalOpen(false);
          }}
          onClose={() => setPresetModalOpen(false)}
        />
      ) : null}
    </div>
  );
}
