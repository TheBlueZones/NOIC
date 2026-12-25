import { Text } from "@codemirror/state";
import type { SyntaxNode, Tree } from "@lezer/common";
import { editorsFor, offsetToPos } from "@/editor/api";
import { call, commands, type Location } from "@/platform/ipc";
import { useProject } from "@/platform/project";

interface MapperRef { from:number; to:number; namespace:string; method:string; source:"java"|"xml" }
const statements = new Set(["select", "insert", "update", "delete"]);
const value = (text:Text, node:SyntaxNode|null) => node ? text.sliceString(node.from,node.to) : "";
function attr(text:Text, tag:SyntaxNode, name:string) {
  return tag.getChildren("Attribute").find(a=>value(text, a.getChild("AttributeName"))===name)?.getChild("AttributeValue");
}

/** MyBatis keys are namespace + id, not substrings or SQL table names. */
function xmlRef(text: Text, statement: SyntaxNode | null): MapperRef | null {
  const tag = statement?.getChild("OpenTag") ?? statement?.getChild("SelfClosingTag");
  if (!tag || !statements.has(value(text,tag.getChild("TagName")))) return null;
  const mapper=statement?.parent;
  const root=mapper?.getChild("OpenTag");
  if (!root || mapper?.parent?.name!=="Document" || value(text,root.getChild("TagName"))!=="mapper") return null;
  const ns=attr(text,root,"namespace"), id=attr(text,tag,"id");
  if (!ns || !id || id.to-id.from<3) return null;
  const namespace=text.sliceString(ns.from+1,ns.to-1);
  if (!/^[$_\p{ID_Start}][$_\p{ID_Continue}]*(?:\.[$_\p{ID_Start}][$_\p{ID_Continue}]*)*$/u.test(namespace)) return null;
  return {source:"xml",namespace,method:text.sliceString(id.from+1,id.to-1),from:id.from+1,to:id.to-1};
}
function javaRef(text:Text, method:SyntaxNode|null): MapperRef | null {
  const owner=method?.parent?.parent;
  if (owner?.name!=="InterfaceDeclaration" || owner.parent?.name!=="Program") return null;
  const id=method?.getChild("Definition"), type=owner.getChild("Definition");
  if (!id || !type) return null;
  const pkg=owner.parent.getChild("PackageDeclaration");
  const prefix=pkg ? value(text,pkg.getChild("ScopedIdentifier") ?? pkg.getChild("Identifier")) : "";
  const namespace=(prefix ? prefix+"." : "")+value(text,type);
  return {source:"java",namespace,method:value(text,id),from:id.from,to:id.to};
}
export function mapperAt(text:Text, tree:Tree, position:number): MapperRef | null {
  const leaf=tree.resolveInner(position,1);
  const ref=leaf.name==="Definition" && leaf.parent?.name==="MethodDeclaration" ? javaRef(text,leaf.parent)
    : leaf.name==="AttributeValue" ? xmlRef(text,leaf.parent?.parent?.parent ?? null) : null;
  return ref && ref.from<=position && position<ref.to ? ref : null;
}
export function matchedMethods(tree:Tree, text:Text, ref:MapperRef) {
  const root=tree.topNode;
  const candidates=ref.source==="java"
    ? root.getChild("Element")?.getChildren("Element").map(n=>xmlRef(text,n)) ?? []
    : root.getChildren("InterfaceDeclaration").flatMap(t=>t.getChild("InterfaceBody")?.getChildren("MethodDeclaration").map(n=>javaRef(text,n)) ?? []);
  return candidates.filter((r):r is MapperRef=>!!r && r.namespace===ref.namespace && r.method===ref.method);
}

/** Use the project file index to narrow candidates, then validate both syntax trees. */
export async function mapperDestinations(ref: MapperRef): Promise<Location[]> {
  const root=useProject.getState().project?.root;
  if (!root) return [];
  const name=ref.namespace.slice(ref.namespace.lastIndexOf(".")+1);
  const xml=ref.source==="java";
  const paths=await call(commands.findFilesNamed(name+(xml ? ".xml" : ".java")));
  if (!paths.length) return [];
  const parser=xml ? (await import("@codemirror/lang-xml")).xmlLanguage.parser : (await import("@codemirror/lang-java")).javaLanguage.parser;
  const found:Location[]=[];
  for (const candidate of paths) {
    if (root!==useProject.getState().project?.root) return [];
    const path=await call(commands.fsCanonicalize(candidate));
    if (!path.startsWith(root+"/") || path!==candidate || path.slice(root.length).includes("/.")) continue;
    const text=editorsFor(path)[0]?.view.state.doc ?? Text.of((await call(commands.fsReadText(path))).split(/\r?\n/));
    for (const other of matchedMethods(parser.parse(text.toString()),text,ref))
      found.push({path,range:{start:offsetToPos(text,other.from),end:offsetToPos(text,other.to)}});
  }
  return found;
}
