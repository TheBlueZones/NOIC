'use client';

import { useState, useEffect, useRef } from 'react';
import type { PromptData, Snippet } from '@/lib/prompts';

export function PromptManager() {
    const [isOpen, setIsOpen] = useState(false);
    const [data, setData] = useState<PromptData>({ systemPrompt: '', snippets: [] });
    const [loading, setLoading] = useState(false);
    const [loadError, setLoadError] = useState<string | null>(null);
    const [saveError, setSaveError] = useState<string | null>(null);
    const [copyError, setCopyError] = useState<string | null>(null);

    // UI State
    const [mode, setMode] = useState<'list' | 'edit'>('list');
    const [editingSnippet, setEditingSnippet] = useState<Partial<Snippet>>({});
    const [copiedId, setCopiedId] = useState<string | null>(null);

    const containerRef = useRef<HTMLDivElement>(null);
    const loadSequenceRef = useRef(0);

    const loadData = async () => {
        const sequence = loadSequenceRef.current + 1;
        loadSequenceRef.current = sequence;
        setLoading(true);
        setLoadError(null);
        setCopyError(null);
        try {
            const res = await fetch('/api/prompts');
            const json = await res.json().catch(() => null) as {
                success?: boolean;
                data?: PromptData;
                error?: string;
            } | null;
            if (!res.ok || json?.success !== true || !json.data) {
                throw new Error(json?.error || '加载失败，请重试');
            }
            if (sequence !== loadSequenceRef.current) return;
            setData(json.data);
        } catch (e) {
            if (sequence !== loadSequenceRef.current) return;
            setLoadError(e instanceof Error ? e.message : '加载失败，请重试');
        } finally {
            if (sequence === loadSequenceRef.current) setLoading(false);
        }
    };

    useEffect(() => {
        if (!isOpen) return undefined;
        void loadData();
        return () => {
            loadSequenceRef.current += 1;
        };
    }, [isOpen]);

    const saveData = async (newData: PromptData) => {
        setSaveError(null);
        try {
            const response = await fetch('/api/prompts', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify(newData),
            });
            const json = await response.json() as {
                success?: boolean;
                data?: PromptData;
                error?: string;
            };
            if (!response.ok || json.success !== true) {
                throw new Error(json.error || '保存失败，请重试');
            }
            setData(json.data ?? newData);
            return true;
        } catch (e) {
            setSaveError(e instanceof Error ? e.message : '保存失败，请重试');
            return false;
        }
    };

    useEffect(() => {
        const handler = (e: MouseEvent) => {
            if (containerRef.current && !containerRef.current.contains(e.target as Node)) {
                setIsOpen(false);
                setMode('list');
            }
        };
        document.addEventListener('mousedown', handler);
        return () => document.removeEventListener('mousedown', handler);
    }, []);

    const handleCopy = async (snippet: Snippet) => {
        setCopyError(null);
        setCopiedId(null);
        try {
            await navigator.clipboard.writeText(snippet.content);
            setCopiedId(snippet.id);
            setTimeout(() => setCopiedId(null), 1500);
        } catch {
            setCopyError('复制失败，请检查浏览器权限');
        }
    };

    const handleDelete = async (id: string, e: React.MouseEvent) => {
        e.stopPropagation();
        if (!confirm('确定删除这个提示词吗？')) return;
        const newSnippets = (data.snippets || []).filter(s => s.id !== id);
        await saveData({ ...data, snippets: newSnippets });
    };

    const handleEdit = (snippet: Snippet, e: React.MouseEvent) => {
        e.stopPropagation();
        setEditingSnippet(snippet);
        setMode('edit');
    };

    const handleAdd = () => {
        setEditingSnippet({ id: crypto.randomUUID(), label: '', content: '' });
        setMode('edit');
    };

    const handleSaveEdit = async () => {
        if (!editingSnippet.label || !editingSnippet.content) return;
        const snippets = [...(data.snippets || [])];
        const index = snippets.findIndex(s => s.id === editingSnippet.id);
        if (index > -1) {
            snippets[index] = editingSnippet as Snippet;
        } else {
            snippets.push(editingSnippet as Snippet);
        }
        const saved = await saveData({ ...data, snippets });
        if (saved) setMode('list');
    };

    return (
        <div className="relative" data-prompt-manager ref={containerRef}>
            {/* Trigger Button */}
            <button
                aria-label="常用提示词"
                onClick={() => setIsOpen(!isOpen)}
                className={`w-10 h-10 flex items-center justify-center rounded-xl transition-all duration-200 
                    ${isOpen ? 'bg-blue-600 text-white shadow-lg shadow-blue-500/20' : 'text-gray-500 hover:bg-gray-100 dark:hover:bg-white/10 dark:text-gray-400'}`}
                title="常用提示词"
            >
                <svg className="w-5 h-5" fill="none" viewBox="0 0 24 24" strokeWidth={1.5} stroke="currentColor">
                    <path strokeLinecap="round" strokeLinejoin="round" d="M7.5 8.25h9m-9 3H12m-9.75 1.51c0 1.6 1.123 2.994 2.707 3.227 1.129.166 2.27.293 3.423.379.35.026.67.21.865.501L12 21l2.755-4.133a1.14 1.14 0 0 1 .865-.501 48.172 48.172 0 0 0 3.423-.379c1.584-.233 2.707-1.626 2.707-3.228V6.741c0-1.602-1.123-2.995-2.707-3.228A48.394 48.394 0 0 0 12 3c-2.392 0-4.744.175-7.043.513C3.373 3.746 2.25 5.14 2.25 6.741v6.018Z" />
                </svg>
            </button>

            {/* Popover Panel */}
            {isOpen && (
                <div
                    data-prompt-popover
                    className="absolute left-[calc(100%+16px)] bottom-0 w-[360px] 
                    rounded-2xl shadow-2xl border border-gray-200/50 dark:border-white/10 
                    bg-white/80 dark:bg-[#1e1e2e]/90 backdrop-blur-xl z-50 flex flex-col overflow-hidden text-sm animate-in fade-in slide-in-from-left-2 duration-200"
                    style={{ maxHeight: '600px', boxShadow: '0 20px 40px -4px rgba(0,0,0,0.2)' }}
                >
                    {/* Header */}
                    <div className="p-4 border-b border-gray-100 dark:border-white/5 flex items-center justify-between">
                        <h3 className="font-semibold text-gray-800 dark:text-gray-100 flex items-center gap-2">
                            <span className="w-1 h-4 bg-blue-500 rounded-full"></span>
                            {mode === 'list' ? '常用提示词' : (editingSnippet.id ? '编辑提示词' : '新建提示词')}
                        </h3>
                        {mode === 'list' && (
                            <button
                                onClick={handleAdd}
                                className="px-3 py-1.5 bg-blue-600 hover:bg-blue-700 active:scale-95 text-white text-xs font-medium rounded-lg transition-all shadow-lg shadow-blue-500/20 flex items-center gap-1"
                            >
                                <svg className="w-3.5 h-3.5" viewBox="0 0 20 20" fill="currentColor"><path d="M10.75 4.75a.75.75 0 00-1.5 0v4.5h-4.5a.75.75 0 000 1.5h4.5v4.5a.75.75 0 001.5 0v-4.5h4.5a.75.75 0 000-1.5h-4.5v-4.5z" /></svg>
                                新建
                            </button>
                        )}
                        {mode === 'edit' && (
                            <button
                                onClick={() => setMode('list')}
                                className="text-xs px-2 py-1 text-gray-500 hover:text-gray-800 dark:text-gray-400 dark:hover:text-white transition-colors"
                            >
                                取消
                            </button>
                        )}
                    </div>

                    {/* Body */}
                    <div className="flex-1 overflow-y-auto p-3 custom-scrollbar">
                        {saveError ? (
                            <p role="alert" className="mb-3 text-xs text-red-600 dark:text-red-400">
                                {saveError}
                            </p>
                        ) : null}
                        {copyError ? (
                            <p role="alert" className="mb-3 text-xs text-red-600 dark:text-red-400">
                                {copyError}
                            </p>
                        ) : null}
                        {loading ? (
                            <div className="flex flex-col items-center justify-center py-12 text-gray-400 gap-2">
                                <div className="w-5 h-5 border-2 border-blue-500/30 border-t-blue-500 rounded-full animate-spin"></div>
                                <span className="text-xs">加载数据中...</span>
                            </div>
                        ) : loadError ? (
                            <div role="alert" className="flex flex-col items-center justify-center gap-3 py-12 text-center">
                                <p className="text-xs text-red-600 dark:text-red-400">
                                    {loadError}
                                </p>
                                <button
                                    type="button"
                                    onClick={() => void loadData()}
                                    className="rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white transition-colors hover:bg-blue-700"
                                >
                                    重试加载
                                </button>
                            </div>
                        ) : mode === 'list' ? (
                            <div className="space-y-2">
                                {(data.snippets || []).length === 0 ? (
                                    <div className="flex flex-col items-center justify-center py-12 text-gray-400 gap-3">
                                        <div className="w-12 h-12 rounded-full bg-gray-100 dark:bg-white/5 flex items-center justify-center">
                                            <svg className="w-6 h-6 opacity-50" fill="none" viewBox="0 0 24 24" strokeWidth={1.5} stroke="currentColor"><path strokeLinecap="round" strokeLinejoin="round" d="M19.5 14.25v-2.625a3.375 3.375 0 0 0-3.375-3.375h-1.5A1.125 1.125 0 0 1 13.5 7.125v-1.5a3.375 3.375 0 0 0-3.375-3.375H8.25m0 12.75h7.5m-7.5 3H12M10.5 2.25H5.625c-.621 0-1.125.504-1.125 1.125v17.25c0 .621.504 1.125 1.125 1.125h12.75c.621 0 1.125-.504 1.125-1.125V11.25a9 9 0 0 0-9-9Z" /></svg>
                                        </div>
                                        <p className="text-xs">暂无常用提示词</p>
                                    </div>
                                ) : (
                                    (data.snippets || []).map((snippet) => (
                                        <div
                                            key={snippet.id}
                                            className="group relative rounded-xl border border-transparent
                                                bg-gray-50 dark:bg-white/5 hover:bg-white dark:hover:bg-white/10
                                                hover:border-gray-200 dark:hover:border-white/10 hover:shadow-lg hover:shadow-black/5
                                                transition-all duration-200"
                                        >
                                            <button
                                                type="button"
                                                aria-label={`复制提示词：${snippet.label}`}
                                                className="block w-full cursor-pointer rounded-xl p-3 text-left"
                                                onClick={() => void handleCopy(snippet)}
                                            >
                                                <div className="mb-1.5 truncate pr-16 font-medium text-gray-800 dark:text-gray-200">
                                                    {snippet.label}
                                                </div>
                                                <div className="line-clamp-2 text-xs leading-relaxed text-gray-500 opacity-80 group-hover:opacity-100 dark:text-gray-400">
                                                    {snippet.content}
                                                </div>
                                            </button>

                                            {/* Edit/Delete Actions (Absolute) */}
                                            <div className="absolute top-2 right-2 flex gap-1 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity">
                                                <button
                                                    type="button"
                                                    onClick={(e) => handleEdit(snippet, e)}
                                                    className="p-1.5 text-gray-400 hover:text-blue-500 hover:bg-blue-50 dark:hover:bg-blue-500/20 rounded-lg transition-colors"
                                                    title="编辑"
                                                >
                                                    <svg className="w-3.5 h-3.5" viewBox="0 0 20 20" fill="currentColor"><path d="M5.433 13.917l1.262-3.155A4 4 0 017.58 9.42l6.92-6.918a2.121 2.121 0 013 3l-6.92 6.918c-.383.383-.84.685-1.343.886l-3.154 1.262a.5.5 0 01-.65-.65z" /><path d="M3.5 5.75c0-.69.56-1.25 1.25-1.25H10A.75.75 0 0010 3H4.75A2.75 2.75 0 002 5.75v9.5A2.75 2.75 0 004.75 18h9.5A2.75 2.75 0 0017 15.25V10a.75.75 0 00-1.5 0v5.25c0 .69-.56 1.25-1.25 1.25h-9.5c-.69 0-1.25-.56-1.25-1.25v-9.5z" /></svg>
                                                </button>
                                                <button
                                                    type="button"
                                                    onClick={(e) => handleDelete(snippet.id, e)}
                                                    className="p-1.5 text-gray-400 hover:text-red-500 hover:bg-red-50 dark:hover:bg-red-500/20 rounded-lg transition-colors"
                                                    title="删除"
                                                >
                                                    <svg className="w-3.5 h-3.5" viewBox="0 0 20 20" fill="currentColor"><path fillRule="evenodd" d="M8.75 1A2.75 2.75 0 006 3.75v.443c-.795.077-1.584.176-2.365.298a.75.75 0 10.23 1.482l.149-.022.841 10.518A2.75 2.75 0 007.596 19h4.807a2.75 2.75 0 002.742-2.53l.841-10.52.149.023a.75.75 0 00.23-1.482A41.03 41.03 0 0014 4.193V3.75A2.75 2.75 0 0011.25 1h-2.5zM10 4c.84 0 1.673.025 2.5.075V3.75c0-.69-.56-1.25-1.25-1.25h-2.5c-.69 0-1.25.56-1.25 1.25v.325C8.327 4.025 9.16 4 10 4zM8.58 7.72a.75.75 0 00-1.5.06l.3 7.5a.75.75 0 101.5-.06l-.3-7.5zm4.34.06a.75.75 0 10-1.5-.06l-.3 7.5a.75.75 0 101.5.06l.3-7.5z" clipRule="evenodd" /></svg>
                                                </button>
                                            </div>

                                            {/* Copied Overlay */}
                                            {copiedId === snippet.id && (
                                                <div aria-live="polite" className="pointer-events-none absolute inset-0 bg-green-500/90 backdrop-blur-sm text-white flex flex-col items-center justify-center rounded-xl animate-in fade-in zoom-in duration-200">
                                                    <svg className="w-6 h-6 mb-1" fill="none" viewBox="0 0 24 24" strokeWidth={2.5} stroke="currentColor">
                                                        <path strokeLinecap="round" strokeLinejoin="round" d="M4.5 12.75l6 6 9-13.5" />
                                                    </svg>
                                                    <span className="text-xs font-bold">已复制</span>
                                                </div>
                                            )}
                                        </div>
                                    ))
                                )}
                            </div>
                        ) : (
                            <div className="space-y-4 pt-1">
                                <div>
                                    <label className="block text-xs font-semibold text-gray-500 dark:text-gray-400 mb-1.5">标签名称</label>
                                    <input
                                        className="w-full px-3 py-2 text-sm border border-gray-200 dark:border-white/10 rounded-xl bg-gray-50 dark:bg-black/20 focus:outline-none focus:ring-2 focus:ring-blue-500/50 transition-all placeholder:text-gray-400"
                                        value={editingSnippet.label || ''}
                                        onChange={(e) => setEditingSnippet({ ...editingSnippet, label: e.target.value })}
                                        placeholder="例如：解释代码"
                                        autoFocus
                                    />
                                </div>
                                <div>
                                    <label className="block text-xs font-semibold text-gray-500 dark:text-gray-400 mb-1.5">提示词内容</label>
                                    <textarea
                                        className="w-full px-3 py-2 text-sm border border-gray-200 dark:border-white/10 rounded-xl bg-gray-50 dark:bg-black/20 focus:outline-none focus:ring-2 focus:ring-blue-500/50 transition-all min-h-[160px] resize-none leading-relaxed placeholder:text-gray-400"
                                        value={editingSnippet.content || ''}
                                        onChange={(e) => setEditingSnippet({ ...editingSnippet, content: e.target.value })}
                                        placeholder="输入详细的提示词内容..."
                                    />
                                </div>
                                <div className="pt-2">
                                    <button
                                        onClick={handleSaveEdit}
                                        disabled={!editingSnippet.label || !editingSnippet.content}
                                        className="w-full py-2.5 bg-blue-600 hover:bg-blue-700 disabled:opacity-50 disabled:cursor-not-allowed text-white text-sm font-semibold rounded-xl transition-all shadow-lg shadow-blue-500/20 active:scale-[0.98]"
                                    >
                                        保存
                                    </button>
                                </div>
                            </div>
                        )}
                    </div>
                </div>
            )}
        </div>
    );
}
