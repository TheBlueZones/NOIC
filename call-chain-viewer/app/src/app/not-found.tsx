import Link from 'next/link';

export default function NotFound() {
  return (
    <div
      className="min-h-screen flex items-center justify-center animate-fade-in"
      style={{ background: 'var(--background)' }}
    >
      <div className="text-center max-w-md px-6">
        <div className="w-16 h-16 mx-auto mb-6 rounded-2xl bg-gradient-to-br from-blue-500/20 to-purple-500/20 flex items-center justify-center">
          <svg className="w-8 h-8" style={{ color: 'var(--accent)' }} fill="none" viewBox="0 0 24 24" strokeWidth={1.5} stroke="currentColor">
            <path strokeLinecap="round" strokeLinejoin="round" d="m21 21-5.197-5.197m0 0A7.5 7.5 0 1 0 5.196 5.196a7.5 7.5 0 0 0 10.607 10.607Z" />
          </svg>
        </div>
        <h2 className="text-xl font-semibold mb-2" style={{ color: 'var(--foreground)' }}>
          页面不存在
        </h2>
        <p className="text-sm mb-6" style={{ color: 'var(--muted)' }}>
          你访问的页面可能已被移除或地址有误
        </p>
        <Link
          href="/"
          className="inline-block px-4 py-2 rounded-lg text-sm font-medium text-white transition-colors not-found-link"
          style={{ background: 'var(--accent)' }}
        >
          返回首页
        </Link>
      </div>
    </div>
  );
}
