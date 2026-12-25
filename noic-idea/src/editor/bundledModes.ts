import { LanguageDescription, LanguageSupport, StreamLanguage } from "@codemirror/language";

// The full language-data catalogue imports every optional grammar, even when no file requests it.
export const languages = [
  LanguageDescription.of({ name: "Java", extensions: ["java"], load: () => import("@codemirror/lang-java").then((m) => m.java()) }),
  LanguageDescription.of({ name: "XML", extensions: ["xml", "xsl", "xsd", "wsdl", "svg", "pom"], load: () => import("@codemirror/lang-xml").then((m) => m.xml()) }),
  LanguageDescription.of({ name: "JSON", extensions: ["json", "jsonc"], load: () => import("@codemirror/lang-json").then((m) => m.json()) }),
  LanguageDescription.of({ name: "YAML", alias: ["yml"], extensions: ["yaml", "yml"], load: () => import("@codemirror/lang-yaml").then((m) => m.yaml()) }),
  LanguageDescription.of({ name: "HTML", extensions: ["htm", "html"], load: () => import("@codemirror/lang-html").then((m) => m.html()) }),
  LanguageDescription.of({ name: "SQL", extensions: ["sql"], load: () => import("@codemirror/lang-sql").then((m) => m.sql()) }),
  LanguageDescription.of({ name: "Markdown", alias: ["md"], extensions: ["md", "markdown", "mkd"], load: () => import("@codemirror/lang-markdown").then((m) => m.markdown()) }),
  LanguageDescription.of({ name: "HTTP", extensions: ["http", "rest"], load: async () => new LanguageSupport(StreamLanguage.define((await import("@codemirror/legacy-modes/mode/http")).http)) }),
  LanguageDescription.of({ name: "Shell", alias: ["sh", "bash", "zsh"], extensions: ["sh", "bash", "zsh"], load: async () => new LanguageSupport(StreamLanguage.define((await import("@codemirror/legacy-modes/mode/shell")).shell)) }),
  LanguageDescription.of({ name: "Groovy", extensions: ["gradle"], load: async () => new LanguageSupport(StreamLanguage.define((await import("@codemirror/legacy-modes/mode/groovy")).groovy)) }),
  LanguageDescription.of({ name: "Kotlin", filename: /\.gradle\.kts$/, load: async () => new LanguageSupport(StreamLanguage.define((await import("@codemirror/legacy-modes/mode/clike")).kotlin)) }),
  LanguageDescription.of({ name: "diff", alias: ["patch"], extensions: ["diff", "patch"], load: async () => new LanguageSupport(StreamLanguage.define((await import("@codemirror/legacy-modes/mode/diff")).diff)) }),
  LanguageDescription.of({ name: "Properties files", alias: ["ini", "properties"], extensions: ["properties", "ini", "env"], load: async () => new LanguageSupport((await import("./core/cm/properties")).propertiesLanguage) }),
  LanguageDescription.of({ name: "TOML", extensions: ["toml"], load: async () => new LanguageSupport(StreamLanguage.define((await import("./core/cm/toml")).tomlParser)) }),
];
