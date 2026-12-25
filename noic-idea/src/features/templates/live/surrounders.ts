/**
 * Language surrounders for Surround With (⌥⌘T): the fixed `if` / `while` /
 * `try` … wrappers IDEA lists above the `$SELECTION$` live templates. Bodies
 * use the live template syntax. Statement surrounders wrap whole lines;
 * expression surrounders wrap a selection within a line.
 */
import type { LiveTemplate, TemplateVariable } from "./model";

export interface Surrounder {
  id: string;
  description: string;
  body: string;
  variables?: TemplateVariable[];
  kind: "statement" | "expression";
}

type Def = Omit<Surrounder, "id" | "kind"> & { kind?: Surrounder["kind"] };

const v = (name: string, defaultValue?: string): TemplateVariable => ({ name, defaultValue });

function set(key: string, defs: Def[]): Surrounder[] {
  return defs.map((d, i) => ({ ...d, kind: d.kind ?? "statement", id: `${key}.${i}` }));
}

const braceBlock = (head: string) => `${head} {\n\t$SELECTION$\n}$END$`;
const region = (comment: string): Def => ({
  description: `${comment}region...${comment}endregion Comments`,
  body: `${comment}region $DESC$\n$SELECTION$\n${comment}endregion$END$`,
  variables: [v("DESC", '"Description"')],
});
const parens: Def = { description: "(expr)", body: "($SELECTION$)$END$", kind: "expression" };
const notParens: Def = { description: "!(expr)", body: "!($SELECTION$)$END$", kind: "expression" };

const java = set("java", [
  { description: "if", body: braceBlock("if ($COND$)") },
  { description: "if / else", body: "if ($COND$) {\n\t$SELECTION$\n} else {\n\t$END$\n}" },
  { description: "while", body: braceBlock("while ($COND$)") },
  { description: "do / while", body: "do {\n\t$SELECTION$\n} while ($COND$);$END$" },
  { description: "for", body: braceBlock("for ($INIT$; $COND$; $UPDATE$)") },
  {
    description: "try / catch",
    body: "try {\n\t$SELECTION$\n} catch ($EXC$ e) {\n\t$END$\n}",
    variables: [v("EXC", '"Exception"')],
  },
  { description: "try / finally", body: "try {\n\t$SELECTION$\n} finally {\n\t$END$\n}" },
  {
    description: "try / catch / finally",
    body: "try {\n\t$SELECTION$\n} catch ($EXC$ e) {\n\t$END$\n} finally {\n}",
    variables: [v("EXC", '"Exception"')],
  },
  { description: "synchronized", body: braceBlock("synchronized ($LOCK$)"), variables: [v("LOCK", '"this"')] },
  {
    description: "Runnable",
    body: "Runnable $NAME$ = new Runnable() {\n\tpublic void run() {\n\t\t$SELECTION$\n\t}\n};$END$",
    variables: [v("NAME", '"runnable"')],
  },
  { description: "{ }", body: "{\n\t$SELECTION$\n}$END$" },
  region("//"),
  parens,
  { description: "((Type)expr)", body: "(($TYPE$) $SELECTION$)$END$", kind: "expression" },
  notParens,
]);

const BY_LANGUAGE: Record<string, readonly Surrounder[]> = {
  java,
};

export interface SurroundSelection {
  /** The text covers whole lines (or is the statement / line at a caret). */
  lines: boolean;
  /** The text is a non-empty part of a single line. */
  inline: boolean;
}

export function surroundersFor(language: string, sel: SurroundSelection): Surrounder[] {
  const all = BY_LANGUAGE[language] ?? [];
  const statements = sel.lines || !sel.inline ? all.filter((s) => s.kind === "statement") : [];
  const expressions = sel.inline ? all.filter((s) => s.kind === "expression") : [];
  return [...statements, ...expressions];
}

/** One entry of the Surround With popup. */
export interface SurroundEntry {
  kind: "surrounder" | "template";
  id: string;
  mnemonic: string | null;
  /** For templates: the abbreviation character the mnemonic underlines. */
  mnemonicIndex: number | null;
}

/**
 * IDEA's mnemonics: surrounders get 1–9, 0, then A–Z in order; each template
 * the first character of its abbreviation not taken yet (none if all are).
 */
export function surroundEntries(
  surrounders: readonly Surrounder[],
  templates: readonly LiveTemplate[],
): SurroundEntry[] {
  const used = new Set<string>();
  const out: SurroundEntry[] = surrounders.map((s, i) => {
    const mnemonic = i < 9 ? String(i + 1) : i === 9 ? "0" : String.fromCharCode(65 + i - 10);
    used.add(mnemonic.toUpperCase());
    return { kind: "surrounder", id: s.id, mnemonic, mnemonicIndex: null };
  });
  for (const t of templates) {
    let index: number | null = null;
    for (let i = 0; i < t.abbrev.length; i++) {
      const c = t.abbrev[i]!.toUpperCase();
      if (!used.has(c)) {
        used.add(c);
        index = i;
        break;
      }
    }
    out.push({ kind: "template", id: t.id, mnemonic: index === null ? null : t.abbrev[index]!, mnemonicIndex: index });
  }
  return out;
}
