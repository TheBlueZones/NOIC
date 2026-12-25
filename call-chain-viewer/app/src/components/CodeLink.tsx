// IDE 跳转链接工具 - 支持 VS Code、Cursor、IntelliJ IDEA

'use client';

/** 支持的 IDE 类型 */
export type IDEType = 'vscode' | 'cursor' | 'idea';

const IDE_PREF_KEY = 'ui.ide';

function isIDEType(value: unknown): value is IDEType {
  return typeof value === 'string' && ['vscode', 'cursor', 'idea'].includes(value);
}

/** 获取当前配置的 IDE */
export function getConfiguredIDE(): IDEType {
  return 'cursor';
}

/** 从数据库偏好读取当前 IDE */
export async function loadConfiguredIDE(): Promise<IDEType> {
  if (typeof window === 'undefined') return getConfiguredIDE();
  try {
    const res = await fetch(`/api/preferences?key=${encodeURIComponent(IDE_PREF_KEY)}`);
    const data = await res.json();
    return isIDEType(data.value) ? data.value : getConfiguredIDE();
  } catch {
    return getConfiguredIDE();
  }
}

/** 保存当前 IDE 到数据库偏好 */
export async function saveConfiguredIDE(ide: IDEType): Promise<void> {
  if (typeof window === 'undefined') return;
  await fetch('/api/preferences', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ key: IDE_PREF_KEY, value: ide }),
  });
}

/** 根据文件路径生成 IDE 跳转 URL */
export function generateIDEUrlFromFile(
  filePath: string,
  ide: IDEType,
  line?: number
): string | null {
  if (!filePath) return null;

  // 处理带行号的文件路径格式: path/to/file.java:123 或 path/to/file.java:123-456
  let actualPath = filePath;
  let actualLine = line;

  const match = filePath.match(/^(.+?):(\d+)(?:-\d+)?$/);
  if (match) {
    actualPath = match[1];
    actualLine = parseInt(match[2], 10);
  }

  const finalLine = actualLine || 1;

  // 绝对路径：直接用 file:// 协议打开
  if (actualPath.startsWith('/')) {
    switch (ide) {
      case 'vscode':
        return `vscode://file${actualPath}:${finalLine}`;
      case 'cursor':
        return `cursor://file${actualPath}:${finalLine}`;
      case 'idea':
        return `idea://open?file=${encodeURIComponent(actualPath)}&line=${finalLine}`;
      default:
        return null;
    }
  }

  // 非绝对路径（如 SimpleClassName.java:行号）：用 IDEA 按类名打开，VS Code/Cursor 用 workspace search
  const fileName = actualPath.split('/').pop() || actualPath;

  switch (ide) {
    case 'idea':
      // IDEA 支持按文件名搜索打开
      return `idea://open?file=${encodeURIComponent(fileName)}&line=${finalLine}`;
    case 'vscode':
      return `vscode://search?query=${encodeURIComponent(fileName)}`;
    case 'cursor':
      return `cursor://search?query=${encodeURIComponent(fileName)}`;
    default:
      return null;
  }
}
