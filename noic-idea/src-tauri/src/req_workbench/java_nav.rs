//! Pillar 5 (part 1): Cross-repo Java call-chain index & navigator across all repositories
//! in the requirement workspace (Controller/Dubbo -> Interface -> Implementation -> Mapper -> MyBatis XML).
//!
//! Rules:
//! - Resolves receiver types via AST fields, parameters, locals, imports, and extends/implements.
//! - Ambiguous overloads or multiple concrete implementations are listed as explicit candidates
//!   (`EdgeCertainty::AmbiguousCandidates`) instead of fabricating certainty from text grep.
//! - Cycle detection stops recursion cleanly with `EdgeCertainty::CycleDetected`.

use super::java_ast::{self, ParsedJavaFile, ParsedJavaMethod, ParsedJavaType, ParsedXmlStatement};
use super::types::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct IndexedMethod {
    pub repo_name: String,
    pub repo_root: String,
    pub file_path: String,
    pub package_name: String,
    pub imports: HashMap<String, String>,
    pub wildcard_imports: Vec<String>,
    pub owner_fqn: String,
    pub owner_kind: String,
    pub owner_annotations: Vec<java_ast::ParsedAnnotation>,
    pub owner_fields: HashMap<String, String>,
    pub method: ParsedJavaMethod,
    pub body_hash: String,
}

#[derive(Clone, Debug)]
pub struct IndexedType {
    pub imports: HashMap<String, String>,
    pub wildcard_imports: Vec<String>,
    pub ty: ParsedJavaType,
}

#[derive(Clone, Debug)]
pub struct IndexedXml {
    pub repo_name: String,
    pub repo_root: String,
    pub file_path: String,
    pub stmt: ParsedXmlStatement,
    pub sql_hash: String,
}

#[derive(Clone, Debug, Default)]
pub struct WorkspaceJavaGraph {
    pub types_by_fqn: BTreeMap<String, IndexedType>,
    pub types_by_simple: HashMap<String, Vec<String>>,
    pub methods_by_sig: BTreeMap<String, IndexedMethod>,
    pub methods_by_owner_name: HashMap<(String, String), Vec<String>>,
    /// Interface/superclass FQN -> concrete implementing/extending class FQNs.
    pub impls_by_interface: HashMap<String, Vec<String>>,
    /// MyBatis XML statement keyed by `namespace.id`.
    pub xml_by_sig: BTreeMap<String, IndexedXml>,
    /// Precomputed direct edges `caller_sig -> Vec<callee_sig>` (resolved + unambiguous) for CR ranking & dependency invalidation.
    pub direct_edges: HashMap<String, Vec<String>>,
    pub reverse_edges: HashMap<String, Vec<String>>,
}

const SKIP_DIRS: &[&str] = &[".git", ".openidea", "target", "build", "out", "node_modules", ".gradle", ".idea", "dist"];

fn walk_repo_files(root: &Path, out: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if path.is_dir() {
                if !SKIP_DIRS.contains(&name) && !name.starts_with('.') {
                    stack.push(path);
                }
            } else if name.ends_with(".java") || name.ends_with(".xml") {
                visited += 1;
                if visited <= 4000 {
                    out.push(path);
                }
            }
        }
    }
}

impl WorkspaceJavaGraph {
    /// Builds a cross-repository Java & MyBatis XML symbol graph across `(repo_name, repo_root)` pairs.
    pub fn build(repos: &[(String, PathBuf)]) -> Self {
        let mut graph = Self::default();
        let mut parsed_files: Vec<(String, String, String, ParsedJavaFile)> = Vec::new();

        for (repo_name, repo_root) in repos {
            let canon_root = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.clone());
            let root_str = canon_root.to_string_lossy().into_owned();
            let mut files = Vec::new();
            walk_repo_files(&canon_root, &mut files);
            files.sort();
            for path in files {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                if meta.len() > 2 * 1024 * 1024 {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let path_str = path.to_string_lossy().into_owned();
                if path_str.ends_with(".java") {
                    let parsed = java_ast::parse_java_source(&text);
                    parsed_files.push((repo_name.clone(), root_str.clone(), path_str, parsed));
                } else if path_str.ends_with(".xml") {
                    for stmt in java_ast::parse_mybatis_xml(&text) {
                        let sql_hash = blake3::hash(stmt.sql_preview.as_bytes()).to_hex().to_string();
                        graph.xml_by_sig.insert(
                            stmt.full_signature.clone(),
                            IndexedXml {
                                repo_name: repo_name.clone(),
                                repo_root: root_str.clone(),
                                file_path: path_str.clone(),
                                stmt,
                                sql_hash,
                            },
                        );
                    }
                }
            }
        }

        // First pass: register all types and methods.
        for (repo_name, root_str, path_str, parsed) in parsed_files {
            for ty in parsed.types {
                let owner_fields: HashMap<String, String> =
                    ty.fields.iter().map(|f| (f.name.clone(), f.simple_type.clone())).collect();
                let fqn = ty.fqn.clone();
                let simple = ty.simple_name.clone();
                graph.types_by_simple.entry(simple).or_default().push(fqn.clone());

                for method in &ty.methods {
                    let body_hash = blake3::hash(method.body_text.as_bytes()).to_hex().to_string();
                    let sig = method.full_signature.clone();
                    graph
                        .methods_by_owner_name
                        .entry((fqn.clone(), method.method_name.clone()))
                        .or_default()
                        .push(sig.clone());
                    graph.methods_by_sig.insert(
                        sig,
                        IndexedMethod {
                            repo_name: repo_name.clone(),
                            repo_root: root_str.clone(),
                            file_path: path_str.clone(),
                            package_name: parsed.package_name.clone(),
                            imports: parsed.imports.clone(),
                            wildcard_imports: parsed.wildcard_imports.clone(),
                            owner_fqn: fqn.clone(),
                            owner_kind: ty.kind.clone(),
                            owner_annotations: ty.annotations.clone(),
                            owner_fields: owner_fields.clone(),
                            method: method.clone(),
                            body_hash,
                        },
                    );
                }
                graph.types_by_fqn.insert(
                    fqn,
                    IndexedType {
                        imports: parsed.imports.clone(),
                        wildcard_imports: parsed.wildcard_imports.clone(),
                        ty,
                    },
                );
            }
        }

        // Second pass: resolve interface implementations & subclass edges across repos.
        let type_fqns: Vec<String> = graph.types_by_fqn.keys().cloned().collect();
        for fqn in type_fqns {
            let Some(indexed) = graph.types_by_fqn.get(&fqn).cloned() else { continue };
            if indexed.ty.kind == "interface" {
                continue;
            }
            for base_simple in indexed.ty.implements_types.iter().chain(indexed.ty.extends_types.iter()) {
                for target_fqn in graph.resolve_type_fqns(
                    base_simple,
                    &indexed.ty.package_name,
                    &indexed.imports,
                    &indexed.wildcard_imports,
                ) {
                    let list = graph.impls_by_interface.entry(target_fqn).or_default();
                    if !list.contains(&fqn) {
                        list.push(fqn.clone());
                    }
                }
            }
        }

        // Third pass: build direct call edges for CR ordering & dependency invalidation.
        let sigs: Vec<String> = graph.methods_by_sig.keys().cloned().collect();
        for sig in sigs {
            let resolved_targets = graph.collect_direct_targets_for_cr(&sig);
            for target in &resolved_targets {
                let rev = graph.reverse_edges.entry(target.clone()).or_default();
                if !rev.contains(&sig) {
                    rev.push(sig.clone());
                }
            }
            graph.direct_edges.insert(sig, resolved_targets);
        }

        graph
    }

    pub fn resolve_type_fqns(
        &self,
        simple_or_fqn: &str,
        package_name: &str,
        imports: &HashMap<String, String>,
        wildcard_imports: &[String],
    ) -> Vec<String> {
        let clean = java_ast::simplify_type_name(simple_or_fqn);
        if self.types_by_fqn.contains_key(simple_or_fqn) {
            return vec![simple_or_fqn.to_owned()];
        }
        if let Some(imported) = imports.get(&clean)
            && self.types_by_fqn.contains_key(imported)
        {
            return vec![imported.clone()];
        }
        if !package_name.is_empty() {
            let same_pkg = format!("{package_name}.{clean}");
            if self.types_by_fqn.contains_key(&same_pkg) {
                return vec![same_pkg];
            }
        }
        let mut wildcard_hits = Vec::new();
        for pkg in wildcard_imports {
            let cand = format!("{pkg}.{clean}");
            if self.types_by_fqn.contains_key(&cand) {
                wildcard_hits.push(cand);
            }
        }
        if !wildcard_hits.is_empty() {
            return wildcard_hits;
        }
        self.types_by_simple.get(&clean).cloned().unwrap_or_default()
    }

    /// Resolves a receiver expression (`orderService`, `this`, `OrderHelper`) to candidate owner FQNs.
    fn resolve_receiver_types(&self, caller: &IndexedMethod, receiver: Option<&str>) -> Vec<String> {
        let Some(raw) = receiver else {
            return vec![caller.owner_fqn.clone()];
        };
        let r = raw.trim();
        if r == "this" || r == "super" {
            return vec![caller.owner_fqn.clone()];
        }
        let ident = r.strip_prefix("this.").unwrap_or(r);
        // 1. Local variable declared in method body.
        if let Some(ty) = caller.method.local_var_types.get(ident) {
            return self.resolve_type_fqns(ty, &caller.package_name, &caller.imports, &caller.wildcard_imports);
        }
        // 2. Formal parameter of the method.
        if let Some(param) = caller.method.params.iter().find(|p| p.name == ident) {
            return self.resolve_type_fqns(
                &param.simple_type,
                &caller.package_name,
                &caller.imports,
                &caller.wildcard_imports,
            );
        }
        // 3. Field of the enclosing class (`@Autowired`, `@DubboReference`, constructor-injected final field).
        if let Some(field_ty) = caller.owner_fields.get(ident) {
            return self.resolve_type_fqns(field_ty, &caller.package_name, &caller.imports, &caller.wildcard_imports);
        }
        // 4. Static call on a class name (`OrderHelper.build(...)`).
        if ident.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            return self.resolve_type_fqns(ident, &caller.package_name, &caller.imports, &caller.wildcard_imports);
        }
        Vec::new()
    }

    fn match_methods_in_owner(&self, owner_fqn: &str, method_name: &str, arg_count: usize) -> Vec<String> {
        let Some(sigs) = self.methods_by_owner_name.get(&(owner_fqn.to_owned(), method_name.to_owned())) else {
            return Vec::new();
        };
        let exact_arity: Vec<String> = sigs
            .iter()
            .filter(|s| {
                self.methods_by_sig
                    .get(*s)
                    .is_some_and(|m| m.method.params.len() == arg_count || m.method.params.iter().any(|p| p.raw_type.ends_with("...")))
            })
            .cloned()
            .collect();
        if !exact_arity.is_empty() { exact_arity } else { sigs.clone() }
    }

    fn match_impl_methods_for_interface(&self, impl_fqn: &str, iface_method: &ParsedJavaMethod) -> Vec<String> {
        let candidates = self.match_methods_in_owner(impl_fqn, &iface_method.method_name, iface_method.params.len());
        let expected_types: Vec<&str> = iface_method.params.iter().map(|p| p.simple_type.as_str()).collect();
        let exact_types: Vec<String> = candidates
            .iter()
            .filter(|sig| {
                self.methods_by_sig.get(*sig).is_some_and(|m| {
                    m.method.params.len() == expected_types.len()
                        && m.method
                            .params
                            .iter()
                            .zip(expected_types.iter())
                            .all(|(p, exp)| p.simple_type == *exp)
                })
            })
            .cloned()
            .collect();
        if !exact_types.is_empty() { exact_types } else { candidates }
    }

    fn collect_direct_targets_for_cr(&self, caller_sig: &str) -> Vec<String> {
        let Some(caller) = self.methods_by_sig.get(caller_sig) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // If caller is a Mapper interface method, link to matching MyBatis XML statement.
        let xml_key = format!("{}.{}", caller.owner_fqn, caller.method.method_name);
        if self.xml_by_sig.contains_key(&xml_key) {
            out.push(xml_key);
        }
        // If caller is an interface method, link its concrete implementations too.
        if caller.owner_kind == "interface"
            && let Some(impls) = self.impls_by_interface.get(&caller.owner_fqn)
        {
            for imp in impls {
                for m in self.match_impl_methods_for_interface(imp, &caller.method) {
                    if !out.contains(&m) {
                        out.push(m);
                    }
                }
            }
        }
        for call in &caller.method.calls {
            let owners = self.resolve_receiver_types(caller, call.receiver.as_deref());
            for owner in owners {
                for target_sig in self.match_methods_in_owner(&owner, &call.method_name, call.arg_count) {
                    if target_sig != caller_sig && !out.contains(&target_sig) {
                        out.push(target_sig.clone());
                    }
                    // Also include XML if target is a Mapper interface method.
                    if let Some(tm) = self.methods_by_sig.get(&target_sig) {
                        let xml_k = format!("{}.{}", tm.owner_fqn, tm.method.method_name);
                        if self.xml_by_sig.contains_key(&xml_k) && !out.contains(&xml_k) {
                            out.push(xml_k);
                        }
                    }
                }
            }
        }
        out
    }

    pub fn symbol_fingerprint(&self, sig: &str) -> Option<String> {
        if let Some(m) = self.methods_by_sig.get(sig) {
            return Some(m.body_hash.clone());
        }
        self.xml_by_sig.get(sig).map(|x| x.sql_hash.clone())
    }

    /// Returns `(calls_out, called_by, entry_call_rank)` for CR ordering.
    /// Lower rank = closer to external entry point (Controller / Dubbo -> Service -> Manager -> Mapper -> XML -> Model).
    pub fn call_relations_for(&self, sig: &str) -> (Vec<String>, Vec<String>, u32) {
        let calls_out = self.direct_edges.get(sig).cloned().unwrap_or_default();
        let called_by = self.reverse_edges.get(sig).cloned().unwrap_or_default();
        let rank = if let Some(m) = self.methods_by_sig.get(sig) {
            if is_http_controller_method(m) {
                10
            } else if is_dubbo_entry(m) {
                20
            } else if m.owner_kind == "interface" && !is_mapper_type(&m.owner_annotations, &m.owner_fqn) {
                30
            } else if m.owner_annotations.iter().any(|a| a.name == "Service")
                || m.owner_fqn.to_ascii_lowercase().contains("service")
            {
                40
            } else if is_mapper_type(&m.owner_annotations, &m.owner_fqn) {
                60
            } else if called_by.is_empty() && !calls_out.is_empty() {
                35
            } else {
                50
            }
        } else if self.xml_by_sig.contains_key(sig) {
            70
        } else {
            80
        };
        (calls_out, called_by, rank)
    }

    /// Lists discoverable Java entry points (Spring HTTP Controllers & Dubbo Services) across all workspace repos.
    pub fn list_entry_points(&self) -> Vec<JavaEntryPoint> {
        let mut entries = Vec::new();
        for m in self.methods_by_sig.values() {
            if let Some(route) = http_route_summary(m) {
                entries.push(JavaEntryPoint {
                    repo_name: m.repo_name.clone(),
                    repo_root: m.repo_root.clone(),
                    file_path: m.file_path.clone(),
                    line: m.method.start_line,
                    full_signature: m.method.full_signature.clone(),
                    entry_kind: "HTTP".into(),
                    route_or_service: route,
                });
            } else if is_dubbo_entry(m) {
                entries.push(JavaEntryPoint {
                    repo_name: m.repo_name.clone(),
                    repo_root: m.repo_root.clone(),
                    file_path: m.file_path.clone(),
                    line: m.method.start_line,
                    full_signature: m.method.full_signature.clone(),
                    entry_kind: "Dubbo".into(),
                    route_or_service: format!("{}#{}", m.owner_fqn, m.method.method_name),
                });
            }
        }
        entries.sort_by(|a, b| a.entry_kind.cmp(&b.entry_kind).then_with(|| a.full_signature.cmp(&b.full_signature)));
        entries
    }

    /// Traces the cross-repo call chain from `entry_signature` up to `max_depth` with cycle protection
    /// and explicit candidate listing for ambiguous overloads or multiple implementations.
    pub fn trace_call_chain(&self, entry_signature: &str, max_depth: u32) -> Option<CallChainNode> {
        let root_m = self.methods_by_sig.get(entry_signature)?;
        let mut path_visited = HashSet::new();
        path_visited.insert(entry_signature.to_owned());
        let mut node_counter = 0u32;
        Some(self.build_method_node(
            root_m,
            0,
            max_depth.clamp(1, 8),
            "入口",
            EdgeCertainty::Resolved,
            None,
            &mut path_visited,
            &mut node_counter,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_method_node(
        &self,
        indexed: &IndexedMethod,
        depth: u32,
        max_depth: u32,
        edge_label: &str,
        certainty: EdgeCertainty,
        note: Option<String>,
        path_visited: &mut HashSet<String>,
        counter: &mut u32,
    ) -> CallChainNode {
        *counter += 1;
        let node_id = format!("n-{}", *counter);
        let mut children = Vec::new();

        if depth < max_depth {
            // 1. If this method belongs to a Mapper interface -> link MyBatis XML SQL statement.
            let xml_key = format!("{}.{}", indexed.owner_fqn, indexed.method.method_name);
            if let Some(xml) = self.xml_by_sig.get(&xml_key) {
                *counter += 1;
                children.push(CallChainNode {
                    id: format!("n-{}", *counter),
                    depth: depth + 1,
                    repo_name: xml.repo_name.clone(),
                    repo_root: xml.repo_root.clone(),
                    file_path: xml.file_path.clone(),
                    line: xml.stmt.start_line,
                    full_signature: xml.stmt.full_signature.clone(),
                    kind: format!("mybatis-{}", xml.stmt.tag),
                    edge_label: "Mapper → MyBatis SQL".into(),
                    certainty: EdgeCertainty::Resolved,
                    note: Some(if xml.stmt.is_write { "写 SQL" } else { "只读 SQL" }.into()),
                    sql_preview: Some(xml.stmt.sql_preview.clone()),
                    candidates: Vec::new(),
                    children: Vec::new(),
                });
            }

            // 2. If this method is on an interface -> resolve implementing class(es) across all workspace repos.
            if indexed.owner_kind == "interface" {
                let impl_fqns = self.impls_by_interface.get(&indexed.owner_fqn).cloned().unwrap_or_default();
                let mut impl_sigs: Vec<String> = Vec::new();
                for imp_fqn in impl_fqns {
                    impl_sigs.extend(self.match_impl_methods_for_interface(&imp_fqn, &indexed.method));
                }
                if impl_sigs.len() == 1 {
                    let target_sig = &impl_sigs[0];
                    if path_visited.contains(target_sig) {
                        children.push(self.cycle_node(target_sig, depth + 1, "接口 → 实现（循环引用）", counter));
                    } else if let Some(target_m) = self.methods_by_sig.get(target_sig) {
                        path_visited.insert(target_sig.clone());
                        children.push(self.build_method_node(
                            target_m,
                            depth + 1,
                            max_depth,
                            "接口 → 唯一实现",
                            EdgeCertainty::Resolved,
                            None,
                            path_visited,
                            counter,
                        ));
                        path_visited.remove(target_sig);
                    }
                } else if impl_sigs.len() > 1 {
                    let cands: Vec<CallTargetCandidate> = impl_sigs
                        .iter()
                        .filter_map(|s| self.methods_by_sig.get(s))
                        .map(|m| CallTargetCandidate {
                            repo_name: m.repo_name.clone(),
                            repo_root: m.repo_root.clone(),
                            file_path: m.file_path.clone(),
                            line: m.method.start_line,
                            full_signature: m.method.full_signature.clone(),
                            kind: "implementation".into(),
                            detail: Some(format!("实现类 {}", m.owner_fqn)),
                        })
                        .collect();
                    *counter += 1;
                    children.push(CallChainNode {
                        id: format!("n-{}", *counter),
                        depth: depth + 1,
                        repo_name: indexed.repo_name.clone(),
                        repo_root: indexed.repo_root.clone(),
                        file_path: indexed.file_path.clone(),
                        line: indexed.method.start_line,
                        full_signature: format!("{} [{} 个候选实现]", indexed.method.full_signature, cands.len()),
                        kind: "ambiguous-impl".into(),
                        edge_label: "接口 → 多实现候选".into(),
                        certainty: EdgeCertainty::AmbiguousCandidates,
                        note: Some("检测到多个实现类，按候选列表展示，不猜测唯一调用".into()),
                        sql_preview: None,
                        candidates: cands,
                        children: Vec::new(),
                    });
                }
            }

            // 3. Method body call sites.
            let mut seen_call_keys = HashSet::new();
            for call in &indexed.method.calls {
                let owners = self.resolve_receiver_types(indexed, call.receiver.as_deref());
                let call_key = format!("{:?}::{}#{}", call.receiver, call.method_name, call.arg_count);
                if !seen_call_keys.insert(call_key) {
                    continue;
                }
                if owners.is_empty() {
                    // Skip common JDK/logging noise so unresolved entries highlight real unresolved workspace calls.
                    if is_builtin_noise_receiver(call.receiver.as_deref(), &call.method_name) {
                        continue;
                    }
                    *counter += 1;
                    children.push(CallChainNode {
                        id: format!("n-{}", *counter),
                        depth: depth + 1,
                        repo_name: indexed.repo_name.clone(),
                        repo_root: indexed.repo_root.clone(),
                        file_path: indexed.file_path.clone(),
                        line: call.line,
                        full_signature: format!(
                            "{}.{}({} args)",
                            call.receiver.as_deref().unwrap_or("?"),
                            call.method_name,
                            call.arg_count
                        ),
                        kind: "unresolved-call".into(),
                        edge_label: format!("L{} 未解析调用", call.line),
                        certainty: EdgeCertainty::Unresolved,
                        note: Some("接收者类型不在工作区源码索引中或无法静态解析，拒绝按纯文本伪造确定调用".into()),
                        sql_preview: None,
                        candidates: Vec::new(),
                        children: Vec::new(),
                    });
                    continue;
                }

                let mut matched_sigs: Vec<String> = Vec::new();
                for owner in &owners {
                    matched_sigs.extend(self.match_methods_in_owner(owner, &call.method_name, call.arg_count));
                }
                matched_sigs.sort();
                matched_sigs.dedup();

                if matched_sigs.is_empty() {
                    continue;
                }
                if matched_sigs.len() == 1 {
                    let target_sig = &matched_sigs[0];
                    if path_visited.contains(target_sig) {
                        children.push(self.cycle_node(
                            target_sig,
                            depth + 1,
                            &format!("L{} 循环调用（已阻断防死循环）", call.line),
                            counter,
                        ));
                    } else if let Some(target_m) = self.methods_by_sig.get(target_sig) {
                        path_visited.insert(target_sig.clone());
                        children.push(self.build_method_node(
                            target_m,
                            depth + 1,
                            max_depth,
                            &format!("L{} 调用", call.line),
                            EdgeCertainty::Resolved,
                            None,
                            path_visited,
                            counter,
                        ));
                        path_visited.remove(target_sig);
                    }
                } else {
                    // Multiple matching overloads (same name & arity) or multiple candidate owners -> list all candidates!
                    let cands: Vec<CallTargetCandidate> = matched_sigs
                        .iter()
                        .filter_map(|s| self.methods_by_sig.get(s))
                        .map(|m| CallTargetCandidate {
                            repo_name: m.repo_name.clone(),
                            repo_root: m.repo_root.clone(),
                            file_path: m.file_path.clone(),
                            line: m.method.start_line,
                            full_signature: m.method.full_signature.clone(),
                            kind: "overload-candidate".into(),
                            detail: Some(format!("重载/候选签名（{} 个参数）", m.method.params.len())),
                        })
                        .collect();
                    *counter += 1;
                    children.push(CallChainNode {
                        id: format!("n-{}", *counter),
                        depth: depth + 1,
                        repo_name: indexed.repo_name.clone(),
                        repo_root: indexed.repo_root.clone(),
                        file_path: indexed.file_path.clone(),
                        line: call.line,
                        full_signature: format!(
                            "{}.{} [{} 个重载/候选]",
                            call.receiver.as_deref().unwrap_or(&indexed.method.class_simple_name),
                            call.method_name,
                            cands.len()
                        ),
                        kind: "ambiguous-overload".into(),
                        edge_label: format!("L{} 重载/多目标候选", call.line),
                        certainty: EdgeCertainty::AmbiguousCandidates,
                        note: Some("同名同参个数存在多个重载或候选类，请点击下方候选查看".into()),
                        sql_preview: None,
                        candidates: cands,
                        children: Vec::new(),
                    });
                }
            }
        }

        let kind = if is_http_controller_method(indexed) {
            "http-endpoint"
        } else if is_dubbo_entry(indexed) {
            "dubbo-service"
        } else if is_mapper_type(&indexed.owner_annotations, &indexed.owner_fqn) {
            "mapper-method"
        } else if indexed.owner_kind == "interface" {
            "interface-method"
        } else {
            "java-method"
        };

        CallChainNode {
            id: node_id,
            depth,
            repo_name: indexed.repo_name.clone(),
            repo_root: indexed.repo_root.clone(),
            file_path: indexed.file_path.clone(),
            line: indexed.method.start_line,
            full_signature: indexed.method.full_signature.clone(),
            kind: kind.into(),
            edge_label: edge_label.to_owned(),
            certainty,
            note,
            sql_preview: None,
            candidates: Vec::new(),
            children,
        }
    }

    fn cycle_node(&self, target_sig: &str, depth: u32, label: &str, counter: &mut u32) -> CallChainNode {
        *counter += 1;
        let (repo_name, repo_root, file_path, line) = self
            .methods_by_sig
            .get(target_sig)
            .map(|m| (m.repo_name.clone(), m.repo_root.clone(), m.file_path.clone(), m.method.start_line))
            .unwrap_or_default();
        CallChainNode {
            id: format!("n-{}", *counter),
            depth,
            repo_name,
            repo_root,
            file_path,
            line,
            full_signature: target_sig.to_owned(),
            kind: "cycle".into(),
            edge_label: label.to_owned(),
            certainty: EdgeCertainty::CycleDetected,
            note: Some("检测到递归或相互循环调用，已终止展开".into()),
            sql_preview: None,
            candidates: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Looks up a method strictly within `project_root` by exact full signature (or unique suffix match).
    pub fn find_method_in_project(&self, project_root: &Path, signature: &str) -> Result<&IndexedMethod, String> {
        let canon = dunce::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
        let canon_str = canon.to_string_lossy();
        let trimmed = signature.trim();
        let in_project: Vec<&IndexedMethod> = self
            .methods_by_sig
            .values()
            .filter(|m| m.repo_root == canon_str)
            .collect();

        if let Some(exact) = in_project.iter().find(|m| m.method.full_signature == trimmed) {
            return Ok(*exact);
        }
        // Allow compact whitespace-insensitive signature match, e.g. `foo(Long,String)` vs `foo(Long, String)`.
        let norm = trimmed.replace(' ', "");
        let norm_hits: Vec<&IndexedMethod> = in_project
            .iter()
            .copied()
            .filter(|m| m.method.full_signature.replace(' ', "") == norm)
            .collect();
        if norm_hits.len() == 1 {
            return Ok(norm_hits[0]);
        }
        if norm_hits.len() > 1 {
            let list: Vec<&str> = norm_hits.iter().map(|m| m.method.full_signature.as_str()).collect();
            return Err(format!("签名 `{trimmed}` 在项目中命中多个重载：{}", list.join(" / ")));
        }
        // Also check suffix match without package ONLY if unique (never guess among overloads!).
        let suffix_hits: Vec<&IndexedMethod> = in_project
            .iter()
            .copied()
            .filter(|m| m.method.display_name.replace(' ', "") == norm)
            .collect();
        if suffix_hits.len() == 1 {
            return Ok(suffix_hits[0]);
        }
        if suffix_hits.len() > 1 {
            let list: Vec<&str> = suffix_hits.iter().map(|m| m.method.full_signature.as_str()).collect();
            return Err(format!("短签名 `{trimmed}` 存在歧义，请提供完整签名：{}", list.join(" / ")));
        }
        Err(format!("在项目 {} 中未找到完整方法签名 `{trimmed}`", canon.display()))
    }
}

pub fn is_http_controller_method(m: &IndexedMethod) -> bool {
    let class_is_ctrl = m
        .owner_annotations
        .iter()
        .any(|a| matches!(a.name.as_str(), "RestController" | "Controller"));
    let method_has_mapping = m.method.annotations.iter().any(|a| {
        matches!(
            a.name.as_str(),
            "RequestMapping" | "GetMapping" | "PostMapping" | "PutMapping" | "DeleteMapping" | "PatchMapping"
        )
    });
    class_is_ctrl && method_has_mapping
}

pub fn is_dubbo_entry(m: &IndexedMethod) -> bool {
    m.owner_annotations
        .iter()
        .any(|a| matches!(a.name.as_str(), "DubboService" | "Service") && a.raw.contains("interface"))
        || m.owner_annotations.iter().any(|a| a.name == "DubboService")
}

pub fn is_mapper_type(anns: &[java_ast::ParsedAnnotation], fqn: &str) -> bool {
    anns.iter().any(|a| matches!(a.name.as_str(), "Mapper" | "Repository")) || fqn.ends_with("Mapper")
}

pub fn http_route_summary(m: &IndexedMethod) -> Option<String> {
    if !is_http_controller_method(m) {
        return None;
    }
    let class_prefix = m
        .owner_annotations
        .iter()
        .find(|a| a.name == "RequestMapping")
        .and_then(|a| a.values.get("value").or_else(|| a.values.get("path")).or(a.default_value.as_ref()))
        .cloned()
        .unwrap_or_default();
    let ann = m.method.annotations.iter().find(|a| {
        matches!(
            a.name.as_str(),
            "RequestMapping" | "GetMapping" | "PostMapping" | "PutMapping" | "DeleteMapping" | "PatchMapping"
        )
    })?;
    let method = match ann.name.as_str() {
        "GetMapping" => "GET",
        "PostMapping" => "POST",
        "PutMapping" => "PUT",
        "DeleteMapping" => "DELETE",
        "PatchMapping" => "PATCH",
        _ => ann
            .values
            .get("method")
            .and_then(|v| v.rsplit('.').next())
            .unwrap_or("GET"),
    };
    let sub = ann
        .values
        .get("value")
        .or_else(|| ann.values.get("path"))
        .or(ann.default_value.as_ref())
        .cloned()
        .unwrap_or_default();
    let path = join_http_paths(&class_prefix, &sub);
    Some(format!("{method} {path}"))
}

pub fn join_http_paths(prefix: &str, sub: &str) -> String {
    let p = prefix.trim().trim_end_matches('/');
    let s = sub.trim().trim_start_matches('/');
    if p.is_empty() && s.is_empty() {
        "/".into()
    } else if p.is_empty() {
        format!("/{s}")
    } else if s.is_empty() {
        if p.starts_with('/') { p.to_owned() } else { format!("/{p}") }
    } else if p.starts_with('/') {
        format!("{p}/{s}")
    } else {
        format!("/{p}/{s}")
    }
}

fn is_builtin_noise_receiver(receiver: Option<&str>, method_name: &str) -> bool {
    let Some(r) = receiver else {
        return matches!(method_name, "println" | "format" | "valueOf" | "toString" | "equals" | "hashCode");
    };
    let head = r.split('.').next().unwrap_or(r);
    matches!(
        head,
        "System"
            | "Objects"
            | "Collections"
            | "Arrays"
            | "Optional"
            | "String"
            | "Integer"
            | "Long"
            | "BigDecimal"
            | "Math"
            | "Stream"
            | "Collectors"
            | "log"
            | "logger"
            | "LOG"
            | "LOGGER"
            | "Assert"
    ) || matches!(method_name, "stream" | "map" | "filter" | "collect" | "orElse" | "isEmpty" | "size" | "get" | "put" | "add")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traces_cross_repo_controller_to_interface_impl_mapper_xml_and_handles_ambiguity_and_cycles() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_api = tmp.path().join("order-api");
        let repo_svc = tmp.path().join("order-svc");
        std::fs::create_dir_all(repo_api.join("src/main/java/demo/api")).unwrap();
        std::fs::create_dir_all(repo_svc.join("src/main/java/demo/svc")).unwrap();
        std::fs::create_dir_all(repo_svc.join("src/main/resources/mapper")).unwrap();

        std::fs::write(
            repo_api.join("src/main/java/demo/api/PayFacade.java"),
            r#"package demo.api;
public interface PayFacade {
    String pay(Long orderId);
    String pay(String orderNo);
}
"#,
        )
        .unwrap();

        std::fs::write(
            repo_svc.join("src/main/java/demo/svc/PayController.java"),
            r#"package demo.svc;
import demo.api.PayFacade;
@RestController
@RequestMapping("/api/pay")
public class PayController {
    @Autowired
    private PayFacade payFacade;
    @PostMapping("/submit")
    public String submit(Long orderId) {
        return payFacade.pay(orderId);
    }
}
"#,
        )
        .unwrap();

        std::fs::write(
            repo_svc.join("src/main/java/demo/svc/PayFacadeImpl.java"),
            r#"package demo.svc;
import demo.api.PayFacade;
@Service
public class PayFacadeImpl implements PayFacade {
    @Autowired
    private PayMapper payMapper;
    public String pay(Long orderId) {
        payMapper.updateStatus(orderId);
        return selfLoop(orderId);
    }
    public String pay(String orderNo) { return orderNo; }
    public String selfLoop(Long id) { return selfLoop(id); }
}
"#,
        )
        .unwrap();

        std::fs::write(
            repo_svc.join("src/main/java/demo/svc/PayMapper.java"),
            r#"package demo.svc;
@Mapper
public interface PayMapper {
    int updateStatus(Long orderId);
}
"#,
        )
        .unwrap();

        std::fs::write(
            repo_svc.join("src/main/resources/mapper/PayMapper.xml"),
            r#"<?xml version="1.0" encoding="UTF-8" ?>
<mapper namespace="demo.svc.PayMapper">
  <update id="updateStatus">UPDATE t_pay SET status = 1 WHERE order_id = #{orderId}</update>
</mapper>
"#,
        )
        .unwrap();

        let graph = WorkspaceJavaGraph::build(&[
            ("order-api".into(), repo_api),
            ("order-svc".into(), repo_svc),
        ]);
        let entries = graph.list_entry_points();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].route_or_service, "POST /api/pay/submit");

        // PayFacade has two 1-arg overloads (Long vs String) -> controller call lists explicit candidates!
        let chain = graph.trace_call_chain("demo.svc.PayController.submit(Long)", 6).unwrap();
        assert_eq!(chain.children.len(), 1);
        assert_eq!(chain.children[0].certainty, EdgeCertainty::AmbiguousCandidates);
        assert_eq!(chain.children[0].candidates.len(), 2);

        // Tracing from PayFacade.pay(Long) -> unique PayFacadeImpl.pay(Long) -> PayMapper.updateStatus -> XML + cycle!
        let impl_chain = graph.trace_call_chain("demo.api.PayFacade.pay(Long)", 6).unwrap();
        let impl_node = &impl_chain.children[0];
        assert_eq!(impl_node.full_signature, "demo.svc.PayFacadeImpl.pay(Long)");
        let mapper_node = impl_node.children.iter().find(|c| c.full_signature.contains("PayMapper.updateStatus")).unwrap();
        assert_eq!(mapper_node.children[0].kind, "mybatis-update");
        let loop_node = impl_node.children.iter().find(|c| c.full_signature.contains("selfLoop")).unwrap();
        assert_eq!(loop_node.children[0].certainty, EdgeCertainty::CycleDetected);
    }
}
