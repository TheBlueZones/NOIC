import { documentSynced } from "@/editor/api";
import { countMatches, findNext, findPrevious, replaceAll, setQuery } from "@/editor/core/cm/find";
import { useFindOptions } from "@/editor/core/view/FindBar";
import { clearHighlights, gotoHighlightedUsage, highlightedUsageRanges, highlightUsages } from "@/editor/lsp/navigation";
import { adjacentBookmark, bookmarkAt, bookmarkByMnemonic, createList, fileBookmarksInList, isMnemonic, pathBookmarkAt,
  toggleBookmark, toggleMnemonic, togglePathBookmarks, updateBookmarkData, updateBookmarks, useBookmarks, validateListName } from "@/features/search/bookmarks/store";
import { charAround } from "@/platform/codePoints";
import { streamSearch } from "@/platform/textSearch";
import { call, commands } from "@/platform/ipc";
import { maybeEditorService } from "@/workbench/contributions";
import { editorFor, editorState, offset, point, reveal, visibleEditor } from "./editor";
import { cancellable, check, command, fail, page, pagination, until, type Context } from "./protocol";

const IDENTIFIER_CHAR = /[\p{L}\p{Nl}\p{Nd}\p{Mn}\p{Mc}\p{Pc}\p{Sc}]/u;

function wordAtCaret(backwards:boolean) {
  return command("trusted",{...point,line:"positive?"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    if(p.line!==undefined) {
      const pos=offset(h,p.line,p.column??1);
      h.view.dispatch({selection:{anchor:pos}});
    }
    const {state}=h.view;
    let {from,to}=state.selection.main;
    if(from===to){
      const line=state.doc.lineAt(from);
      let start=from-line.from, end=start;
      while(start>0 && IDENTIFIER_CHAR.test(charAround(line.text,start-1))) start--;
      while(end<line.length && IDENTIFIER_CHAR.test(charAround(line.text,end))) end++;
      from=line.from+start;
      to=line.from+end;
    }
    if(from===to || to-from>=2000) fail("no_target","No word at the selected caret");
    const query=state.sliceDoc(from,to);
    const opts={search:query,caseSensitive:true,wholeWord:false,regexp:false,replace:""};
    useFindOptions.setState({search:query,caseSensitive:true,wholeWord:false,regexp:false,context:"any"});
    setQuery(h.view,opts);
    const found=backwards ? findPrevious(h.view) : findNext(h.view);
    const {total,current,capped}=countMatches(h.view.state);
    if(!found) fail("no_target","Word not found in this document");
    return {query,found,total,current,capped,...editorState()};
  });
}

function stepHighlightedUsage(dir:1|-1){
  return command("trusted",{path:"string"},async(ctx,{path})=>{
    const h=await editorFor(ctx,path);
    const before=h.view.state.selection.main.head;
    if(!gotoHighlightedUsage(h.view,dir)) fail("no_target","Fewer than two highlighted usages at the caret");
    if(visibleEditor()!==h || h.view.state.selection.main.head===before) fail("not_applied","Caret did not move to another highlighted usage");
    return {...editorState(),changed:true};
  });
}

function scope(ctx:Context){
  const data=useBookmarks.getState();
  if (!ctx.project || data.scope!==ctx.project) fail("not_ready","Project bookmarks have not loaded");
  return data;
}
function named(mnemonic:string){
  if(!isMnemonic(mnemonic)) fail("invalid_arguments","Expected one 0–9 or A–Z mnemonic");
  return mnemonic;
}
const findInput={query:"string",caseSensitive:"boolean?",wholeWord:"boolean?"} as const;
const fileFind={...findInput,path:"string"} as const;
function options(p:{query:string;wholeWord?:boolean;caseSensitive?:boolean;replacement?:string}) {
  return {search:p.query,wholeWord:p.wholeWord??false,caseSensitive:p.caseSensitive??false,regexp:false,replace:p.replacement??""};
}
function findInFile(backwards:boolean,includeCurrent:boolean) {
  return command("trusted",fileFind,async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    setQuery(h.view,options(p));
    const found=backwards ? findPrevious(h.view) : findNext(h.view,{includeCurrent});
    const {total,current,capped}=countMatches(h.view.state);
    return {found,total,current,capped,...editorState()};
  });
}
async function projectSearch(ctx:Context,p:{query:string;caseSensitive?:boolean;wholeWord?:boolean;offset?:number;limit?:number;directory?:string}){
    const records:{path:string;line:number;column:number;endColumn:number}[]=[];
    const summary=await cancellable(ctx,id=>streamSearch(id,{pattern:p.query,caseSensitive:p.caseSensitive??false,wholeWord:p.wholeWord??false,
      isRegex:false,scope:p.directory ? {kind:"directory",path:p.directory} : {kind:"project"},maxMatches:2000,include:[],exclude:["**/.*/**","**/.*","**/*.pem","**/*.p12","**/*.key","**/settings.xml","**/gradle.properties","**/application-secrets.*"],skipLargeFiles:true},file=>{
        if(!file.path.startsWith(ctx.project+"/") || /\/\.|\/(?:id_rsa|id_ed25519|secrets|credentials|settings\.xml|gradle\.properties|application-secrets\.\w+)$|\.(?:pem|key|p12|pfx|jks|keystore)$/i.test(file.path.slice(ctx.project!.length))) return;
        for(const match of file.matches) for(const [start,end] of match.ranges)
          records.push({path:file.path,line:match.line+1,column:match.textOffset+start+1,endColumn:match.textOffset+end+1});
      }));
    if(!summary || summary.cancelled) fail("not_applied","Search did not complete");
    return {...page(records,p.offset,p.limit),limitHit:summary.limitHit,elapsedMs:summary.elapsedMs};
  }
export const searchCommands={
  "find.inFile":findInFile(false,true),
  "find.next":findInFile(false,false),
  "find.previous":findInFile(true,false),
  "find.wordAtCaret":wordAtCaret(false),
  "find.previousWordAtCaret":wordAtCaret(true),
  "find.highlightUsages":command("trusted",{...point,line:"positive?",clear:"boolean?"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    if(p.line!==undefined) h.view.dispatch({selection:{anchor:offset(h,p.line,p.column??1)}});
    if(p.clear){
      clearHighlights(h.view);
      return {path:p.path,sticky:false,count:0};
    }
    const before=highlightedUsageRanges(h.view.state);
    highlightUsages(h.view);
    const after=await until(ctx,wake=>{
      const timer=setInterval(wake,25);
      return ()=>clearInterval(timer);
    },()=>{
      if(visibleEditor()!==h) fail("target_changed","Active editor changed");
      const cur=highlightedUsageRanges(h.view.state);
      if(cur.ranges!==before.ranges || cur.sticky!==before.sticky) return cur;
    });
    return {path:p.path,sticky:after.sticky,count:after.ranges.length,
      lines:[...new Set(after.ranges.map(r=>h.view.state.doc.lineAt(r.from).number))]};
  }),
  "navigate.nextHighlightedUsage":stepHighlightedUsage(1),
  "navigate.prevHighlightedUsage":stepHighlightedUsage(-1),
  "find.replaceInFile":command("edit",{...fileFind,replacement:"text",expectedCount:"positive"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    if(h.ctx.virtual || h.ctx.readOnly || h.view.state.readOnly) fail("forbidden","Read-only document");
    setQuery(h.view,options(p));
    const {total,capped}=countMatches(h.view.state);
    if(capped || total!==p.expectedCount) fail("conflict","Check the current match count before replacing",{total,capped});
    if(total*p.replacement.length>4000000) fail("invalid_arguments","Replacement too large");
    const before=h.view.state.doc;
    if(!replaceAll(h.view)) fail("not_applied","No occurrences replaced");
    await h.view.state.facet(documentSynced)?.();
    if(visibleEditor()!==h || before.eq(h.view.state.doc)) fail("not_applied","No text change observed");
    return {...editorState(),changed:true,remaining:countMatches(h.view.state).total};
  }),
  "find.inPath":command("trusted",{...findInput,...pagination,directory:"string?"},projectSearch),
  "project.findInFolder":command("trusted",{...findInput,...pagination,directory:"string"},projectSearch),
  "navigate.bookmarks":command("trusted",pagination,(ctx,p)=>{
    const {lists,defaultList,items}=scope(ctx);
    return {lists:lists.map(({id,name})=>({id,name})),defaultList,...page(items.filter(b=>b.path.startsWith(ctx.project+"/")).map(b=>({path:b.path,line:b.line+1,mnemonic:b.mnemonic,list:b.list})),p.offset,p.limit)};
  }),
  "navigate.bookmark":command("trusted",{path:"string",line:"positive",mnemonic:"string?"},async(ctx,p)=>{
    const h=await editorFor(ctx,p.path);
    offset(h,p.line,1);
    const line=p.line-1, text=h.view.state.doc.line(p.line).text;
    const {items}=scope(ctx);
    const prior=bookmarkAt(items,p.path,line);
    if(p.mnemonic){
      const mnemonic=named(p.mnemonic);
      const existing=bookmarkByMnemonic(items,mnemonic);
      if(existing && existing!==prior) fail("conflict","Bookmark number is already assigned");
      updateBookmarks(list=>toggleMnemonic(list,p.path,line,text,mnemonic));
    } else updateBookmarks(list=>toggleBookmark(list,p.path,line,text));
    const after=bookmarkAt(scope(ctx).items,p.path,line);
    if(prior===after) fail("not_applied","Bookmark state did not change");
    return {path:p.path,line:p.line,present:!!after,mnemonic:after?.mnemonic};
  }),
  "navigate.bookmarkGo":command("trusted",{mnemonic:"string?",direction:"string?"},async(ctx,{mnemonic,direction})=>{
    if((!!mnemonic===!!direction) || (direction && !["next","previous"].includes(direction))) fail("invalid_arguments","Select a mnemonic or direction");
    const {items}=scope(ctx), editor=editorState().editor;
    const target=mnemonic ? bookmarkByMnemonic(items,named(mnemonic)) : adjacentBookmark(items,editor?.path,(editor?.line??0)-1,direction==="next"?1:-1);
    if(!target) fail("no_target","Bookmark not found");
    if(!target.path.startsWith(ctx.project+"/") || /\/\./.test(target.path.slice(ctx.project!.length)) || await call(commands.fsCanonicalize(target.path))!==target.path) fail("forbidden","Bookmark is not a local project file");
    check(ctx,"trusted");
    return reveal(ctx,target.path,{line:target.line+1});
  }),
  "bookmarks.toggleFileBookmark":command("trusted",{path:"string"},(ctx,{path})=>{
    const previous=!!pathBookmarkAt(scope(ctx).paths,path);
    updateBookmarkData(data=>togglePathBookmarks(data,[{path,dir:false}]));
    const present=!!pathBookmarkAt(scope(ctx).paths,path);
    if(present===previous) fail("not_applied","File bookmark did not change");
    return {path,present};
  }),
  "bookmarks.newList":command("trusted",{name:"string"},(ctx,{name})=>{
    const invalid=validateListName(scope(ctx).lists,name);
    if(invalid) fail("invalid_arguments",invalid);
    const next=createList(scope(ctx),name);
    updateBookmarkData(()=>next.data);
    return scope(ctx).lists.find(list=>list.id===next.id) ?? fail("not_applied","List not created");
  }),
  "bookmarks.bookmarkOpenTabs":command("trusted",{name:"string"},(ctx,{name})=>{
    const data=scope(ctx);
    const invalid=validateListName(data.lists,name);
    if(invalid) fail("invalid_arguments",invalid);
    const open=(maybeEditorService()?.openPaths?.()??[]).filter(p=>p.startsWith(ctx.project+"/") && !/\/\./.test(p.slice(ctx.project!.length)));
    if(!open.length) fail("no_target","No local project file tabs are open");
    const created=createList(data,name);
    const updated=fileBookmarksInList(created.data,open,created.id);
    updateBookmarkData(()=>updated);
    const list=scope(ctx).lists.find(l=>l.id===created.id);
    if(!list) fail("not_applied","Bookmark list was not created");
    return {id:list.id,name:list.name,paths:open};
  }),
};
