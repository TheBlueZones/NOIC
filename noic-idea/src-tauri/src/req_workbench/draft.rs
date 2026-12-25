//! Pillar 5 (part 2): Offline HTTP & Dubbo request draft generator.
//!
//! Strictly offline: inspects parsed Spring HTTP mappings and Dubbo service/interface methods
//! plus DTO classes inside the workspace to produce viewable & copyable drafts.
//! Unknown types or unresolved fields are explicitly annotated; NEVER sends any network request.

use super::java_ast::{self, ParsedParam};
use super::java_nav::{IndexedMethod, WorkspaceJavaGraph, http_route_summary, is_dubbo_entry, is_http_controller_method};
use super::types::InterfaceDraft;
use serde_json::{Map, Value};
use std::collections::HashSet;

const OFFLINE_NOTICE: &str = "纯离线请求草稿（仅基于本地源码静态解析生成，绝不自动发起任何网络或 RPC 请求；未知字段已标注请人工补齐）";

/// Generates an offline HTTP or Dubbo request draft for `signature` if parseable.
pub fn generate_interface_draft(graph: &WorkspaceJavaGraph, signature: &str) -> Result<InterfaceDraft, String> {
    let Some(m) = graph.methods_by_sig.get(signature) else {
        return Err(format!("在工作区 Java 索引中未找到方法: {signature}"));
    };
    if is_http_controller_method(m) {
        return Ok(build_http_draft(graph, m));
    }
    if is_dubbo_entry(m) || m.owner_kind == "interface" {
        return Ok(build_dubbo_draft(graph, m));
    }
    Err(format!(
        "方法 `{signature}` 未检测到 Spring HTTP 映射或 Dubbo/接口定义，无法生成接口草稿"
    ))
}

fn build_http_draft(graph: &WorkspaceJavaGraph, m: &IndexedMethod) -> InterfaceDraft {
    let route = http_route_summary(m).unwrap_or_else(|| "GET /".into());
    let (http_method, raw_path) = route.split_once(' ').unwrap_or(("GET", "/"));

    let mut path = raw_path.to_owned();
    let mut query_params = Vec::new();
    let mut header_params = Vec::new();
    let mut body_json: Option<Value> = None;
    let mut unknown_fields = Vec::new();

    for param in &m.method.params {
        if let Some(ann) = param.annotations.iter().find(|a| a.name == "PathVariable") {
            let var_name = ann
                .values
                .get("value")
                .or_else(|| ann.values.get("name"))
                .or(ann.default_value.as_ref())
                .cloned()
                .unwrap_or_else(|| param.name.clone());
            let placeholder = sample_scalar_string(&param.simple_type, &var_name, &mut unknown_fields);
            path = path.replace(&format!("{{{var_name}}}"), &placeholder);
        } else if let Some(ann) = param.annotations.iter().find(|a| a.name == "RequestParam") {
            let q_name = ann
                .values
                .get("value")
                .or_else(|| ann.values.get("name"))
                .or(ann.default_value.as_ref())
                .cloned()
                .unwrap_or_else(|| param.name.clone());
            let val = sample_scalar_string(&param.simple_type, &q_name, &mut unknown_fields);
            query_params.push(format!("{q_name}={val}"));
        } else if let Some(ann) = param.annotations.iter().find(|a| a.name == "RequestHeader") {
            let h_name = ann
                .values
                .get("value")
                .or_else(|| ann.values.get("name"))
                .or(ann.default_value.as_ref())
                .cloned()
                .unwrap_or_else(|| param.name.clone());
            header_params.push(format!("{h_name}: <UNKNOWN:{}>", param.simple_type));
            unknown_fields.push(format!("Header `{h_name}` ({})", param.simple_type));
        } else if param.annotations.iter().any(|a| a.name == "RequestBody") {
            let mut visited = HashSet::new();
            body_json = Some(build_type_skeleton(
                graph,
                m,
                &param.raw_type,
                &param.name,
                0,
                &mut visited,
                &mut unknown_fields,
            ));
        } else if !is_framework_injected_param(param) {
            if matches!(http_method, "GET" | "DELETE") {
                let val = sample_scalar_string(&param.simple_type, &param.name, &mut unknown_fields);
                query_params.push(format!("{}={val}", param.name));
            } else {
                unknown_fields.push(format!(
                    "未标注绑定注解的参数 `{}` ({})，请确认属于 Query 或 RequestBody",
                    param.name, param.raw_type
                ));
            }
        }
    }

    let full_path = if query_params.is_empty() {
        path
    } else {
        format!("{path}?{}", query_params.join("&"))
    };
    let host_placeholder = "{{baseUrl}}";
    let mut http_lines = vec![
        format!("### {} ({})", m.method.display_name, route),
        "# [离线草稿] 请先将 {{baseUrl}} 替换为目标测试环境地址，工具绝不自动发请求".to_owned(),
        format!("{http_method} {host_placeholder}{full_path}"),
    ];
    for h in &header_params {
        http_lines.push(h.clone());
    }
    let body_pretty = body_json
        .as_ref()
        .map(|v| serde_json::to_string_pretty(v).unwrap_or_else(|_| "{}".into()));
    if let Some(ref b) = body_pretty {
        http_lines.push("Content-Type: application/json".into());
        http_lines.push(String::new());
        http_lines.push(b.clone());
    }
    let http_draft = http_lines.join("\n");

    let mut curl_parts = vec![format!("curl -X {http_method} '{host_placeholder}{full_path}'")];
    for h in &header_params {
        curl_parts.push(format!("  -H '{h}'"));
    }
    if let Some(ref b) = body_pretty {
        curl_parts.push("  -H 'Content-Type: application/json'".into());
        curl_parts.push(format!("  -d '{b}'"));
    }
    let curl_draft = curl_parts.join(" \\\n");

    InterfaceDraft {
        protocol: "HTTP".into(),
        entry_signature: m.method.full_signature.clone(),
        file_path: m.file_path.clone(),
        line: m.method.start_line,
        title: format!("HTTP 草稿: {route}"),
        method_or_rpc: http_method.to_owned(),
        endpoint_or_interface: full_path,
        http_draft: Some(http_draft),
        curl_draft: Some(curl_draft),
        dubbo_draft: None,
        unknown_fields,
        offline_notice: OFFLINE_NOTICE.into(),
    }
}

fn build_dubbo_draft(graph: &WorkspaceJavaGraph, m: &IndexedMethod) -> InterfaceDraft {
    let mut unknown_fields = Vec::new();
    let dubbo_ann = m
        .owner_annotations
        .iter()
        .find(|a| matches!(a.name.as_str(), "DubboService" | "Service"));

    let interface_name = dubbo_ann
        .and_then(|a| a.values.get("interfaceClass").or_else(|| a.values.get("interfaceName")))
        .map(|v| v.trim_end_matches(".class").to_owned())
        .or_else(|| {
            graph.types_by_fqn.get(&m.owner_fqn).and_then(|t| {
                t.ty.implements_types.first().and_then(|imp| {
                    graph
                        .resolve_type_fqns(imp, &m.package_name, &m.imports, &m.wildcard_imports)
                        .into_iter()
                        .next()
                        .or_else(|| Some(imp.clone()))
                })
            })
        })
        .unwrap_or_else(|| m.owner_fqn.clone());

    let group = dubbo_ann.and_then(|a| a.values.get("group").cloned()).unwrap_or_else(|| {
        unknown_fields.push("Dubbo group 未在源码注解中声明".into());
        "<UNKNOWN:group>".into()
    });
    let version = dubbo_ann.and_then(|a| a.values.get("version").cloned()).unwrap_or_else(|| {
        unknown_fields.push("Dubbo version 未在源码注解中声明".into());
        "<UNKNOWN:version>".into()
    });

    let mut param_types = Vec::new();
    let mut args = Vec::new();
    for param in &m.method.params {
        let resolved_type = resolve_java_fqn_for_dubbo(graph, m, &param.raw_type);
        param_types.push(resolved_type);
        let mut visited = HashSet::new();
        args.push(build_type_skeleton(
            graph,
            m,
            &param.raw_type,
            &param.name,
            0,
            &mut visited,
            &mut unknown_fields,
        ));
    }

    let payload = serde_json::json!({
        "offlineDraft": true,
        "interface": interface_name,
        "group": group,
        "version": version,
        "method": m.method.method_name,
        "parameterTypes": param_types,
        "args": args,
    });
    let args_inline: Vec<String> = args
        .iter()
        .map(|a| serde_json::to_string(a).unwrap_or_else(|_| "null".into()))
        .collect();
    let invoke_cmd = format!(
        "# [离线草稿] Dubbo invoke 示例（绝不自动发送）\ninvoke {}.{}({})\n\n# 结构化参数 JSON：\n{}",
        interface_name,
        m.method.method_name,
        args_inline.join(", "),
        serde_json::to_string_pretty(&payload).unwrap_or_default()
    );

    InterfaceDraft {
        protocol: "Dubbo".into(),
        entry_signature: m.method.full_signature.clone(),
        file_path: m.file_path.clone(),
        line: m.method.start_line,
        title: format!("Dubbo 草稿: {}#{}", interface_name, m.method.method_name),
        method_or_rpc: m.method.method_name.clone(),
        endpoint_or_interface: interface_name,
        http_draft: None,
        curl_draft: None,
        dubbo_draft: Some(invoke_cmd),
        unknown_fields,
        offline_notice: OFFLINE_NOTICE.into(),
    }
}

fn is_framework_injected_param(param: &ParsedParam) -> bool {
    matches!(
        param.simple_type.as_str(),
        "HttpServletRequest" | "HttpServletResponse" | "HttpSession" | "Principal" | "BindingResult" | "Model"
    )
}

fn sample_scalar_string(simple_type: &str, name: &str, unknowns: &mut Vec<String>) -> String {
    match simple_type {
        "String" => format!("<{name}>"),
        "Long" | "long" | "Integer" | "int" | "Short" | "short" => "1".into(),
        "Boolean" | "boolean" => "true".into(),
        "Double" | "double" | "Float" | "float" | "BigDecimal" => "0.00".into(),
        other => {
            unknowns.push(format!("参数 `{name}` 类型 `{other}` 无法自动推断字面值"));
            format!("<UNKNOWN:{other}>")
        }
    }
}

fn resolve_java_fqn_for_dubbo(graph: &WorkspaceJavaGraph, m: &IndexedMethod, raw_type: &str) -> String {
    let simple = java_ast::simplify_type_name(raw_type);
    match simple.as_str() {
        "String" => "java.lang.String".into(),
        "Long" => "java.lang.Long".into(),
        "Integer" => "java.lang.Integer".into(),
        "Boolean" => "java.lang.Boolean".into(),
        "Double" => "java.lang.Double".into(),
        "BigDecimal" => "java.math.BigDecimal".into(),
        "List" => "java.util.List".into(),
        "Set" => "java.util.Set".into(),
        "Map" => "java.util.Map".into(),
        "long" | "int" | "boolean" | "double" | "float" | "short" | "byte" => simple,
        _ => graph
            .resolve_type_fqns(&simple, &m.package_name, &m.imports, &m.wildcard_imports)
            .into_iter()
            .next()
            .unwrap_or_else(|| raw_type.trim().to_owned()),
    }
}

fn extract_generic_arg(raw_type: &str) -> Option<&str> {
    let start = raw_type.find('<')?;
    let end = raw_type.rfind('>')?;
    (end > start + 1).then(|| raw_type[start + 1..end].trim())
}

fn build_type_skeleton(
    graph: &WorkspaceJavaGraph,
    ctx: &IndexedMethod,
    raw_type: &str,
    field_name: &str,
    depth: u32,
    visited: &mut HashSet<String>,
    unknowns: &mut Vec<String>,
) -> Value {
    let simple = java_ast::simplify_type_name(raw_type);
    match simple.as_str() {
        "String" | "CharSequence" => return Value::String(format!("<{field_name}>")),
        "Long" | "long" | "Integer" | "int" | "Short" | "short" | "Byte" | "byte" => return Value::from(0),
        "Double" | "double" | "Float" | "float" | "BigDecimal" => return Value::from(0.0),
        "Boolean" | "boolean" => return Value::Bool(false),
        "LocalDate" => return Value::String("2026-01-01".into()),
        "LocalDateTime" | "Instant" | "Date" => return Value::String("2026-01-01T00:00:00Z".into()),
        "List" | "Set" | "Collection" => {
            if let Some(elem) = extract_generic_arg(raw_type) {
                let item = build_type_skeleton(graph, ctx, elem, field_name, depth + 1, visited, unknowns);
                return Value::Array(vec![item]);
            }
            unknowns.push(format!("字段 `{field_name}` ({raw_type}) 缺少泛型元素类型"));
            return Value::Array(vec![Value::String("<UNKNOWN:element>".into())]);
        }
        "Map" => {
            unknowns.push(format!("字段 `{field_name}` ({raw_type}) 为动态 Map，请人工补充键值"));
            let mut m = Map::new();
            m.insert("<UNKNOWN:key>".into(), Value::String("<UNKNOWN:value>".into()));
            return Value::Object(m);
        }
        _ => {}
    }

    if depth >= 3 {
        unknowns.push(format!("字段 `{field_name}` ({simple}) 超过最大展开深度，请人工补充"));
        return Value::String(format!("<UNKNOWN:{simple} - 嵌套深度截断>"));
    }

    let fqns = graph.resolve_type_fqns(&simple, &ctx.package_name, &ctx.imports, &ctx.wildcard_imports);
    let Some(target_fqn) = fqns.first() else {
        unknowns.push(format!("字段 `{field_name}` 的类型 `{raw_type}` 不在工作区源码中，无法展开字段"));
        return Value::String(format!("<UNKNOWN:{raw_type}>"));
    };
    if !visited.insert(target_fqn.clone()) {
        return Value::String(format!("<CYCLE:{simple}>"));
    }
    let Some(indexed_type) = graph.types_by_fqn.get(target_fqn) else {
        visited.remove(target_fqn);
        unknowns.push(format!("未找到类型定义 `{target_fqn}`"));
        return Value::String(format!("<UNKNOWN:{target_fqn}>"));
    };

    if indexed_type.ty.kind == "enum" {
        visited.remove(target_fqn);
        unknowns.push(format!("枚举 `{simple}` 请按业务枚举值填写"));
        return Value::String(format!("<ENUM:{simple}>"));
    }

    let mut obj = Map::new();
    if indexed_type.ty.fields.is_empty() {
        unknowns.push(format!("类型 `{target_fqn}` 未解析出显式字段（可能依赖父类或外部依赖）"));
        obj.insert("_unknown".into(), Value::String(format!("<UNKNOWN:{target_fqn}>")));
    } else {
        for f in &indexed_type.ty.fields {
            // Skip serialVersionUID / static constants.
            if f.name == "serialVersionUID"
                || f.name.chars().all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
            {
                continue;
            }
            let val = build_type_skeleton(graph, ctx, &f.raw_type, &f.name, depth + 1, visited, unknowns);
            obj.insert(f.name.clone(), val);
        }
    }
    visited.remove(target_fqn);
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_offline_http_and_dubbo_drafts_marking_unknowns() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("demo-app");
        std::fs::create_dir_all(repo.join("src/main/java/demo")).unwrap();
        std::fs::write(
            repo.join("src/main/java/demo/CreateOrderReq.java"),
            r#"package demo;
public class CreateOrderReq {
    private Long userId;
    private ExternalMeta extra;
}
"#,
        )
        .unwrap();
        std::fs::write(
            repo.join("src/main/java/demo/OrderController.java"),
            r#"package demo;
@RestController
@RequestMapping("/api/v1/orders")
public class OrderController {
    @PostMapping("/{region}/create")
    public String create(@PathVariable("region") String region,
                         @RequestParam("dryRun") Boolean dryRun,
                         @RequestBody CreateOrderReq body) {
        return "ok";
    }
}
"#,
        )
        .unwrap();
        std::fs::write(
            repo.join("src/main/java/demo/OrderRpcService.java"),
            r#"package demo;
@DubboService(version = "1.0.0")
public class OrderRpcService {
    public String query(CreateOrderReq req) { return "ok"; }
}
"#,
        )
        .unwrap();

        let graph = WorkspaceJavaGraph::build(&[("demo-app".into(), repo)]);
        let http = generate_interface_draft(&graph, "demo.OrderController.create(String, Boolean, CreateOrderReq)").unwrap();
        assert_eq!(http.protocol, "HTTP");
        let h_text = http.http_draft.unwrap();
        assert!(h_text.contains("POST {{baseUrl}}/api/v1/orders/<region>/create?dryRun=true"), "{h_text}");
        assert!(h_text.contains("\"userId\": 0"), "{h_text}");
        assert!(h_text.contains("<UNKNOWN:ExternalMeta>"), "{h_text}");
        assert!(!http.unknown_fields.is_empty());

        let dubbo = generate_interface_draft(&graph, "demo.OrderRpcService.query(CreateOrderReq)").unwrap();
        assert_eq!(dubbo.protocol, "Dubbo");
        let d_text = dubbo.dubbo_draft.unwrap();
        assert!(d_text.contains("invoke demo.OrderRpcService.query"), "{d_text}");
        assert!(d_text.contains("<UNKNOWN:group>"), "{d_text}");
    }
}
