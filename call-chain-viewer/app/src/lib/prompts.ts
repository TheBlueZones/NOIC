import { getPreference, setPreference } from './jacg-db';

export interface Snippet {
  id: string;
  label: string;
  content: string;
}

export interface PromptData {
  systemPrompt: string;
  snippets?: Snippet[];
}

function parseJsonValue<T>(value: string | null, fallback: T): T {
  if (!value) return fallback;
  try {
    return JSON.parse(value) as T;
  } catch {
    return fallback;
  }
}

function normalizeSnippets(value: unknown): Snippet[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter(item =>
      item &&
      typeof item === 'object' &&
      typeof (item as Snippet).id === 'string' &&
      typeof (item as Snippet).label === 'string' &&
      typeof (item as Snippet).content === 'string'
    )
    .map(item => item as Snippet);
}

export async function getPromptData(): Promise<PromptData> {
  const systemPrompt = getPreference('app.prompt.system') ?? getPreference('app.prompt.defaultSystem') ?? '';
  const rawSnippets = getPreference('app.prompt.snippets') ?? getPreference('app.prompt.defaultSnippets');
  return {
    systemPrompt,
    snippets: normalizeSnippets(parseJsonValue<unknown>(rawSnippets, [])),
  };
}

export async function setPromptData(data: PromptData): Promise<PromptData> {
  const next: PromptData = {
    systemPrompt: data.systemPrompt || '',
    snippets: normalizeSnippets(data.snippets || []),
  };
  setPreference('app.prompt.system', next.systemPrompt);
  setPreference('app.prompt.snippets', JSON.stringify(next.snippets || []));
  return next;
}

export async function resetPromptData(): Promise<PromptData> {
  const defaultData: PromptData = {
    systemPrompt: getPreference('app.prompt.defaultSystem') ?? '',
    snippets: normalizeSnippets(parseJsonValue<unknown>(getPreference('app.prompt.defaultSnippets'), [])),
  };
  return setPromptData(defaultData);
}

async function getPrompt(): Promise<string> {
  const data = await getPromptData();
  return data.systemPrompt;
}

export async function buildSummaryPrompt(yamlContent: string): Promise<string> {
  const template = await getPrompt();
  if (!template.trim()) return yamlContent;
  if (template.includes('${yamlContent}')) {
    return template.replaceAll('${yamlContent}', yamlContent);
  }
  return `${template}\n\n${yamlContent}`;
}
