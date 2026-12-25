// 全局复制 Toast 提示

'use client';

import { createContext, useContext, useState, useCallback, useMemo } from 'react';

interface CopyToastContextType {
  showToast: (text: string) => void;
  toastText: string | null;
}

const CopyToastContext = createContext<CopyToastContextType>({
  showToast: () => {},
  toastText: null,
});

export function CopyToastProvider({ children }: { children: React.ReactNode }) {
  const [toastText, setToastText] = useState<string | null>(null);

  const showToast = useCallback((text: string) => {
    setToastText(text);
    setTimeout(() => setToastText(null), 1500);
  }, []);

  const value = useMemo(() => ({ showToast, toastText }), [showToast, toastText]);

  return (
    <CopyToastContext.Provider value={value}>
      {children}
      {toastText && (
        <div role="status" aria-live="polite" className="fixed bottom-6 left-1/2 -translate-x-1/2 px-4 py-2 rounded-lg shadow-lg text-sm flex items-center gap-2 z-50 bg-white dark:bg-gray-800 border border-gray-200 dark:border-gray-700">
          <svg className="w-4 h-4 text-green-500" fill="none" viewBox="0 0 24 24" strokeWidth={2} stroke="currentColor">
            <path strokeLinecap="round" strokeLinejoin="round" d="M9 12.75 11.25 15 15 9.75M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0Z" />
          </svg>
          <span>已复制</span>
          <code className="px-1.5 py-0.5 rounded text-xs max-w-[200px] truncate bg-gray-100 dark:bg-gray-700 text-gray-600 dark:text-gray-300">
            {toastText}
          </code>
        </div>
      )}
    </CopyToastContext.Provider>
  );
}

export function useCopyToast() {
  return useContext(CopyToastContext);
}
