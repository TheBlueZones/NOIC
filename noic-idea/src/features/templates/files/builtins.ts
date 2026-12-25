/** Built-in file templates for the "New ▸" menu, with the includes and code templates they `#parse`. */
import type { FileTemplate, TemplateFragment } from "./model";

/** Includes tab: fragments file templates pull in with `#parse("…")`. */
export const BUILTIN_INCLUDES: readonly TemplateFragment[] = [{ name: "File Header", body: "" }];

/** Code tab: the members the built-in test templates generate. */
export const BUILTIN_CODE_TEMPLATES: readonly TemplateFragment[] = [
  {
    name: "JUnit5 Test Method",
    description: "Java Class › JUnit 5 Test",
    body: "@Test\nvoid test() {\n    $END$\n}\n",
  },
];

export const BUILTIN_FILE_TEMPLATES: readonly FileTemplate[] = [
  {
    id: "file",
    name: "File",
    icon: "file",
    extension: "",
    nameStyle: "asis",
    kinds: [{ id: "file", label: "File", body: "$END$" }],
  },
  {
    id: "java",
    name: "Java Class",
    icon: "class",
    extension: "java",
    nameStyle: "pascal",
    packageStyle: "jvm",
    dottedPackages: true,
    kinds: [
      {
        id: "class",
        label: "Class",
        icon: "class",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic class $NAME$ {\n    $END$\n}\n',
      },
      {
        id: "interface",
        label: "Interface",
        icon: "interface",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic interface $NAME$ {\n    $END$\n}\n',
      },
      {
        id: "enum",
        label: "Enum",
        icon: "enum",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic enum $NAME$ {\n    $END$\n}\n',
      },
      {
        id: "record",
        label: "Record",
        icon: "record",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic record $NAME$($END$) {\n}\n',
      },
      {
        id: "annotation",
        label: "Annotation",
        icon: "annotation",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic @interface $NAME$ {\n    $END$\n}\n',
      },
      {
        id: "exception",
        label: "Exception",
        icon: "exception",
        body: 'package $PACKAGE$;\n\n#parse("File Header")\npublic class $NAME$ extends java.lang.Exception {\n    $END$\n}\n',
      },
      {
        id: "test",
        label: "JUnit 5 Test",
        icon: "jvm-test",
        body: 'package $PACKAGE$;\n\nimport org.junit.jupiter.api.Test;\n\nimport static org.junit.jupiter.api.Assertions.*;\n\n#parse("File Header")\nclass $NAME$ {\n\n    #parse("JUnit5 Test Method")\n}\n',
      },
    ],
  },
  {
    id: "html",
    name: "HTML File",
    icon: "file-html",
    extension: "html",
    nameStyle: "asis",
    kinds: [
      {
        id: "html5",
        label: "HTML 5 file",
        body: '<!doctype html>\n<html lang="en">\n<head>\n  <meta charset="UTF-8">\n  <meta name="viewport" content="width=device-width, initial-scale=1">\n  <title>$NAME$</title>\n</head>\n<body>\n$END$\n</body>\n</html>\n',
      },
      { id: "fragment", label: "Fragment", body: "$END$\n" },
    ],
  },
  {
    id: "markdown",
    name: "Markdown File",
    icon: "file-md",
    extension: "md",
    nameStyle: "asis",
    kinds: [{ id: "md", label: "Markdown file", body: "# $NAME$\n\n$END$\n" }],
  },
  {id:"xml",name:"XML File",icon:"file",extension:"xml",nameStyle:"asis",kinds:[{id:"xml",label:"XML File",body:"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n$END$\n"}]},
  {id:"sql",name:"SQL File",icon:"file",extension:"sql",nameStyle:"asis",kinds:[{id:"sql",label:"SQL File",body:"$END$\n"}]},
  {id:"properties",name:"Properties File",icon:"file",extension:"properties",nameStyle:"asis",kinds:[{id:"properties",label:"Properties File",body:"$END$\n"}]},
  {id:"http",name:"HTTP Request",icon:"file",extension:"http",nameStyle:"asis",kinds:[{id:"http",label:"HTTP Request",body:"$END$\n"}]},
  {
    id: "json",
    name: "JSON File",
    icon: "file-json",
    extension: "json",
    nameStyle: "asis",
    kinds: [{ id: "json", label: "JSON file", body: "{\n  $END$\n}\n" }],
  },
  {
    id: "yaml",
    name: "YAML File",
    icon: "file-yaml",
    extension: "yaml",
    nameStyle: "asis",
    kinds: [{ id: "yaml", label: "YAML file", body: "$END$\n" }],
  },
  {
    id: "toml",
    name: "TOML File",
    icon: "file-toml",
    extension: "toml",
    nameStyle: "asis",
    kinds: [{ id: "toml", label: "TOML file", body: "$END$\n" }],
  },
  {
    id: "shell",
    name: "Shell Script",
    icon: "file-shell",
    extension: "sh",
    nameStyle: "asis",
    kinds: [
      { id: "bash", label: "Bash script", body: "#!/usr/bin/env bash\nset -euo pipefail\n\n$END$\n" },
      { id: "sh", label: "POSIX sh script", body: "#!/bin/sh\n\n$END$\n" },
      { id: "zsh", label: "Zsh script", body: "#!/usr/bin/env zsh\n\n$END$\n", extension: "zsh" },
    ],
  },
  {
    id: "dockerfile",
    name: "Dockerfile",
    icon: "file-docker",
    extension: "",
    nameStyle: "asis",
    defaultName: "Dockerfile",
    kinds: [{ id: "dockerfile", label: "Dockerfile", body: "FROM $END$\n" }],
  },
  {
    id: "editorconfig",
    name: "EditorConfig File",
    icon: "file-config",
    extension: "",
    nameStyle: "asis",
    defaultName: ".editorconfig",
    kinds: [
      {
        id: "default",
        label: "Default properties",
        body: "root = true\n\n[*]\ncharset = utf-8\nend_of_line = lf\nindent_style = space\nindent_size = 4\ninsert_final_newline = true\ntrim_trailing_whitespace = true\n$END$",
      },
      { id: "root", label: "Root only", body: "root = true\n\n[*]\n$END$\n" },
    ],
  },
  {
    id: "gitignore",
    name: ".gitignore File",
    icon: "file-git",
    extension: "",
    nameStyle: "asis",
    defaultName: ".gitignore",
    kinds: [{ id: "gitignore", label: ".gitignore file", body: "$END$\n" }],
  },
  {
    id: "tomcat-context",
    name: "Tomcat Context Descriptor",
    icon: "file-config",
    extension: "xml",
    nameStyle: "asis",
    defaultName: "context",
    kinds: [
      {
        id: "context",
        label: "Tomcat Context Descriptor (context.xml)",
        body: '<?xml version="1.0" encoding="UTF-8"?>\n<Context antiJARLocking="true" path="$END$">\n</Context>\n',
      },
    ],
  },
];
