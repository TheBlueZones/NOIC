import {reopenEnabled,useSession} from "@/features/welcome/session";
import {ZOOM_LIMITS} from "@/platform/zoom";
import {nextZoom} from "@/features/settings/appearanceRuntime";
import {executeActionOrThrow} from "@/platform/actions";
import { commands, call } from "@/platform/ipc";
import { useProject } from "@/platform/project";
import { themeChoices } from "@/platform/themes";
import { currentTheme, currentThemeChoice, currentThemeId, setTheme, useThemeOverride, windowBackgroundHex } from "@/workbench/theme";
import { command, fail, rendered, type Context } from "./protocol";
import { visibleEditor } from "./editor";

function windowColors() {
  const root = document.documentElement;
  const handle = visibleEditor();
  const settings = useProject.getState().settings;
  const ui = {
    configured: settings?.appearance?.theme ?? null,
    syncWithOs: settings?.appearance?.syncWithOs ?? null,
    resolved: currentThemeChoice(),
    kind: root.dataset.theme ?? null,
    colorTheme: root.dataset.colorTheme ?? null,
    highContrast: root.dataset.contrast === "high",
    frame: windowBackgroundHex(),
    foreground: getComputedStyle(document.body).color,
    editorScheme: settings?.editor?.colorScheme ?? null,
  };
  if (!handle) return { ...ui, editor: null };
  const { view, ctx } = handle;
  const box = view.scrollDOM.getBoundingClientRect();
  const content = getComputedStyle(view.contentDOM);
  const background = [view.contentDOM,view.scrollDOM,view.dom,view.dom.parentElement]
    .map(node => node && getComputedStyle(node).backgroundColor)
    .find(c => !!c && c !== "transparent" && c !== "rgba(0, 0, 0, 0)");
  const tokens = new Set<string>();
  let lines = 0;
  for (const line of view.contentDOM.querySelectorAll<HTMLElement>(".cm-line")) {
    const bounds = line.getBoundingClientRect();
    if (!bounds.width || !bounds.height || bounds.bottom <= box.top || bounds.top >= box.bottom || !line.textContent?.trim()) continue;
    lines++;
    for (const token of line.querySelectorAll("span")) if (token.textContent?.trim()) tokens.add(getComputedStyle(token).color);
  }
  return { ...ui, editor: { language: ctx.language, background: background ?? null, foreground: content.color,
    caret: content.caretColor, tokenColors: [...tokens], visibleNonemptyLines: lines, width: box.width, height: box.height } };
}

const choices = () => themeChoices().map(({id, label, kind, origin})=>({id,label,kind,origin}));
async function applyTheme(ctx: Context, value: string) {
  const target = choices().find(t => t.id === value || t.label.toLowerCase() === value.toLowerCase());
  if (!target) fail("invalid_arguments", "Unknown theme; use settings themes");
  const previous = currentThemeChoice();
  await setTheme(target.id);
  // The UI intentionally retains a session preview on write failure. It is not a persisted receipt.
  const saved = (await commands.settingsGet()).appearance;
  if (saved.theme !== target.id || saved.syncWithOs || useThemeOverride.getState().theme !== null)
    fail("not_applied", "Theme was not persisted");
  return rendered(ctx, () => {
    const colors = windowColors();
    if (colors.resolved !== target.id || colors.kind !== target.kind || !colors.frame) return;
    if (!target.origin && (colors.colorTheme ?? (colors.highContrast ? "dark-hc" : colors.kind)) !== currentThemeId()) return;
    return { previous, persisted: true, ...colors };
  });
}

/** Only inert display preferences. Do not serialize Settings: it includes paths, commands and authentication. */
function displaySettings(settings:Awaited<ReturnType<typeof commands.settingsGet>>) {
  const values = new Map<string, string | number | boolean | null>();
  for (const [group, section] of [["appearance", settings.appearance], ["editor", settings.editor]] as const) {
    for (const [key, value] of Object.entries(section)) if (typeof value === "boolean") values.set(`${group}.${key}`, value);
  }
  for (const key of ["theme","locale","uiFontSize","accent"] as const) values.set(`appearance.${key}`,settings.appearance[key]);
  for (const key of ["tabSize","fontSize","fontFamily","colorScheme"] as const) values.set(`editor.${key}`,settings.editor[key]);
  values.set("general.reopenLastProject",reopenEnabled(settings,useSession.getState().reopenPref));
  values.set("appearance.zoom",settings.appearance.zoom);
  values.set("keymap",settings.keymap);
  return values;
}
const bounds: Record<string, [number,number]> = { "editor.tabSize": [1,16], "editor.fontSize": [6,72], "appearance.uiFontSize": [8,32], "appearance.zoom":[ZOOM_LIMITS.min,ZOOM_LIMITS.max] };
const readonly = new Set(["editor.formatOnSave", "editor.inlineCompletion", "appearance.settingsInSeparateWindow"]);

function zoom(id:"view.zoomIn"|"view.zoomOut"|"view.resetZoom") {
  return command("window",{},async ctx=>{
    const before=(await commands.settingsGet()).appearance.zoom;
    const target=id==="view.resetZoom" ? 100 : nextZoom(before,id==="view.zoomIn"?1:-1);
    const width=window.innerWidth;
    await executeActionOrThrow(id);
    const actual=(await commands.settingsGet()).appearance.zoom;
    if(target!==actual) fail("not_applied","Zoom was not persisted");
    return rendered(ctx,()=>{
      if(target!==before && width===window.innerWidth) return;
      return {previous:before,zoom:actual,persisted:true,viewport:window.innerWidth};
    });
  });
}

export const appearanceCommands = {
  "view.toggleTheme":command("window",{},ctx=>applyTheme(ctx,currentTheme()==="dark"?"light":"dark")),
  "view.zoomIn":zoom("view.zoomIn"),
  "view.zoomOut":zoom("view.zoomOut"),
  "view.resetZoom":zoom("view.resetZoom"),
  "settings.themes": command("window",{},choices),
  "settings.colors": command("window",{},windowColors),
  "settings.theme": command("window",{theme:"string"},(ctx,{theme}) => applyTheme(ctx,theme)),
  "settings.keys":command("window",{},async()=>{
    const values=displaySettings(await commands.settingsGet());
    return [...values].sort(([a],[b])=>a.localeCompare(b)).map(([key,value])=>({
      key,value,type:key in bounds ? "integer" : typeof value,
      writable:key==="appearance.theme" || Object.hasOwn(bounds,key) || (typeof value==="boolean" && !readonly.has(key)),
      ...(Object.hasOwn(bounds,key) && {min:bounds[key]![0],max:bounds[key]![1]}),
      ...(key==="appearance.theme" && {choices:"settings.themes"}),
    }));
  }),
  "settings.get": command("window",{key:"string?"},async (_, {key}) => {
    const values = displaySettings(await commands.settingsGet());
    if (!key) return Object.fromEntries(values);
    if (!values.has(key)) fail("forbidden", "Not an exposed display preference");
    return {key,value:values.get(key)};
  }),
  "settings.set": command("window",{key:"string",value:"scalar"},async (ctx,{key,value}) => {
    if (key === "appearance.theme" && typeof value === "string") return applyTheme(ctx,value);
    const previous = displaySettings(await commands.settingsGet()).get(key);
    const range = Object.hasOwn(bounds,key) ? bounds[key] : null;
    if (!range && (typeof previous !== "boolean" || readonly.has(key))) fail("forbidden", "Not a writable display preference");
    if (range ? typeof value !== "number" || !Number.isInteger(value) || value < range[0] || value > range[1] : typeof value !== "boolean")
      fail("invalid_arguments",range ? `Expected ${range[0]}..${range[1]}` : "Expected true or false");
    const settings = await call(commands.settingsSet("global",key,JSON.stringify(value)));
    useProject.setState({settings});
    const saved = displaySettings(await commands.settingsGet()).get(key);
    if (saved !== value) fail("not_applied", "Preference overridden by project settings");
    return {key, previous, value:saved, persisted:true};
  }),
};
