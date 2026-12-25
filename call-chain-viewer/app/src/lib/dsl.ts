// YAML DSL 生成器

import yaml from 'js-yaml';
import type { CallChainDoc } from '@/types/dsl';

/** 将调用链文档转换为 YAML 字符串 */
export function toYaml(doc: CallChainDoc): string {
  return yaml.dump(doc, {
    indent: 2,
    lineWidth: 120,
    noRefs: true,
    sortKeys: false,
  });
}

/** 验证调用链文档结构 */
export function validateChainDoc(doc: unknown): doc is CallChainDoc {
  if (!doc || typeof doc !== 'object') return false;

  const d = doc as Record<string, unknown>;
  if (typeof d.version !== 'string') return false;
  if (!d.entry || typeof d.entry !== 'object') return false;
  if (!Array.isArray(d.chain)) return false;

  const entry = d.entry as Record<string, unknown>;
  if (typeof entry.type !== 'string') return false;
  if (typeof entry.path !== 'string') return false;
  if (typeof entry.handler !== 'string') return false;
  if (typeof entry.file !== 'string') return false;

  return true;
}
