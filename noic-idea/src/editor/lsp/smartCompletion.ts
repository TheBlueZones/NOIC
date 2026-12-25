/**
 * Smart Type completion (⌃⇧Space) for Python and Java: the lookup keeps the items whose type
 * fits the caret's expected type. Python candidates are resolved from basedpyright's documentation;
 * Java candidates use the Lezer Java syntax tree for expected types and read types directly from
 * LSP completion items (java-analyzer / jdtls) with lazy resolve fallback.
 */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";
import type { SyntaxNode } from "@lezer/common";
import type { CompletionItem, Markup, SignatureHelp } from "@/platform/ipc";

export const SMART_TYPE_LANGUAGES = new Set(["python", "java"]);

/** At most this many unresolved candidates are resolved per lookup, this many at a time. */
const MAX_RESOLVED = 150;
const RESOLVE_CONCURRENCY = 8;

const TYPING_ALIASES: Record<string, string> = {
  List: "list",
  Dict: "dict",
  Set: "set",
  FrozenSet: "frozenset",
  Tuple: "tuple",
  Type: "type",
};

const JAVA_PRIMITIVES = new Set(["boolean", "byte", "short", "char", "int", "long", "float", "double", "void"]);

const JAVA_BOXING: Record<string, string> = {
  boolean: "Boolean",
  Boolean: "boolean",
  byte: "Byte",
  Byte: "byte",
  short: "Short",
  Short: "short",
  char: "Character",
  Character: "char",
  int: "Integer",
  Integer: "int",
  long: "Long",
  Long: "long",
  float: "Float",
  Float: "float",
  double: "Double",
  Double: "double",
};

/** Java JLS §5.1.2 primitive widening conversions. */
const JAVA_WIDENING: Record<string, readonly string[]> = {
  byte: ["short", "int", "long", "float", "double"],
  short: ["int", "long", "float", "double"],
  char: ["int", "long", "float", "double"],
  int: ["long", "float", "double"],
  long: ["float", "double"],
  float: ["double"],
};

/** Common JDK standard-library supertypes so collection/exception/value types match out of the box. */
const JAVA_STD_BASES: Record<string, readonly string[]> = {
  ArrayList: ["AbstractList", "List", "RandomAccess"],
  LinkedList: ["AbstractSequentialList", "List", "Deque"],
  CopyOnWriteArrayList: ["List"],
  AbstractList: ["AbstractCollection", "List"],
  List: ["Collection"],
  HashSet: ["AbstractSet", "Set"],
  LinkedHashSet: ["HashSet", "Set"],
  TreeSet: ["NavigableSet", "SortedSet", "Set"],
  EnumSet: ["AbstractSet", "Set"],
  NavigableSet: ["SortedSet"],
  SortedSet: ["Set"],
  Set: ["Collection"],
  ArrayDeque: ["Deque"],
  PriorityQueue: ["Queue"],
  Deque: ["Queue"],
  Queue: ["Collection"],
  Collection: ["Iterable"],
  HashMap: ["AbstractMap", "Map"],
  LinkedHashMap: ["HashMap", "Map"],
  TreeMap: ["NavigableMap", "SortedMap", "Map"],
  ConcurrentHashMap: ["ConcurrentMap", "Map"],
  EnumMap: ["AbstractMap", "Map"],
  ConcurrentMap: ["Map"],
  NavigableMap: ["SortedMap"],
  SortedMap: ["Map"],
  String: ["CharSequence", "Comparable"],
  StringBuilder: ["CharSequence"],
  StringBuffer: ["CharSequence"],
  Byte: ["Number"],
  Short: ["Number"],
  Integer: ["Number"],
  Long: ["Number"],
  Float: ["Number"],
  Double: ["Number"],
  BigDecimal: ["Number"],
  BigInteger: ["Number"],
  AtomicInteger: ["Number"],
  AtomicLong: ["Number"],
  RuntimeException: ["Exception"],
  IllegalArgumentException: ["RuntimeException"],
  IllegalStateException: ["RuntimeException"],
  NullPointerException: ["RuntimeException"],
  UnsupportedOperationException: ["RuntimeException"],
  IndexOutOfBoundsException: ["RuntimeException"],
  IOException: ["Exception"],
  Exception: ["Throwable"],
  Error: ["Throwable"],
  AssertionError: ["Error"],
};

function splitTopLevel(text: string, sep: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === "[" || ch === "(" || ch === "<") depth++;
    else if (ch === "]" || ch === ")" || ch === ">") depth = Math.max(0, depth - 1);
    else if (ch === sep && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((p) => p.trim()).filter(Boolean);
}

/** Strips leading Java annotations (`@NotNull`, `@Size(min = 1)`) and modifiers like `final`. */
function stripJavaTypePrefixes(raw: string): string {
  let s = raw.trim();
  while (s.length) {
    if (s.startsWith("@")) {
      const m = /^@[\w$.]+/.exec(s);
      if (!m) break;
      let i = m[0].length;
      if (s[i] === "(") {
        let depth = 1;
        i++;
        while (i < s.length && depth > 0) {
          if (s[i] === "(") depth++;
          else if (s[i] === ")") depth--;
          i++;
        }
      }
      s = s.slice(i).trimStart();
      continue;
    }
    const mod = /^(?:public|protected|private|static|final|volatile|transient|abstract|synchronized|native|strictfp|default|sealed|non-sealed)\b/.exec(
      s,
    );
    if (mod) {
      s = s.slice(mod[0].length).trimStart();
      continue;
    }
    break;
  }
  return s;
}

/** Splits a generic type `Base<Arg1, Arg2>` (Java) into `{ base, args, suffix }` or null. */
function splitJavaGeneric(type: string): { base: string; args: string | null; dims: string } | null {
  const cleaned = stripJavaTypePrefixes(type);
  const dimMatch = /((?:\s*\[\s*\])+)$/.exec(cleaned);
  const dims = dimMatch ? dimMatch[1]!.replace(/\s+/g, "") : "";
  const body = dimMatch ? cleaned.slice(0, dimMatch.index).trim() : cleaned;
  const lt = body.indexOf("<");
  if (lt < 0) {
    const m = /^([A-Za-z_$][\w$.]*)$/.exec(body);
    return m ? { base: m[1]!, args: null, dims } : null;
  }
  const gt = body.lastIndexOf(">");
  if (gt !== body.length - 1) return null;
  const head = body.slice(0, lt).trim();
  if (!/^[A-Za-z_$][\w$.]*$/.test(head)) return null;
  return { base: head, args: body.slice(lt + 1, gt).trim(), dims };
}

function canonicalJavaMember(type: string): string {
  const s = stripJavaTypePrefixes(type);
  const wildcard = /^\?\s*(?:(extends|super)\s+([\s\S]+))?$/.exec(s);
  if (wildcard) {
    if (!wildcard[1]) return "?";
    return `? ${wildcard[1]} ${canonicalJavaMember(wildcard[2]!)}`;
  }
  const parsed = splitJavaGeneric(s);
  if (!parsed) return s.replace(/\s+/g, " ").trim();
  const base = parsed.base.slice(parsed.base.lastIndexOf(".") + 1);
  if (parsed.args === null) return `${base}${parsed.dims}`;
  if (!parsed.args) return `${base}<>${parsed.dims}`;
  const args = splitTopLevel(parsed.args, ",").map(canonicalJavaMember).join(", ");
  return `${base}<${args}>${parsed.dims}`;
}

/** One non-union type, canonical: no module prefix, `typing` aliases lowered, arguments canonical. */
function canonicalMember(type: string, language = "python"): string {
  if (language === "java") return canonicalJavaMember(type);
  const m = /^([A-Za-z_][\w.]*)\s*(?:\[([\s\S]*)\])?$/.exec(type);
  if (!m) return type.replace(/\s+/g, "");
  const base = m[1]!.slice(m[1]!.lastIndexOf(".") + 1);
  const name = Object.hasOwn(TYPING_ALIASES, base) ? TYPING_ALIASES[base]! : base;
  return m[2] === undefined ? name : `${name}[${splitTopLevel(m[2], ",").map((t) => canonicalType(t, language)).join(", ")}]`;
}

/** The union members of a type, each canonical: `Optional[a.B]` → `B`, `None`; Java `String...` → `String`, `String[]`. */
export function typeParts(type: string, language = "python"): string[] {
  const text = type.trim().replace(/^["']|["']$/g, "");
  if (!text) return [];
  if (language === "java") {
    const cleaned = stripJavaTypePrefixes(text);
    if (cleaned.endsWith("...")) {
      const elem = canonicalJavaMember(cleaned.slice(0, -3).trim());
      return elem ? [elem, `${elem}[]`] : [];
    }
    const members = splitTopLevel(cleaned, "|");
    if (members.length > 1) return [...new Set(members.flatMap((m) => typeParts(m, "java")))];
    const member = canonicalJavaMember(cleaned);
    return member ? [member] : [];
  }
  const members = splitTopLevel(text, "|");
  if (members.length > 1) return [...new Set(members.flatMap((m) => typeParts(m, language)))];
  const optional = /^(?:typing\.)?Optional\s*\[([\s\S]*)\]$/.exec(text);
  if (optional) return [...new Set([...typeParts(optional[1]!, language), "None"])];
  const union = /^(?:typing\.)?Union\s*\[([\s\S]*)\]$/.exec(text);
  if (union) return [...new Set(splitTopLevel(union[1]!, ",").flatMap((m) => typeParts(m, language)))];
  return [canonicalMember(text, language)];
}

/** A type written canonically: `List[Optional[int]]` and `list[int | None]` read the same. */
function canonicalType(type: string, language = "python"): string {
  return typeParts(type, language).sort().join(" | ");
}

/** Numeric promotion (PEP 484): `float` accepts `int`, `complex` accepts both; `bool` is an `int`. */
const PROMOTED: Record<string, readonly string[]> = {
  bool: ["int", "float", "complex"],
  int: ["float", "complex"],
  float: ["complex"],
};

function javaBasesWithStd(bases: (name: string) => readonly string[]): (name: string) => readonly string[] {
  return (name: string) => {
    const custom = bases(name);
    const std = Object.hasOwn(JAVA_STD_BASES, name) ? JAVA_STD_BASES[name]! : [];
    return custom.length && std.length ? [...custom, ...std] : custom.length ? custom : std;
  };
}

function javaArgFits(actualArg: string, expectedArg: string, bases: (name: string) => readonly string[]): "yes" | "maybe" | "no" {
  if (actualArg === expectedArg || expectedArg === "?") return "yes";
  const ext = /^\?\s+extends\s+([\s\S]+)$/.exec(expectedArg);
  if (ext) return javaSingleFit(actualArg, ext[1]!, bases);
  const sup = /^\?\s+super\s+([\s\S]+)$/.exec(expectedArg);
  if (sup) {
    const bound = sup[1]!;
    if (actualArg === bound || actualArg === "Object") return "yes";
    return javaSingleFit(bound, actualArg, bases);
  }
  if (actualArg === "?") return "maybe";
  return "no";
}

function javaSingleFit(actual: string, expected: string, bases: (name: string) => readonly string[]): "yes" | "maybe" | "no" {
  if (actual === "void" || expected === "void") return "no";
  if (actual === expected) return "yes";
  if (expected === "Object") return "yes";
  if (Object.hasOwn(JAVA_BOXING, actual) && JAVA_BOXING[actual] === expected) return "yes";
  if (Object.hasOwn(JAVA_WIDENING, actual) && JAVA_WIDENING[actual]!.includes(expected)) return "yes";

  const a = splitJavaGeneric(actual);
  const e = splitJavaGeneric(expected);
  if (!a || !e) return "no";

  // Array covariance for reference types (`Sub[]` -> `Super[]`).
  if (a.dims !== e.dims) return "no";
  if (a.dims) {
    if (JAVA_PRIMITIVES.has(a.base) || JAVA_PRIMITIVES.has(e.base)) return "no";
    const elemA = actual.slice(0, actual.length - a.dims.length);
    const elemE = expected.slice(0, expected.length - e.dims.length);
    return javaSingleFit(elemA, elemE, bases);
  }

  const sameOrSub = a.base === e.base || ancestors(a.base, bases).includes(e.base);
  if (!sameOrSub) return "no";
  if (e.args === null || e.args === "") return "yes";
  if (a.args === null || a.args === "") return "maybe";

  const aArgs = splitTopLevel(a.args, ",");
  const eArgs = splitTopLevel(e.args, ",");
  // A subtype can fix or reorder type parameters (e.g. `class Products extends ArrayList<Product>`).
  if (a.base !== e.base && aArgs.length !== eArgs.length) return "maybe";
  if (aArgs.length !== eArgs.length) return "no";
  let maybe = false;
  for (let i = 0; i < aArgs.length; i++) {
    const fit = javaArgFits(aArgs[i]!, eArgs[i]!, bases);
    if (fit === "no") return "no";
    if (fit === "maybe") maybe = true;
  }
  return maybe ? "maybe" : "yes";
}

/** How a value of type `actual` fits the expected members: yes, maybe (`Any`, unknown arguments), no. */
export function typeFit(
  actual: string,
  expected: readonly string[],
  bases: (name: string) => readonly string[] = () => [],
  language = "python",
): "yes" | "maybe" | "no" {
  const parts = typeParts(actual, language);
  if (!parts.length) return "no";
  if (language === "java") {
    const allBases = javaBasesWithStd(bases);
    let maybe = false;
    for (const part of parts) {
      let best: "yes" | "maybe" | "no" = "no";
      for (const exp of expected) {
        const f = javaSingleFit(part, exp, allBases);
        if (f === "yes") {
          best = "yes";
          break;
        }
        if (f === "maybe") best = "maybe";
      }
      if (best === "no") return "no";
      if (best === "maybe") maybe = true;
    }
    return maybe ? "maybe" : "yes";
  }
  let maybe = false;
  for (const part of parts) {
    if (expected.includes(part)) continue;
    const name = part.replace(/\[[\s\S]*$/, "");
    if (Object.hasOwn(PROMOTED, part) && PROMOTED[part]?.some((p) => expected.includes(p))) continue;
    if (ancestors(name, bases).some((a) => expected.includes(a))) continue;
    // `Any`, or a generic whose arguments the server could not infer (`list[Unknown]`).
    const unknownArgs =
      part !== name && /\b(?:Unknown|Any)\b/.test(part) && expected.some((e) => e.startsWith(`${name}[`) || e === name);
    if (part === "Any" || unknownArgs) {
      maybe = true;
      continue;
    }
    return "no";
  }
  return maybe ? "maybe" : "yes";
}

/** The base class names of `name`, transitively (by name: the project's classes). */
function ancestors(name: string, bases: (name: string) => readonly string[]): string[] {
  const seen = new Set<string>();
  const todo = [...bases(name)];
  while (todo.length) {
    const next = todo.pop()!;
    if (seen.has(next)) continue;
    seen.add(next);
    todo.push(...bases(next));
  }
  return [...seen];
}

/** Extracts the Java type from a parameter label (`@NotNull final List<Product> items` → `List<Product>`). */
export function javaParameterType(label: string): string | null {
  const s = stripJavaTypePrefixes(label);
  if (!s) return null;
  let depth = 0;
  let lastSpace = -1;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (ch === "<" || ch === "(" || ch === "[") depth++;
    else if (ch === ">" || ch === ")" || ch === "]") depth = Math.max(0, depth - 1);
    else if (depth === 0 && /\s/.test(ch!)) lastSpace = i;
  }
  if (lastSpace < 0) return s;
  const tail = s.slice(lastSpace + 1).trim();
  const tailMatch = /^([A-Za-z_$][\w$]*)((?:\s*\[\s*\])*)$/.exec(tail);
  if (!tailMatch) return s;
  const head = s.slice(0, lastSpace).trim();
  if (!head) return null;
  return `${head}${tailMatch[2]!.replace(/\s+/g, "")}`;
}

/** The annotation of a parameter label (`p: Priority = ...` → `Priority`), or null. */
export function parameterAnnotation(label: string, language = "python"): string | null {
  if (language === "java") return javaParameterType(label);
  const colon = label.indexOf(":");
  if (colon < 0 || label.trimStart().startsWith("*")) return null;
  const type = splitTopLevel(label.slice(colon + 1), "=")[0]?.trim();
  return type || null;
}

/** The caret's expected type from the signature help: the active parameter's annotation. */
export function expectedFromSignature(help: SignatureHelp | null, language = "python"): string | null {
  const sig = help?.signatures[help.activeSignature] ?? help?.signatures[0];
  if (!sig) return null;
  const active = help!.activeParameter;
  const range =
    sig.parameters[active] ??
    (language === "java" && sig.parameters.length
      ? (() => {
          const last = sig.parameters[sig.parameters.length - 1]!;
          return sig.label.slice(last[0], last[1]).includes("...") ? last : undefined;
        })()
      : undefined);
  return range ? parameterAnnotation(sig.label.slice(range[0], range[1]), language) : null;
}

const NOT_A_TARGET = new Set([
  "else",
  "try",
  "finally",
  "lambda",
  "if",
  "elif",
  "while",
  "for",
  "with",
  "except",
  "match",
  "case",
]);

const JAVA_TYPE_NODES = new Set(["PrimitiveType", "TypeName", "ScopedTypeName", "GenericType", "ArrayType"]);
const JAVA_NON_CODE_NODES = new Set(["LineComment", "BlockComment", "StringLiteral", "CharacterLiteral", "TextBlock"]);
const JAVA_RETURN_BOUNDARIES = new Set([
  "LambdaExpression",
  "ConstructorDeclaration",
  "ClassDeclaration",
  "InterfaceDeclaration",
  "EnumDeclaration",
  "RecordDeclaration",
  "AnnotationTypeDeclaration",
]);

function extractJavaDeclaredType(state: EditorState, decl: SyntaxNode): string | null {
  for (let child = decl.firstChild; child; child = child.nextSibling) {
    if (child.name === "var" || child.name === "void") return null;
    if (JAVA_TYPE_NODES.has(child.name)) {
      const raw = stripJavaTypePrefixes(state.sliceDoc(child.from, child.to));
      return raw || null;
    }
  }
  return null;
}

function declaratorExtraDims(state: EditorState, declarator: SyntaxNode): string {
  let dims = "";
  for (let child = declarator.firstChild; child; child = child.nextSibling) {
    if (child.name === "AssignOp") break;
    if (child.name === "Dimension") dims += state.sliceDoc(child.from, child.to).replace(/\s+/g, "");
  }
  return dims;
}

function findJavaTypeInDecl(state: EditorState, decl: SyntaxNode, name: string): string | null {
  const baseType = extractJavaDeclaredType(state, decl);
  if (!baseType) return null;
  for (let child = decl.firstChild; child; child = child.nextSibling) {
    if (child.name === "VariableDeclarator") {
      const def = child.getChild("Definition");
      if (def && state.sliceDoc(def.from, def.to) === name) return `${baseType}${declaratorExtraDims(state, child)}`;
    } else if (child.name === "Definition" && state.sliceDoc(child.from, child.to) === name) {
      return baseType;
    }
  }
  return null;
}

/** Resolves a local variable, parameter, record component or field type in Java AST scope. */
function resolveJavaSymbolType(state: EditorState, origin: SyntaxNode, from: number, name: string, fieldOnly: boolean): string | null {
  for (let scope: SyntaxNode | null = origin; scope; scope = scope.parent) {
    if (!fieldOnly && scope.name === "Block") {
      for (let child = scope.firstChild; child; child = child.nextSibling) {
        if (child.from >= from) break;
        if (child.name === "LocalVariableDeclaration") {
          const found = findJavaTypeInDecl(state, child, name);
          if (found) return found;
        }
      }
    } else if (!fieldOnly && scope.name === "TryWithResourcesStatement") {
      const spec = scope.getChild("ResourceSpecification");
      for (let res = spec?.firstChild ?? null; res; res = res.nextSibling) {
        if (res.name === "Resource" && res.from < from) {
          const found = findJavaTypeInDecl(state, res, name);
          if (found) return found;
        }
      }
    } else if (!fieldOnly && scope.name === "EnhancedForStatement") {
      const def = scope.getChild("Definition");
      if (def && def.to <= from && state.sliceDoc(def.from, def.to) === name) {
        const found = extractJavaDeclaredType(state, scope);
        if (found) return found;
      }
    } else if (!fieldOnly && (scope.name === "MethodDeclaration" || scope.name === "ConstructorDeclaration")) {
      const params = scope.getChild("FormalParameters");
      for (let param = params?.firstChild ?? null; param; param = param.nextSibling) {
        if (param.name === "FormalParameter" || param.name === "SpreadParameter") {
          const def = param.getChild("Definition");
          if (def && state.sliceDoc(def.from, def.to) === name) {
            const base = extractJavaDeclaredType(state, param);
            if (base) return param.name === "SpreadParameter" ? `${base}[]` : base;
          }
        }
      }
    } else if (scope.name === "ClassBody" || scope.name === "RecordBody" || scope.name === "EnumBody") {
      for (let child = scope.firstChild; child; child = child.nextSibling) {
        if (child.name === "FieldDeclaration") {
          const found = findJavaTypeInDecl(state, child, name);
          if (found) return found;
        }
      }
    } else if (scope.name === "RecordDeclaration") {
      const header = scope.getChild("RecordHeader");
      for (let comp = header?.firstChild ?? null; comp; comp = comp.nextSibling) {
        if (comp.name === "RecordComponent") {
          const found = findJavaTypeInDecl(state, comp, name);
          if (found) return found;
        }
      }
    }
  }
  return null;
}

function enclosingJavaMethodReturnType(state: EditorState, returnStmt: SyntaxNode): string | null {
  for (let node = returnStmt.parent; node; node = node.parent) {
    if (JAVA_RETURN_BOUNDARIES.has(node.name)) return null;
    if (node.name === "ObjectCreationExpression" && node.getChild("ClassBody")) return null;
    if (node.name === "MethodDeclaration") return extractJavaDeclaredType(state, node);
  }
  return null;
}

function insideUnclosedOrStrict(state: EditorState, node: SyntaxNode, from: number, closeChar: string): boolean {
  if (from <= node.from) return false;
  if (from < node.to) return true;
  return state.sliceDoc(node.to - 1, node.to) !== closeChar;
}

function javaExpectedFromText(state: EditorState, from: number): string | null {
  const tree = ensureSyntaxTree(state, from, 50) ?? syntaxTree(state);
  const left = tree.resolveInner(from, -1);
  if (JAVA_NON_CODE_NODES.has(left.name) && (from < left.to || left.name === "LineComment")) return null;
  const right = tree.resolveInner(from, 1);
  if (JAVA_NON_CODE_NODES.has(right.name) && from > right.from) return null;

  let arrayElementDepth = 0;
  const unwrapArray = (type: string | null): string | null => {
    let cur = type;
    for (let i = 0; i < arrayElementDepth && cur; i++) {
      if (!cur.endsWith("[]")) return null;
      cur = cur.slice(0, -2).trim();
    }
    return cur || null;
  };

  for (let node: SyntaxNode | null = left; node; node = node.parent) {
    switch (node.name) {
      case "ArgumentList":
        if (insideUnclosedOrStrict(state, node, from, ")")) return null;
        break;
      case "BinaryExpression": {
        const logic = node.getChild("LogicOp");
        if (logic && (state.sliceDoc(logic.from, logic.to) === "&&" || state.sliceDoc(logic.from, logic.to) === "||")) {
          return unwrapArray("boolean");
        }
        return null;
      }
      case "UnaryExpression": {
        const op = node.firstChild;
        if (op && state.sliceDoc(op.from, op.to) === "!") return unwrapArray("boolean");
        return null;
      }
      case "InstanceofExpression":
      case "CastExpression":
      case "SwitchLabel":
      case "TypeArguments":
      case "TypeParameters":
      case "Annotation":
      case "MarkerAnnotation":
      case "ClassBody":
      case "ConstructorDeclaration":
        return null;
      case "ArrayAccess": {
        const open = node.getChild("[");
        if (open && from >= open.to) {
          const close = node.getChild("]");
          if (!close || from <= close.from) return unwrapArray("int");
        }
        break;
      }
      case "FormalParameters": {
        // Empty `()` in an expression position (`Product p = (|);`) is parsed by Lezer as a LambdaExpression's FormalParameters.
        if (node.parent?.name === "LambdaExpression" && !node.parent.getChild("->") && from > node.from && from < node.to) {
          break;
        }
        return null;
      }
      case "LambdaExpression": {
        if (node.getChild("->")) return null;
        break;
      }
      case "TernaryExpression": {
        const q = node.getChild("LogicOp");
        if (q && state.sliceDoc(q.from, q.to) === "?" && from <= q.from) return unwrapArray("boolean");
        break;
      }
      case "ParenthesizedExpression": {
        const parent = node.parent;
        if (parent && (parent.name === "IfStatement" || parent.name === "WhileStatement" || parent.name === "DoStatement")) {
          if (from > node.from && from < node.to) return unwrapArray("boolean");
        }
        if (parent && (parent.name === "SwitchStatement" || parent.name === "SwitchExpression")) return null;
        break;
      }
      case "ArrayInitializer": {
        const open = node.getChild("{");
        if (open && from >= open.to) {
          arrayElementDepth++;
          if (node.parent?.name === "ArrayCreationExpression") {
            const elem = extractJavaDeclaredType(state, node.parent);
            if (elem) return unwrapArray(`${elem}[]`);
          }
        }
        break;
      }
      case "AssertStatement": {
        const kw = node.getChild("assert");
        const colon = node.getChild(":");
        if (kw && from > kw.to && (!colon || from <= colon.from)) return unwrapArray("boolean");
        return null;
      }
      case "ThrowStatement": {
        const kw = node.getChild("throw");
        if (kw && from > kw.to) return unwrapArray("Throwable");
        return null;
      }
      case "ReturnStatement": {
        const kw = node.getChild("return");
        if (!kw || from <= kw.to) return null;
        return unwrapArray(enclosingJavaMethodReturnType(state, node));
      }
      case "VariableDeclarator": {
        const eq = node.getChild("AssignOp");
        if (!eq || state.sliceDoc(eq.from, eq.to) !== "=" || from < eq.to) return null;
        const decl = node.parent;
        if (!decl || (decl.name !== "LocalVariableDeclaration" && decl.name !== "FieldDeclaration")) return null;
        const base = extractJavaDeclaredType(state, decl);
        if (!base) return null;
        return unwrapArray(`${base}${declaratorExtraDims(state, node)}`);
      }
      case "Resource": {
        const eq = node.getChild("AssignOp");
        if (!eq || state.sliceDoc(eq.from, eq.to) !== "=" || from < eq.to) return null;
        return unwrapArray(extractJavaDeclaredType(state, node));
      }
      case "AssignmentExpression": {
        const eq = node.getChild("AssignOp");
        if (!eq || state.sliceDoc(eq.from, eq.to) !== "=" || from < eq.to) return null;
        const lhs = node.firstChild;
        if (!lhs) return null;
        if (lhs.name === "Identifier") {
          const sym = state.sliceDoc(lhs.from, lhs.to);
          return unwrapArray(resolveJavaSymbolType(state, node, lhs.from, sym, false));
        }
        if (lhs.name === "FieldAccess" && lhs.firstChild?.name === "this") {
          const field = lhs.lastChild;
          if (field?.name === "Identifier") {
            const sym = state.sliceDoc(field.from, field.to);
            return unwrapArray(resolveJavaSymbolType(state, node, lhs.from, sym, true));
          }
        }
        return null;
      }
      default:
        break;
    }
  }
  return null;
}

/** Extracts local `class/interface/enum/record A extends B implements C` supertypes from a Java AST. */
export function javaLocalBases(state: EditorState): (name: string) => readonly string[] {
  const tree = ensureSyntaxTree(state, state.doc.length, 50) ?? syntaxTree(state);
  const map = new Map<string, string[]>();
  const addType = (target: string[], node: SyntaxNode | null) => {
    if (!node) return;
    if (JAVA_TYPE_NODES.has(node.name)) {
      const parsed = splitJavaGeneric(state.sliceDoc(node.from, node.to));
      if (parsed) target.push(parsed.base.slice(parsed.base.lastIndexOf(".") + 1));
      return;
    }
    for (let child = node.firstChild; child; child = child.nextSibling) addType(target, child);
  };
  tree.iterate({
    enter(ref) {
      const { name } = ref;
      if (
        name !== "ClassDeclaration" &&
        name !== "InterfaceDeclaration" &&
        name !== "EnumDeclaration" &&
        name !== "RecordDeclaration"
      )
        return;
      const node = ref.node;
      const def = node.getChild("Definition");
      if (!def) return;
      const cls = state.sliceDoc(def.from, def.to);
      const list = map.get(cls) ?? [];
      for (let child = node.firstChild; child; child = child.nextSibling) {
        if (child.name === "Superclass" || child.name === "SuperInterfaces" || child.name === "ExtendsInterfaces") {
          addType(list, child);
        }
      }
      if (list.length) map.set(cls, list);
    },
  });
  return (name) => map.get(name) ?? [];
}

/** The annotation for an assignment or return, including when a member name is being typed. */
export function expectedFromText(state: EditorState, from: number, language = "python"): string | null {
  if (language === "java") return javaExpectedFromText(state, from);
  const line = state.doc.lineAt(from);
  const before = line.text
    .slice(0, from - line.from)
    .replace(/(?:[A-Za-z_]\w*(?:\([^()]*\)|\[[^[\]]*\])*\s*\.\s*)+$/, "");
  // `[^=]`: the type holds no `=`, so `ok: bool = a <= |` is not an assignment to the caret.
  const assigned = /^\s*([A-Za-z_][\w.]*)\s*:\s*([^=]+?)\s*=\s*$/.exec(before);
  if (assigned) return NOT_A_TARGET.has(assigned[1]!) ? null : assigned[2]!;
  if (!/^\s*return\s+$/.test(before)) return null;

  const keyword = line.from + before.indexOf("return");
  const tree = ensureSyntaxTree(state, from, 10) ?? syntaxTree(state);
  const statement = tree.resolveInner(keyword + 1, 1).parent;
  if (statement?.name !== "ReturnStatement") return null;
  for (let node = statement.parent; node; node = node.parent) {
    if (node.name === "ClassDefinition") return null;
    if (node.name === "FunctionDefinition") {
      const annotation = node.getChild("TypeDef")?.firstChild;
      return annotation ? state.sliceDoc(annotation.from, annotation.to) : null;
    }
  }
  return null;
}

const JAVA_TYPE_KINDS = new Set(["class", "interface", "enum", "struct", "constructor"]);

function looksLikeJavaType(raw: string): boolean {
  const s = stripJavaTypePrefixes(raw);
  if (!s || s === "Auto-import" || s.includes("\n")) return false;
  if (JAVA_PRIMITIVES.has(s)) return true;
  if (/^[a-z][\w$]*(?:\.[a-z][\w$]*)+$/.test(s)) return false; // bare package name like `dev.noic.ledger`
  return Boolean(splitJavaGeneric(s));
}

function javaTypeFromText(raw: string): string | null {
  const s = raw.trim();
  if (!s) return null;
  // jdtls style: `Pricing.amount(Product, int) : int` or `coffee : Product`
  const colonIdx = s.lastIndexOf(" : ");
  if (colonIdx > 0) {
    const after = s.slice(colonIdx + 3).trim();
    if (looksLikeJavaType(after)) return after;
  }
  if (looksLikeJavaType(s)) return stripJavaTypePrefixes(s);
  // Signature style in code block or detail: `[modifiers] [<T>] ReturnType methodName(...)`
  const cleaned = stripJavaTypePrefixes(s).replace(/^<[^>]+>\s*/, "");
  const method = /^([\w$.<>?,\s[\]]+?)\s+[A-Za-z_$][\w$]*\s*\(/.exec(cleaned);
  if (method && looksLikeJavaType(method[1]!)) return method[1]!.trim();
  const field = /^([\w$.<>?,\s[\]]+?)\s+[A-Za-z_$][\w$]*(?:\s*=|;|$)/.exec(cleaned);
  if (field && looksLikeJavaType(field[1]!)) return field[1]!.trim();
  return null;
}

function javaTypeNameFromItem(item: CompletionItem): string | null {
  const name = item.label
    .replace(/\([\s\S]*$/, "")
    .replace(/<[\s\S]*$/, "")
    .trim();
  return /^[A-Za-z_$][\w$]*$/.test(name) ? name : null;
}

/** The type of a resolved item from its LSP metadata or documentation code block. */
export function itemType(item: CompletionItem, documentation: Markup | null, language = "python"): string | null {
  if (language === "java") {
    if (item.kind && JAVA_TYPE_KINDS.has(item.kind)) return javaTypeNameFromItem(item);
    if (item.labelDescription && looksLikeJavaType(item.labelDescription)) {
      return stripJavaTypePrefixes(item.labelDescription);
    }
    if (item.detail) {
      const fromDetail = javaTypeFromText(item.detail);
      if (fromDetail) return fromDetail;
    }
    const labelColon = item.label.lastIndexOf(" : ");
    if (labelColon > 0) {
      const fromLabel = item.label.slice(labelColon + 3).trim();
      if (looksLikeJavaType(fromLabel)) return stripJavaTypePrefixes(fromLabel);
    }
    const value = documentation?.value ?? "";
    const block = /```(?:java)?\n([\s\S]*?)```/.exec(value)?.[1]?.trim();
    if (block) {
      for (const line of block.split(/\r?\n/)) {
        const parsed = javaTypeFromText(line);
        if (parsed) return parsed;
      }
    }
    return null;
  }
  const value = documentation?.value ?? "";
  const code = (/```\w*\n([\s\S]*?)```/.exec(value)?.[1] ?? item.detail ?? "").trim().replace(/^\(\w+\)\s*/, "");
  if (!code) return null;
  if (/^async\s/.test(code)) return null;
  if (/^def\s/.test(code)) return /\)\s*->\s*([\s\S]+)$/.exec(code)?.[1]?.trim() ?? null;
  const name = item.label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`^${name}\\s*:\\s*([\\s\\S]+)$`).exec(code)?.[1]?.trim() ?? null;
}

const TYPED_KINDS = new Set(["variable", "field", "property", "constant", "enumMember", "function", "method"]);

export interface SmartOptions {
  /** The identifier typed so far: only items it matches are resolved. */
  typed: string;
  /** Completing after `x.`: attributes are resolved whether or not the file mentions them. */
  member: boolean;
  /** Names the document mentions (`mentionedNames`). */
  mentioned: ReadonlySet<string>;
  /** Document language id (`"python"` or `"java"`). */
  language?: string;
  /** Base class names of a class name, from the project's classes. */
  bases?: (name: string) => readonly string[];
  /** True once the lookup was cancelled: no further resolves are sent. */
  aborted?: () => boolean;
}

export interface SmartResult {
  items: CompletionItem[];
  /** Items that may fit (`Any`, unknown type arguments): listed after the others. */
  lower: ReadonlySet<CompletionItem>;
}

/** Whether `label` contains the letters of `typed` in order, ignoring case (as the lookup filters). */
function matches(label: string, typed: string): boolean {
  let i = 0;
  const l = label.toLowerCase();
  const t = typed.toLowerCase();
  for (let j = 0; j < l.length && i < t.length; j++) if (l[j] === t[i]) i++;
  return i === t.length;
}

/** Resolves `items`, a few at a time (the server answers one request at a time); stops when `aborted`. */
async function resolveFew(
  items: readonly CompletionItem[],
  resolve: (item: CompletionItem) => Promise<CompletionItem>,
  aborted: () => boolean,
): Promise<(CompletionItem | undefined)[]> {
  const out: (CompletionItem | undefined)[] = [];
  let next = 0;
  const worker = async () => {
    while (next < items.length && !aborted()) {
      const i = next++;
      // oxlint-disable-next-line no-await-in-loop -- each worker resolves one item at a time and re-checks `aborted()` before taking the next
      out[i] = await resolve(items[i]!).catch(() => items[i]);
    }
  };
  await Promise.all(Array.from({ length: Math.min(RESOLVE_CONCURRENCY, items.length) }, worker));
  return out;
}

/**
 * The items of `items` whose type fits `expected`, in their order. A class fits by its name (or a
 * base's) and literals by their value (`True`/`False`/`None` in Python; `true`/`false`/`null` in
 * Java); the others use inline LSP types when present or are resolved for their type.
 */
export async function smartItems(
  items: readonly CompletionItem[],
  expected: string,
  resolve: (item: CompletionItem) => Promise<CompletionItem>,
  opts: SmartOptions,
): Promise<SmartResult> {
  const language = opts.language ?? "python";
  const want = typeParts(expected, language);
  if (!want.length) return { items: [], lower: new Set() };
  if (language !== "java" && (want.includes("Any") || want.includes("object"))) {
    return { items: [...items], lower: new Set() };
  }
  const bases = opts.bases ?? (() => []);
  const literal =
    language === "java"
      ? (item: CompletionItem) =>
          ((item.label === "true" || item.label === "false") &&
            (want.includes("boolean") || want.includes("Boolean"))) ||
          (item.label === "null" && want.some((t) => !JAVA_PRIMITIVES.has(t)))
      : (item: CompletionItem) =>
          ((item.label === "True" || item.label === "False") &&
            ["bool", "int", "float", "complex"].some((t) => want.includes(t))) ||
          (item.label === "None" && want.includes("None"));

  const fits = new Map<CompletionItem, { type: string; fit: "yes" | "maybe" }>();
  const toResolve: CompletionItem[] = [];

  for (const item of items) {
    if (item.kind === null || !TYPED_KINDS.has(item.kind)) continue;
    if (language === "java") {
      const inline = itemType(item, item.documentation, "java");
      if (inline !== null) {
        const fit = typeFit(inline, want, bases, "java");
        if (fit !== "no") fits.set(item, { type: inline, fit });
        continue;
      }
    }
    const baseName = item.label.replace(/\([\s\S]*$/, "").replace(/\s*:[\s\S]*$/, "").trim();
    if (matches(item.label, opts.typed) && (opts.member || opts.mentioned.has(baseName)) && toResolve.length < MAX_RESOLVED) {
      toResolve.push(item);
    }
  }

  const resolved = toResolve.length ? await resolveFew(toResolve, resolve, opts.aborted ?? (() => false)) : [];
  toResolve.forEach((item, i) => {
    const done = resolved[i];
    const type = done ? itemType(done, done.documentation, language) : null;
    const fit = type === null ? "no" : typeFit(type, want, bases, language);
    if (type !== null && fit !== "no") fits.set(item, { type, fit });
  });

  const lower = new Set<CompletionItem>();
  const out = items.flatMap((item) => {
    let found = fits.get(item);
    if (!found && item.kind) {
      if (language === "java" && JAVA_TYPE_KINDS.has(item.kind)) {
        const type = javaTypeNameFromItem(item);
        const fit = type ? typeFit(type, want, bases, "java") : "no";
        if (type && fit !== "no") found = { type, fit };
      } else if (language !== "java" && item.kind === "class" && typeFit(item.label, want, bases, language) === "yes") {
        found = { type: item.label, fit: "yes" };
      }
    }
    if (found) {
      const typed = { ...item, labelDescription: item.labelDescription ?? found.type.replace(/\s+/g, " ") };
      if (found.fit === "maybe") lower.add(typed);
      return [typed];
    }
    return literal(item) ? [item] : [];
  });
  return { items: out, lower };
}

/** The identifiers of `text`, for `smartItems`. */
export function mentionedNames(text: string): Set<string> {
  return new Set(text.match(/[A-Za-z_]\w*/g));
}
