import { Text } from "@codemirror/state";
import { javaLanguage } from "@codemirror/lang-java";
import { xmlLanguage } from "@codemirror/lang-xml";
import { describe, expect, it } from "vitest";
import { mapperAt, matchedMethods } from "./mapper";

const java = "package shop.orders; public interface Catalog { String name(int id); String name(long id); }";
const xml = '<mapper namespace="shop.orders.Catalog">\n<!-- <select id="name"> -->\n<select id="name">SELECT name FROM t</select>\n</mapper>';
const text = (source:string)=>Text.of(source.split("\n"));

describe("MyBatis navigation by interface and statement",()=>{
  it("returns both overloaded declarations, not the SQL or a same-name class in another package",()=>{
    const tree=xmlLanguage.parser.parse(xml);
    const ref=mapperAt(text(xml),tree,xml.lastIndexOf('"name"')+1)!;
    expect(ref).toMatchObject({namespace:"shop.orders.Catalog",method:"name",source:"xml"});
    expect(matchedMethods(javaLanguage.parser.parse(java),text(java),ref).map(r=>r.from)).toEqual([java.indexOf("name"),java.lastIndexOf("name")]);
    const other=java.replace("shop.orders","shop.sales");
    expect(matchedMethods(javaLanguage.parser.parse(other),text(other),ref)).toEqual([]);
    expect(mapperAt(text(xml),tree,xml.indexOf('"name"')+1)).toBeNull();
    expect(mapperAt(text(xml),tree,xml.lastIndexOf("name"))).toBeNull();
  });
  it("does not interpret parameters, comments, nested tokens or non-mapper XML as declarations",()=>{
    const tree=javaLanguage.parser.parse(java);
    const ref=mapperAt(text(java),tree,java.indexOf("name"))!;
    expect(ref).toMatchObject({source:"java",method:"name"});
    expect(mapperAt(text(java),tree,java.indexOf(" id")+1)).toBeNull();
    expect(matchedMethods(xmlLanguage.parser.parse(xml),text(xml),ref)).toEqual([expect.objectContaining({from:xml.lastIndexOf('"name"')+1})]);
    for (const doc of [xml.replaceAll("mapper","project"),xml.replace("Catalog","Other"),xml.replaceAll("select","resultMap"),xml.replace("shop.orders","../outside")])
      expect(matchedMethods(xmlLanguage.parser.parse(doc),text(doc),ref)).toEqual([]);
  });
});
