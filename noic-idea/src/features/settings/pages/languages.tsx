/** Java, shared configuration formats and Markdown. */
import { lazyPage } from "./lazyPage";
import type { PageSpec } from "./spec";

const JavaPage = lazyPage("languages.java", () => import("../languages/LanguagePages").then((m) => m.JavaPage));
const MarkdownPage = lazyPage("languages.markdown", () =>
  import("../languages/MarkdownPage").then((m) => m.MarkdownPage),
);
const PrettierPage = lazyPage("languages.prettier", () =>
  import("../languages/FormatterPage").then((m) => m.PrettierPage),
);
const JsonSchemasEditor = lazyPage("languages.jsonSchemas", () =>
  import("./JsonSchemasBody").then((m) => m.JsonSchemasEditor),
);

export const LANGUAGES_GROUP = "Languages & Frameworks";

export const LANGUAGE_PAGES: PageSpec[] = [
  {
    id: "languages.java",
    projectScope: true,
    defaultScope: "project",
    title: "Java",
    group: LANGUAGES_GROUP,
    order: 395,
    keywords: [
      "jdk",
      "project sdk",
      "java home",
      "jdtls",
      "language server jdk",
      "jdk for importer",
      "jvm options",
      "vmargs",
      "lombok",
      "javaagent",
      "eclipse jdt",
      "shared jdtls",
      "linked builds",
      "server process",
    ],
    component: JavaPage,
  },
  {
    // Global only, like IDEA's application-level Markdown settings.
    id: "languages.markdown",
    title: "Markdown",
    group: LANGUAGES_GROUP,
    order: 400,
    keywords: [
      "markdown",
      "default view mode",
      "live preview",
      "preview only",
      "preview layout",
      "stacked",
      "soft line breaks",
      "line breaks",
      "newline",
      "font size",
      "jupyter",
      "notebook",
      "run commands",
      "code block",
    ],
    component: MarkdownPage,
  },
  {
    // IDEA's Schemas and DTDs › JSON Schema Mappings; project settings, so they can be shared.
    id: "languages.jsonSchemas",
    projectScope: true,
    defaultScope: "project",
    title: "JSON Schema Mappings",
    group: LANGUAGES_GROUP,
    order: 400.5,
    keywords: ["json", "yaml", "schema", "schemastore", "validation", "completion", "file match", "dtd"],
    sections: [
      {
        options: [
          {
            kind: "custom",
            label: "JSON Schema Mappings",
            keywords: ["Name", "Schema file or URL", "Files"],
            component: JsonSchemasEditor,
          },
        ],
      },
    ],
  },
  {
    id: "languages.prettier",
    projectScope: true,
    defaultScope: "project",
    title: "Prettier",
    group: LANGUAGES_GROUP,
    order: 403.5,
    keywords: ["formatter", "prettier", "markdown", "yaml", "css", "format on save", "node_modules"],
    component: PrettierPage,
  },
];
