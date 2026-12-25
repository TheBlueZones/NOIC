/** Built-in live templates (IDEA-style sets for the major languages). */
import type { LiveTemplate, TemplateVariable } from "./model";


type Def = Omit<LiveTemplate, "id" | "group" | "contexts"> & { id?: string };

const v = (name: string, expression?: string, defaultValue?: string, skipIfDefined?: boolean): TemplateVariable => ({
  name,
  expression,
  defaultValue,
  skipIfDefined,
});

function group(name: string, key: string, contexts: string[], defs: Def[]): LiveTemplate[] {
  return defs.map((d) => ({ ...d, id: `${key}.${d.id ?? d.abbrev}`, group: name, contexts }));
}

const java = group(
  "Java",
  "java",
  ["java"],
  [
    { abbrev: "psvm", description: "main() method", body: "public static void main(String[] args) {\n\t$END$\n}" },
    { abbrev: "main", description: "main() method", body: "public static void main(String[] args) {\n\t$END$\n}" },
    { abbrev: "sout", description: "System.out.println", body: "System.out.println($END$);" },
    { abbrev: "soutc", description: "System.out::println", body: "System.out::println" },
    { abbrev: "souf", description: "System.out.printf", body: 'System.out.printf("$END$");' },
    { abbrev: "serr", description: "System.err.println", body: "System.err.println($END$);" },
    { abbrev: "serrc", description: "System.err::println", body: "System.err::println" },
    {
      abbrev: "soutm",
      description: "Print class and method name",
      body: 'System.out.println("$CLASS$.$METHOD$");',
      variables: [v("CLASS", "className()", undefined, true), v("METHOD", "methodName()", undefined, true)],
    },
    {
      abbrev: "fori",
      description: "Indexed for loop",
      body: "for (int $I$ = 0; $I$ < $N$; $I$++) {\n\t$END$\n}",
      variables: [v("I", undefined, '"i"'), v("N")],
    },
    {
      abbrev: "iter",
      description: "Enhanced for loop",
      body: "for ($TYPE$ $ITEM$ : $ITER$) {\n\t$END$\n}",
      variables: [v("ITER"), v("TYPE", undefined, '"var"'), v("ITEM", "suggestVariableName()", '"item"')],
    },
    { abbrev: "St", description: "String", body: "String $END$" },
    { abbrev: "psf", description: "public static final", body: "public static final $END$" },
    { abbrev: "psfi", description: "public static final int", body: "public static final int $END$" },
    { abbrev: "psfs", description: "public static final String", body: "public static final String $END$" },
    { abbrev: "prsf", description: "private static final", body: "private static final $END$" },
    { abbrev: "else-if", description: "Add else-if branch", body: "else if ($CONDITION$) {\n\t$END$\n}" },
    { abbrev: "ifn", description: "if (x == null)", body: "if ($VAR$ == null) {\n\t$END$\n}" },
    { abbrev: "inn", description: "if (x != null)", body: "if ($VAR$ != null) {\n\t$END$\n}" },
    { abbrev: "thr", description: "throw new", body: "throw new $END$" },
    {
      abbrev: "try",
      description: "try / catch",
      body: "try {\n\t$END$\n} catch ($EXC$ e) {\n\tthrow new RuntimeException(e);\n}",
      variables: [v("EXC", undefined, '"Exception"')],
    },
  ],
);

const kotlin = group(
  "Kotlin",
  "kt",
  ["kotlin"],
  [
    { abbrev: "main", description: "main() function", body: "fun main() {\n\t$END$\n}" },
    { abbrev: "maina", description: "main(args) function", body: "fun main(args: Array<String>) {\n\t$END$\n}" },
    { abbrev: "psvma", description: "main(args) function", body: "fun main(args: Array<String>) {\n\t$END$\n}" },
    {
      abbrev: "maino",
      description: "main(args) function",
      body: "@JvmStatic\nfun main(args: Array<String>) {\n\t$END$\n}",
    },
    {
      abbrev: "psvmo",
      description: "main(args) function",
      body: "@JvmStatic\nfun main(args: Array<String>) {\n\t$END$\n}",
    },
    { abbrev: "fun", description: "Function", body: "fun $NAME$($PARAMS$) {\n\t$END$\n}" },
    { abbrev: "void", description: "Function returning nothing", body: "fun $NAME$($PARAMS$) {\n\t$END$\n}" },
    {
      abbrev: "fun0",
      description: "Function with no parameters",
      body: "fun $NAME$(): $RETURN$ {\n\t$END$\n}",
      variables: [v("NAME"), v("RETURN", undefined, '"Unit"')],
    },
    { abbrev: "fun1", description: "Function with return type", body: "fun $NAME$($PARAMS$): $RET$ {\n\t$END$\n}" },
    {
      abbrev: "fun2",
      description: "Function with two parameters",
      body: "fun $NAME$($PARAM1$: $PARAM1TYPE$, $PARAM2$: $PARAM2TYPE$): $RETURN$ {\n\t$END$\n}",
      variables: [
        v("NAME"),
        v("PARAM1", undefined, '"x"'),
        v("PARAM1TYPE", undefined, '"Any"'),
        v("PARAM2", undefined, '"y"'),
        v("PARAM2TYPE", undefined, '"Any"'),
        v("RETURN", undefined, '"Unit"'),
      ],
    },
    {
      abbrev: "closure",
      description: "Closure (function without name)",
      body: "{ $PARAM$ -> $PARAM_COPY$ }",
      variables: [v("PARAM", undefined, '"x"'), v("PARAM_COPY", "PARAM")],
    },
    {
      abbrev: "exfun",
      description: "Extension function",
      body: "fun $RECEIVER$.$NAME$($PARAMS$): $RETURN$ {\n\t$END$\n}",
      variables: [
        v("RECEIVER", undefined, '"Any"'),
        v("NAME", undefined, '"f"'),
        v("PARAMS"),
        v("RETURN", undefined, '"Unit"'),
      ],
    },
    {
      abbrev: "exval",
      description: "Extension read-only property",
      body: "val $RECEIVER$.$NAME$: $TYPE$\n\tget() {\n\t\t$END$\n\t}",
      variables: [v("RECEIVER", undefined, '"Any"'), v("NAME", undefined, '"v"'), v("TYPE", undefined, '"Any"')],
    },
    {
      abbrev: "exvar",
      description: "Extension read-write property",
      body: "var $RECEIVER$.$NAME$: $TYPE$\n\tget() {\n\t\t$END$\n\t}\n\tset(value) {\n\t\t\n\t}",
      variables: [v("RECEIVER", undefined, '"Any"'), v("NAME", undefined, '"v"'), v("TYPE", undefined, '"Any"')],
    },
    { abbrev: "val", description: "val declaration", body: "val $NAME$ = $END$" },
    { abbrev: "var", description: "var declaration", body: "var $NAME$ = $END$" },
    { abbrev: "sout", description: "println", body: "println($END$)" },
    { abbrev: "serr", description: "System.err.println", body: "System.err.println($END$)" },
    {
      abbrev: "fori",
      description: "for (i in 0 until n)",
      body: "for ($I$ in 0 until $N$) {\n\t$END$\n}",
      variables: [v("I", undefined, '"i"'), v("N")],
    },
    {
      abbrev: "iter",
      description: "for (item in items)",
      body: "for ($ITEM$ in $ITER$) {\n\t$END$\n}",
      variables: [v("ITER"), v("ITEM", "suggestVariableName()", '"item"')],
    },
    { abbrev: "ifn", description: "if (x == null)", body: "if ($VAR$ == null) {\n\t$END$\n}" },
    { abbrev: "inn", description: "if (x != null)", body: "if ($VAR$ != null) {\n\t$END$\n}" },
    { abbrev: "cls", description: "Class", body: "class $NAME$ {\n\t$END$\n}" },
    { abbrev: "interface", description: "Interface", body: "interface $NAME$ {\n\t$END$\n}" },
    { abbrev: "singleton", description: "Singleton", body: "object $NAME$ {\n\t$END$\n}" },
    { abbrev: "dcls", description: "Data class", body: "data class $NAME$($PARAMS$)$END$" },
    { abbrev: "obj", description: "Object", body: "object $NAME$ {\n\t$END$\n}" },
    { abbrev: "comp", description: "Companion object", body: "companion object {\n\t$END$\n}" },
    { abbrev: "test", description: "JUnit test", body: "@Test\nfun $NAME$() {\n\t$END$\n}" },
  ],
);

const general = group(
  "General",
  "any",
  ["any"],
  [
    {
      abbrev: "todo",
      description: "TODO comment",
      body: "$C$TODO: $END$$CE$",
      scope: "any",
      variables: [v("C", "commentStart()", undefined, true), v("CE", "commentEnd()", undefined, true)],
    },
    {
      abbrev: "fixme",
      description: "FIXME comment",
      body: "$C$FIXME: $END$$CE$",
      scope: "any",
      variables: [v("C", "commentStart()", undefined, true), v("CE", "commentEnd()", undefined, true)],
    },
    {
      abbrev: "hack",
      description: "HACK comment",
      body: "$C$HACK: $END$$CE$",
      scope: "any",
      variables: [v("C", "commentStart()", undefined, true), v("CE", "commentEnd()", undefined, true)],
    },
    {
      abbrev: "date",
      description: "Current date",
      body: "$D$$END$",
      scope: "any",
      variables: [v("D", "date()", undefined, true)],
    },
  ],
);

/**
 * `$SELECTION$` templates offered by Surround With (⌥⌘T) after the
 * language surrounders (`./surrounders`).
 */
const surround = [
  ...group(
    "Surround",
    "surround.html",
    ["html", "jinja-html", "xml", "axaml", "vue", "svelte", "markdown", "mdx"],
    [
      {
        abbrev: "T",
        id: "tag",
        description: "Surround with <tag></tag>",
        body: "<$TAG$>$SELECTION$</$TAG$>$END$",
        variables: [v("TAG", undefined, '"div"')],
      },
    ],
  ),
  ...group(
    "Surround",
    "surround.java",
    ["java"],
    [
      {
        abbrev: "C",
        id: "callable",
        description: "Surround with Callable",
        body: "java.util.concurrent.Callable<$RET$> callable = new java.util.concurrent.Callable<$RET$>() {\n\tpublic $RET$ call() throws Exception {\n\t\t$SELECTION$\n\t\t$END$\n\t}\n};",
        variables: [v("RET", undefined, '"Object"')],
      },
      {
        abbrev: "RL",
        id: "readLock",
        description: "Surround with ReadWriteLock.readLock",
        body: "$LOCK$.readLock().lock();\ntry {\n\t$SELECTION$\n} finally {\n\t$LOCK$.readLock().unlock();\n}$END$",
        variables: [v("LOCK")],
      },
      {
        abbrev: "WL",
        id: "writeLock",
        description: "Surround with ReadWriteLock.writeLock",
        body: "$LOCK$.writeLock().lock();\ntry {\n\t$SELECTION$\n} finally {\n\t$LOCK$.writeLock().unlock();\n}$END$",
        variables: [v("LOCK")],
      },
      {
        abbrev: "I",
        id: "iterate",
        description: "Iterate Iterable or array",
        body: "for ($ELEMENT_TYPE$ $VAR$ : $SELECTION$) {\n\t$END$\n}",
        variables: [v("ELEMENT_TYPE", undefined, '"var"'), v("VAR", "suggestVariableName()", '"item"')],
      },
    ],
  ),
];

/*
 * SQL (IDEA's set, written as its formatter lays them out). Contexts come from
 * the query console: `sql-statement` where a statement starts, `sql-query`
 * where a query may (also subqueries), `sql-code` anywhere in SQL code.
 * `dbObjectName()` / `dbColumns()` fields open the console's completion.
 */
const table = v("table", "dbObjectName()");
const alias = v("alias", "complete()", '"alias"');
const sqlQuery = group(
  "SQL",
  "sql",
  ["sql-query"],
  [
    {
      abbrev: "sel",
      description: "select all rows from a table",
      body: "select *\nfrom $table$$END$;",
      variables: [table],
    },
    {
      abbrev: "selw",
      description: "select specific rows from a table",
      body: "select *\nfrom $table$ $alias$\nwhere $alias$.$END$;",
      variables: [v("table", "complete()"), alias],
    },
    {
      abbrev: "selc",
      description: "select the number of specific rows in a table",
      body: "select count(*)\nfrom $table$ $alias$\nwhere $alias$.$END$;",
      variables: [v("table", "complete()"), alias],
    },
    {
      abbrev: "lim",
      description: "select a limited number of rows from a table",
      body: "select *\nfrom $table$\nlimit $size$$END$;",
      variables: [table, v("size", undefined, '"100"')],
    },
  ],
);
const sqlStatement = group(
  "SQL",
  "sql",
  ["sql-statement"],
  [
    {
      abbrev: "ins",
      description: "insert rows into a table",
      body: "insert into $table$ ($columns$)\nvalues ($END$);",
      variables: [table, v("columns", "dbColumns()")],
    },
    {
      abbrev: "upd",
      description: "update values in a table",
      body: "update $table$\nset $col$ = $value$\nwhere $END$;",
      variables: [table, v("col", "complete()"), v("value")],
    },
    {
      abbrev: "del",
      description: "delete specific rows from a table",
      body: "delete\nfrom $table$\nwhere $END$;",
      variables: [table],
    },
    {
      abbrev: "tab",
      description: "new table definition",
      body: "create table $table$\n(\n    $col$ $type$ $null$$END$\n);",
      variables: [
        v("table", undefined, '"new_table"'),
        v("col", undefined, '"col"'),
        v("type", undefined, '"int"'),
        v("null", undefined, '"not null"'),
      ],
    },
    {
      abbrev: "view",
      description: "new view definition",
      body: "create view $view$ as\nselect *\nfrom $table$$END$;",
      variables: [v("view", undefined, '"new_view"'), table],
    },
  ],
);
const sqlCode = group(
  "SQL",
  "sql",
  ["sql-code"],
  [
    {
      abbrev: "col",
      description: "new column definition",
      body: "$col$ $type$ $null$$END$",
      variables: [v("col", undefined, '"col"'), v("type", undefined, '"int"'), v("null", undefined, '"not null"')],
    },
  ],
);

export const BUILTIN_TEMPLATES: readonly LiveTemplate[] = [
  ...java,
  ...kotlin,
  ...sqlQuery,
  ...sqlStatement,
  ...sqlCode,
  ...general,
  ...surround,
];

export const BUILTIN_IDS = new Set(BUILTIN_TEMPLATES.map((t) => t.id));
