import { afterEach, describe, expect, it } from "vitest";
import { java } from "@codemirror/lang-java";
import { languages } from "@codemirror/language-data";
import { EditorState, StateEffect } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { closeCompletion, currentCompletions, startCompletion } from "@codemirror/autocomplete";
import type { CompletionItem } from "@/platform/ipc";
import type { EditorDocContext } from "@/editor/api";
import { setInvokeRoute } from "@/platform/tauriCore";
import { lspDoc } from "./lsp";
import { basicCompletion, completionExtension, smartTypeCompletion } from "./completion";
import {
  SMART_TYPE_LANGUAGES,
  expectedFromSignature,
  expectedFromText,
  itemType,
  javaLocalBases,
  javaParameterType,
  mentionedNames,
  smartItems,
  typeFit,
  typeParts,
} from "./smartCompletion";

const item = (label: string, kind: CompletionItem["kind"], doc?: string): CompletionItem =>
  ({
    label,
    kind,
    detail: null,
    labelDescription: null,
    documentation: doc ? { kind: "markdown", value: "```python\n" + doc + "\n```" } : null,
  }) as CompletionItem;

describe("types", () => {
  it("splits unions, drops module prefixes and reads Optional / Union / typing aliases alike", () => {
    expect(typeParts("Optional[models.Task]")).toEqual(["Task", "None"]);
    expect(typeParts("int | None")).toEqual(["int", "None"]);
    expect(typeParts("Union[int, dict[str, int]]")).toEqual(["int", "dict[str, int]"]);
    expect(typeParts("typing.List[a.b.Task]")).toEqual(["list[Task]"]);
    expect(typeParts("dict[str,int]")).toEqual(typeParts("dict[str, int]"));
    expect(typeParts("List[Optional[int]]")).toEqual(typeParts("list[int | None]"));
  });

  it("reads unions with nested typing aliases and single-member unions", () => {
    expect(typeParts("Optional[int] | list[str]")).toEqual(["int", "None", "list[str]"]);
    expect(typeParts("typing.Union[int]")).toEqual(["int"]);
    expect(typeParts("Union[int, float] | Optional[list[str]]")).toEqual(["int", "float", "list[str]", "None"]);
  });

  it("fits a member of the expected union, a promoted number or a subclass", () => {
    const want = (t: string) => typeParts(t);
    expect(typeFit("date", want("date | None"))).toBe("yes");
    expect(typeFit("date | None", want("date"))).toBe("no");
    expect(typeFit("list[Task]", want("list[Task]"))).toBe("yes");
    expect(typeFit("list[int]", want("list[Task]"))).toBe("no");
    expect(typeFit("int", want("float"))).toBe("yes");
    expect(typeFit("float", want("int"))).toBe("no");
    const bases = (name: string) => ({ Dog: ["Pet"], Pet: ["Animal"] })[name] ?? [];
    expect(typeFit("Dog", want("Animal"), bases)).toBe("yes");
    expect(typeFit("Animal", want("Dog"), bases)).toBe("no");
    expect(typeFit("Any", want("Task"))).toBe("maybe");
    expect(typeFit("list[Unknown]", want("list[Task]"))).toBe("maybe");
  });
});

const python = await languages.find((language) => language.name === "Python")!.load();

describe("expected type", () => {
  const expected = (doc: string) => expectedFromText(EditorState.create({ doc, extensions: python }), doc.length);

  it("reads the active parameter's annotation", () => {
    const label = "(p: Priority, d: date = ...) -> Task";
    const help = (active: number) => ({
      signatures: [
        {
          label,
          documentation: null,
          parameters: [
            [1, 12],
            [14, 27],
          ] as [number, number][],
        },
      ],
      activeSignature: 0,
      activeParameter: active,
    });
    expect(expectedFromSignature(help(0))).toBe("Priority");
    expect(expectedFromSignature(help(1))).toBe("date");
    expect(expectedFromSignature(null)).toBeNull();
  });

  it("reads annotated assignments and return annotations, also around a member access", () => {
    expect(expected("due: date | None = ")).toBe("date | None");
    expect(expected("due: date = task.")).toBe("date");
    expect(expected("due: date = self.items[0].owner().")).toBe("date");
    const lines = ["class A:", "    def f(", "        self,", "    ) -> list[Task]:", "        x = 1"];
    expect(expected([...lines, "        return "].join("\n"))).toBe("list[Task]");
    expect(expected([...lines, "        return self."].join("\n"))).toBe("list[Task]");
    expect(expected("async def g() -> int:\n    return ")).toBe("int");
    expect(expected("def f(\n    value: int,\n) -> str:\n    return ")).toBe("str");
    expect(expected("def h():\n    return ")).toBeNull();
    expect(expected("take(")).toBeNull();
  });

  it("finds the enclosing function rather than a closed sibling definition", () => {
    const lines = ["def outer() -> str:", "    def inner() -> int: return 1", "    if True:", "        return "];
    expect(expected(lines.join("\n"))).toBe("str");
    expect(expected('def f() -> int:\n    """Example:\n    return ')).toBeNull();
  });

  it("takes no keyword or comparison for an annotated assignment", () => {
    expect(expected("else: x = ")).toBeNull();
    expect(expected("ok: bool = a <= ")).toBeNull();
    expect(expected("ok: bool = a == ")).toBeNull();
  });
});

describe("smartItems", () => {
  const items = [
    item("today", "variable", "today: date"),
    item("count", "variable", "count: int"),
    item("make", "function", "def make(\n    n: int\n) -> date"),
    item("later", "function", "async def later() -> date"),
    item("loose", "variable", "loose: Any"),
    item("date", "class"),
    item("d=", "variable"),
    item("None", "keyword"),
    item("True", "keyword"),
  ];
  const resolve = async (i: CompletionItem) => i;
  const opts = {
    typed: "",
    member: false,
    mentioned: mentionedNames("today = make(1) + later() + date(1, 2, 3) + loose"),
  };

  it("keeps variables, calls and classes of the expected type, with that type", async () => {
    const { items: kept, lower } = await smartItems(
      [...items, item("today_utc", "variable", "today_utc: date")],
      "date | None",
      resolve,
      opts,
    );
    expect(kept.map((i) => [i.label, i.labelDescription])).toEqual([
      ["today", "date"],
      ["make", "date"],
      ["loose", "Any"],
      ["date", "date"],
      ["None", null],
    ]);
    expect([...lower].map((i) => i.label)).toEqual(["loose"]);
    expect((await smartItems(items, "bool", resolve, opts)).items.map((i) => i.label)).toEqual(["loose", "True"]);
  });

  it("keeps everything for Any or object", async () => {
    expect((await smartItems(items, "Any", resolve, opts)).items).toHaveLength(items.length);
    expect((await smartItems(items, "object", resolve, opts)).items).toHaveLength(items.length);
  });

  it("resolves attributes after a dot and only what the typed letters match", async () => {
    const asked: string[] = [];
    const track = async (i: CompletionItem) => (asked.push(i.label), i);
    const attrs = [item("due", "field", "due: date"), item("title", "field", "title: str")];
    const kept = await smartItems(attrs, "date", track, { ...opts, member: true, typed: "d" });
    expect(kept.items.map((i) => i.label)).toEqual(["due"]);
    expect(asked).toEqual(["due"]);
  });

  it("sends a few resolves at a time and stops once aborted", async () => {
    const many = Array.from({ length: 40 }, (_, n) => item(`v${n}`, "variable", `v${n}: int`));
    let open = 0;
    let most = 0;
    let sent = 0;
    let aborted = false;
    const slow = async (i: CompletionItem) => {
      sent++;
      most = Math.max(most, ++open);
      await new Promise((r) => setTimeout(r, 2));
      open--;
      if (sent === 12) aborted = true;
      return i;
    };
    await smartItems(many, "int", slow, {
      ...opts,
      mentioned: new Set(many.map((i) => i.label)),
      aborted: () => aborted,
    });
    expect(most).toBeLessThanOrEqual(8);
    expect(sent).toBeLessThan(40);
  });

  it("reads a type from the documentation", () => {
    expect(
      itemType(item("tl", "variable"), { kind: "markdown", value: "```python\n(variable) tl: TaskList\n```" }),
    ).toBe("TaskList");
  });
});

describe("Smart Type mode", () => {
  let view: EditorView | null = null;
  afterEach(() => {
    view?.destroy();
    view = null;
    setInvokeRoute(null);
  });

  function editor(text: string) {
    const lsp = [item("count", "variable", "count: int"), item("label", "variable", "label: str")].map((i) => ({
      ...i,
      insertText: i.label,
      filterText: null,
      sortText: null,
      labelDetail: null,
      preselect: false,
      deprecated: false,
      isSnippet: false,
      replaceRange: null,
      replaceRangeTab: null,
      additionalEdits: [],
      commitCharacters: [],
      command: null,
      data: null,
      server: 1,
    }));
    setInvokeRoute((cmd, args) => {
      if (cmd === "lsp_completion") return Promise.resolve({ items: lsp, isIncomplete: false });
      if (cmd === "lsp_resolve_completion") return Promise.resolve((args as { item: CompletionItem }).item);
      if (cmd === "nav_inheritance") return Promise.resolve([]);
      return Promise.resolve(null);
    });
    const other = () => ({ from: text.length, options: [{ label: "template" }] });
    view = new EditorView({
      state: EditorState.create({
        doc: text,
        selection: { anchor: text.length },
        extensions: [completionExtension(), EditorState.languageData.of(() => [{ openideaCompletion: other }])],
      }),
      parent: document.body,
    });
    view.dispatch({
      effects: StateEffect.appendConfig.of(lspDoc.of({ doc: 1, language: "python" } as EditorDocContext)),
    });
    return view;
  }
  const labels = (v: EditorView) => currentCompletions(v.state).map((c) => c.label);

  it("lists only fitting server items, until Basic or closing the lookup leaves it", async () => {
    const v = editor("count = 1\nlabel = 'a'\nn: int = ");
    smartTypeCompletion(v);
    await expect.poll(() => labels(v), { timeout: 2000 }).toEqual(["count"]);

    // ⌃Space with the Smart list open switches to Basic.
    basicCompletion(v);
    await expect.poll(() => labels(v).sort(), { timeout: 2000 }).toEqual(["count", "label", "template"]);

    smartTypeCompletion(v);
    await expect.poll(() => labels(v), { timeout: 2000 }).toEqual(["count"]);
    closeCompletion(v);
    await new Promise((r) => setTimeout(r, 20));
    startCompletion(v);
    await expect.poll(() => labels(v).sort(), { timeout: 2000 }).toEqual(["count", "label", "template"]);
  });

  it("filters Java LSP candidates in Smart Type mode with Lezer Java AST", async () => {
    const src = [
      "class Checkout {",
      "  void run(Product existing, int qty) {",
      "    Product coffee = ",
      "  }",
      "}",
    ].join("\n");
    const caret = src.indexOf("Product coffee = ") + "Product coffee = ".length;
    const javaItems: CompletionItem[] = [
      {
        label: "existing",
        kind: "variable",
        detail: "Product",
        labelDetail: null,
        labelDescription: null,
        documentation: null,
      },
      {
        label: "qty",
        kind: "variable",
        detail: "int",
        labelDetail: null,
        labelDescription: null,
        documentation: null,
      },
      {
        label: "Product",
        kind: "class",
        detail: null,
        labelDetail: null,
        labelDescription: "dev.noic.ledger",
        documentation: null,
      },
      {
        label: "null",
        kind: "keyword",
        detail: null,
        labelDetail: null,
        labelDescription: null,
        documentation: null,
      },
      {
        label: "new",
        kind: "keyword",
        detail: null,
        labelDetail: null,
        labelDescription: null,
        documentation: null,
      },
    ].map((i) => ({
      ...i,
      insertText: i.label,
      filterText: null,
      sortText: null,
      preselect: false,
      deprecated: false,
      isSnippet: false,
      replaceRange: null,
      replaceRangeTab: null,
      additionalEdits: [],
      commitCharacters: [],
      command: null,
      data: null,
      server: 1,
    })) as CompletionItem[];
    setInvokeRoute((cmd, args) => {
      if (cmd === "lsp_completion") return Promise.resolve({ items: javaItems, isIncomplete: false });
      if (cmd === "lsp_resolve_completion") return Promise.resolve((args as { item: CompletionItem }).item);
      return Promise.resolve(null);
    });
    view = new EditorView({
      state: EditorState.create({
        doc: src,
        selection: { anchor: caret },
        extensions: [java(), completionExtension()],
      }),
      parent: document.body,
    });
    view.dispatch({
      effects: StateEffect.appendConfig.of(lspDoc.of({ doc: 2, language: "java" } as EditorDocContext)),
    });
    smartTypeCompletion(view);
    await expect.poll(() => labels(view!), { timeout: 2000 }).toEqual(["existing", "Product", "null"]);
  });
});

describe("Java Smart Type", () => {
  const javaExt = java();
  const expectedAtMarker = (codeWithCaret: string) => {
    const pos = codeWithCaret.indexOf("|");
    if (pos < 0) throw new Error("Missing | marker");
    const doc = codeWithCaret.slice(0, pos) + codeWithCaret.slice(pos + 1);
    return expectedFromText(EditorState.create({ doc, extensions: javaExt }), pos, "java");
  };

  it("enables Java alongside Python", () => {
    expect(SMART_TYPE_LANGUAGES.has("java")).toBe(true);
    expect(SMART_TYPE_LANGUAGES.has("python")).toBe(true);
  });

  it("resolves expected types from Java Lezer AST across initializers, generics, returns, var and nested expressions", () => {
    // Empty initializers, existing initializer, generics, arrays, fields, try-with-resources
    expect(expectedAtMarker("class A { void f() { Product coffee = |; } }")).toBe("Product");
    expect(expectedAtMarker('class A { void f() { Product coffee = |new Product(7, "Coffee", 125); } }')).toBe("Product");
    expect(expectedAtMarker("class A { void f() { Product coffee = new |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f() { final java.util.List<Product> items = |; } }")).toBe(
      "java.util.List<Product>",
    );
    expect(expectedAtMarker("class A { void f() { Map<String, List<Product>> idx = |; } }")).toBe(
      "Map<String, List<Product>>",
    );
    expect(expectedAtMarker("class A { void f() { Product[] arr = |; } }")).toBe("Product[]");
    expect(expectedAtMarker("class A { void f() { Product[] arr = { | }; } }")).toBe("Product");
    expect(expectedAtMarker("class A { private final Pricing pricing = |; }")).toBe("Pricing");
    expect(expectedAtMarker("class A { void f() { Product a = null, b = |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f() { try (InputStream in = |) {} } }")).toBe("InputStream");

    // `var` has no expected type
    expect(expectedAtMarker("class A { void f() { var x = |; } }")).toBeNull();
    expect(expectedAtMarker("class A { void f() { var x = |\n} }")).toBeNull();

    // Method return types, void/constructor/lambda isolation, member access chains
    expect(expectedAtMarker("class A { Product f() { return |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { public <T> Map<String, List<T>> f() { return this.svc.|; } }")).toBe(
      "Map<String, List<T>>",
    );
    expect(expectedAtMarker("class A { void f() { return |; } }")).toBeNull();
    expect(expectedAtMarker("class A { A() { return |; } }")).toBeNull();
    expect(expectedAtMarker("class A { Product f() { Runnable r = () -> { return |; }; return null; } }")).toBeNull();

    // Local/parameter/field reassignment
    expect(expectedAtMarker("class A { void f(Product p) { p = |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { private Pricing p; void f() { this.p = |; } }")).toBe("Pricing");
    expect(expectedAtMarker("class A { void f() { Product p; p = |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f() { var p = 1; p = |; } }")).toBeNull();

    // Nested expressions, ternary, parens, conditions, comparisons, call arguments
    expect(expectedAtMarker("class A { void f(boolean c, Product a) { Product p = c ? a : |; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f(boolean c, Product b) { Product p = c ? | : b; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f() { Product p = (|); } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f(Product x) { Product p = (|x); } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f(Service s) { Product p = s.find(1).|; } }")).toBe("Product");
    expect(expectedAtMarker("class A { void f(int a) { boolean ok = a <= |; } }")).toBeNull();
    expect(expectedAtMarker("class A { void f(boolean a) { boolean ok = a && |; } }")).toBe("boolean");
    expect(expectedAtMarker("class A { void f() { if (|) {} } }")).toBe("boolean");
    expect(expectedAtMarker("class A { void f() { Product p = new Product(|7, \"a\", 1); } }")).toBeNull();
    expect(expectedAtMarker("class A { void f(Checkout c) { int n = c.pay(|); } }")).toBeNull();
    expect(expectedAtMarker('class A { void f() { String s = "return |"; } }')).toBeNull();
  });

  it("extracts Java parameter types from SignatureHelp including generics, annotations, arrays and varargs", () => {
    expect(javaParameterType("Product product")).toBe("Product");
    expect(javaParameterType("final @NotNull Map<String, List<Product>> entries")).toBe("Map<String, List<Product>>");
    expect(javaParameterType("String... args")).toBe("String...");
    expect(javaParameterType("int values[]")).toBe("int[]");

    const label = "int pay(Product product, int quantity, String... tags)";
    const p0 = label.indexOf("Product product");
    const p1 = label.indexOf("int quantity");
    const p2 = label.indexOf("String... tags");
    const help = (activeParameter: number) => ({
      signatures: [
        {
          label,
          documentation: null,
          parameters: [
            [p0, p0 + "Product product".length],
            [p1, p1 + "int quantity".length],
            [p2, p2 + "String... tags".length],
          ] as [number, number][],
        },
      ],
      activeSignature: 0,
      activeParameter,
    });
    expect(expectedFromSignature(help(0), "java")).toBe("Product");
    expect(expectedFromSignature(help(1), "java")).toBe("int");
    expect(expectedFromSignature(help(2), "java")).toBe("String...");
    expect(expectedFromSignature(help(4), "java")).toBe("String...");
  });

  it("matches Java boxing, widening, generics, wildcards, arrays, varargs, and local inheritance", () => {
    const src = "interface Pricing {}\nclass PriceService implements Pricing {}\nclass VipPrice extends PriceService {}";
    const bases = javaLocalBases(EditorState.create({ doc: src, extensions: javaExt }));

    expect(typeFit("int", typeParts("Integer", "java"), bases, "java")).toBe("yes");
    expect(typeFit("Integer", typeParts("int", "java"), bases, "java")).toBe("yes");
    expect(typeFit("int", typeParts("long", "java"), bases, "java")).toBe("yes");
    expect(typeFit("long", typeParts("int", "java"), bases, "java")).toBe("no");
    expect(typeFit("void", typeParts("Object", "java"), bases, "java")).toBe("no");
    expect(typeFit("VipPrice", typeParts("Pricing", "java"), bases, "java")).toBe("yes");
    expect(typeFit("Pricing", typeParts("PriceService", "java"), bases, "java")).toBe("no");
    expect(typeFit("java.util.ArrayList<PriceService>", typeParts("List<? extends Pricing>", "java"), bases, "java")).toBe(
      "yes",
    );
    expect(typeFit("ArrayList", typeParts("List<Product>", "java"), bases, "java")).toBe("maybe");
    expect(typeFit("PriceService[]", typeParts("Pricing[]", "java"), bases, "java")).toBe("yes");
    expect(typeFit("String", typeParts("String...", "java"), bases, "java")).toBe("yes");
    expect(typeFit("String[]", typeParts("String...", "java"), bases, "java")).toBe("yes");
  });

  it("reads types from java-analyzer and jdtls completion items and filters smartItems", async () => {
    const jItem = (partial: Partial<CompletionItem> & { label: string; kind: CompletionItem["kind"] }): CompletionItem =>
      ({
        detail: null,
        labelDetail: null,
        labelDescription: null,
        documentation: null,
        ...partial,
      }) as CompletionItem;

    const getPrice = jItem({ label: "getPrice", kind: "method", labelDetail: "()", labelDescription: "int", detail: "int" });
    const jdtMethod = jItem({ label: "amount(Product, int) : int", kind: "method", detail: "Pricing.amount(Product, int) : int" });
    const prodClass = jItem({ label: "Product", kind: "class", labelDescription: "dev.noic.ledger" });
    const coffeeVar = jItem({ label: "coffee", kind: "variable", detail: "Product" });
    const voidMethod = jItem({ label: "reset", kind: "method", labelDescription: "void", detail: "void" });
    const nullKw = jItem({ label: "null", kind: "keyword" });
    const trueKw = jItem({ label: "true", kind: "keyword" });
    const newKw = jItem({ label: "new", kind: "keyword" });

    expect(itemType(getPrice, null, "java")).toBe("int");
    expect(itemType(jdtMethod, null, "java")).toBe("int");
    expect(itemType(prodClass, null, "java")).toBe("Product");
    expect(itemType(coffeeVar, null, "java")).toBe("Product");

    let resolveCalls = 0;
    const resolve = async (i: CompletionItem) => {
      resolveCalls++;
      return i;
    };
    const items = [getPrice, jdtMethod, prodClass, coffeeVar, voidMethod, nullKw, trueKw, newKw];
    const prodResult = await smartItems(items, "Product", resolve, {
      typed: "",
      member: false,
      mentioned: new Set(),
      language: "java",
    });
    expect(prodResult.items.map((i) => i.label)).toEqual(["Product", "coffee", "null"]);
    expect(resolveCalls).toBe(0);

    const intResult = await smartItems(items, "int", resolve, {
      typed: "",
      member: false,
      mentioned: new Set(),
      language: "java",
    });
    expect(intResult.items.map((i) => i.label)).toEqual(["getPrice", "amount(Product, int) : int"]);

    const boolResult = await smartItems(items, "boolean", resolve, {
      typed: "",
      member: false,
      mentioned: new Set(),
      language: "java",
    });
    expect(boolResult.items.map((i) => i.label)).toEqual(["true"]);
  });
});
