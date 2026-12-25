import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { commands, Location } from "@/platform/ipc";

const { lspGoto, navIndexDefinitions, fsReadText } = vi.hoisted(() => ({
  lspGoto: vi.fn<typeof commands.lspGoto>(),
  navIndexDefinitions: vi.fn<typeof commands.navIndexDefinitions>(),
  fsReadText: vi.fn<typeof commands.fsReadText>(async () => ({
    status: "error" as const,
    error: { kind: "notFound" as const, message: "not found" },
  })),
}));
vi.mock("@/platform/ipc", async (orig) => {
  const real = await orig<typeof import("@/platform/ipc")>();
  return {
    ...real,
    isTauri: () => true,
    commands: { ...real.commands, lspGoto, navIndexDefinitions, fsReadText },
  };
});
vi.mock("@tauri-apps/api/core", async (orig) => ({
  ...(await orig<object>()),
  Channel: class {
    onmessage = () => {};
  },
}));

const { gotoTargets } = await import("./navigation");
const { lspDoc } = await import("./lsp");
const { closePopup } = await import("./popupStore");
const { provideEditorService } = await import("@/workbench/contributions");
const openFile = vi.fn(async () => {});
provideEditorService({ openFile } as never);

const span = (line: number, col: number) => ({ start: { line, col }, end: { line, col } });
const at = (path: string, line: number): Location => ({ path, range: span(line, 0) });

let view: EditorView;
/** Opens `text` and keeps it; returns the offset of the `occurrence`-th `name` in it. */
const openAt = (text: string, name: string, occurrence = 0) => {
  view?.destroy();
  view = new EditorView({
    state: EditorState.create({
      doc: text,
      extensions: [lspDoc.of({ doc: 1, path: "/p/Child.java", language: "java", uiMode: null, readOnly: false })],
    }),
    parent: document.body,
  });
  let from = -1;
  for (let i = 0; i <= occurrence; i++) from = text.indexOf(name, from + 1);
  view.dispatch({ selection: { anchor: from + 1 } });
};

beforeEach(() => {
  vi.clearAllMocks();
  lspGoto.mockResolvedValue({ status: "ok", data: [at("/library/src/dep/Base.java", 3)] });
  navIndexDefinitions.mockResolvedValue({ status: "ok",data: [{path:"/unrelated/Base.java",range:span(1,3),name:"Base",kind:"class",container:null}] } as never);
});
afterEach(() => {
  closePopup();
  view?.destroy();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

describe("definitions in linked Java modules",()=>{
  it.each(["import dep.Base;\nclass Child extends Base {}", "import dep.Base;\nclass Child { Base base; }"])("prefers the language server's location to same-name classes in other roots: %s",async source=>{
    openAt(source,"Base",1);
    await gotoTargets(view,"definition");
    expect(openFile).toHaveBeenCalledWith("/library/src/dep/Base.java",{selection:{line:3,col:0},focus:true});
    expect(openFile).toHaveBeenCalledTimes(1);
  });
});
