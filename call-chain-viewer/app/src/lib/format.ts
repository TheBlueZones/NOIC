/** 从 fullMethod 中提取简化的参数列表 */
export function extractParams(fullMethod: string): string {
  const match = fullMethod.match(/\(([^)]*)\)/);
  if (!match) return '()';

  const params = match[1];
  if (!params) return '()';

  const simplified = params
    .split(',')
    .map(p => p.trim().split('.').pop())
    .join(', ');

  return `(${simplified})`;
}
