//! Unified Knowledge Graph built over executable JS Blueprint classes,
//! explicit cross-class semantic relations, and legacy JSON entities/graphs.
//!
//! Supports:
//! - Multi-facet search across namespaces, classes, methods, properties, anchors & playbooks
//! - Similar-class detection so Observers merge/extend existing classes instead of duplicating
//! - BFS shortest path & multi-hop neighbor traversal across `EXTENDS`, `COMPOSES`,
//!   `CALLS`, `MUST_SYNC`, `GUARDS`, `TRIGGERS`, `READS`, `WRITES`.

use super::{
    js_modules::{ParsedJsModule, parse_js_module},
    model::*,
    store::Store,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct KgNode {
    pub id: String,
    pub namespace: String,
    pub name: String,
    pub kind: EntityKind,
    #[serde(default)]
    pub entity_kind: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub source_kind: String, // "js" | "entity"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub anchors: Vec<String>,
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub provenance: Vec<TurnProvenance>,
    #[serde(default)]
    pub properties: Vec<EntityProperty>,
    #[serde(default)]
    pub ports: Vec<Port>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct KgEdge {
    pub id: String,
    pub source_entity: String,
    #[serde(default)]
    pub source_port: String,
    pub target_entity: String,
    #[serde(default)]
    pub target_port: String,
    pub relation: Relation,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(default)]
    pub severity: Severity,
    #[serde(default)]
    pub origin: String, // "ast" | "semantic" | "graph"
    #[serde(default)]
    pub provenance: Vec<TurnProvenance>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct SimilarClassHint {
    pub a: String,
    pub b: String,
    pub reason: String,
    pub shared_anchors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct KnowledgeGraphSnapshot {
    pub namespaces: Vec<String>,
    pub nodes: Vec<KgNode>,
    pub edges: Vec<KgEdge>,
    pub similar_pairs: Vec<SimilarClassHint>,
    pub module_count: usize,
    pub playbook_count: usize,
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32,
        0x3040..=0x30ff | 0x31f0..=0x31ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff |
        0xac00..=0xd7af | 0xf900..=0xfaff | 0x20000..=0x323af)
}

fn tokenize(raw: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    let mut run = String::new();
    let mut prev = None;
    let mut cjk_run = false;
    let flush = |run: &mut String, tokens: &mut BTreeSet<String>| {
        if run.chars().count() >= 2 {
            tokens.insert(run.to_lowercase());
        }
        run.clear();
    };
    for ch in raw.chars() {
        let cjk = is_cjk(ch);
        if !ch.is_alphanumeric() && !cjk {
            flush(&mut run, &mut tokens);
            prev = None;
            continue;
        }
        if cjk != cjk_run || (!cjk && ch.is_uppercase() && prev.is_some_and(char::is_lowercase)) {
            flush(&mut run, &mut tokens);
            prev = None;
        }
        if cjk && let Some(previous) = prev {
            tokens.insert([previous, ch].into_iter().collect());
        }
        run.push(ch);
        cjk_run = cjk;
        prev = Some(ch);
    }
    flush(&mut run, &mut tokens);
    tokens
}

/// Infer an architectural `EntityKind` from a JS class name and namespace.
pub(super) fn infer_js_class_kind(name: &str, namespace: &str) -> EntityKind {
    let lower = name.to_ascii_lowercase();
    let ns_lower = namespace.to_ascii_lowercase();
    if lower.ends_with("test")
        || lower.ends_with("spec")
        || lower.ends_with("guard")
        || ns_lower.contains("test")
    {
        EntityKind::TestGuard
    } else if lower.ends_with("store")
        || lower.ends_with("repo")
        || lower.ends_with("repository")
        || lower.ends_with("cache")
        || lower.ends_with("storage")
        || lower.ends_with("db")
    {
        EntityKind::Store
    } else if lower.ends_with("route")
        || lower.ends_with("routes")
        || lower.ends_with("controller")
        || lower.ends_with("api")
        || lower.ends_with("endpoint")
        || lower.ends_with("handler")
    {
        EntityKind::TriggerApi
    } else if lower.ends_with("page")
        || lower.ends_with("view")
        || lower.ends_with("component")
        || lower.ends_with("panel")
        || lower.ends_with("modal")
        || lower.ends_with("workbench")
    {
        EntityKind::TriggerUi
    } else if lower.ends_with("job")
        || lower.ends_with("cron")
        || lower.ends_with("worker")
        || lower.ends_with("daemon")
        || lower.ends_with("scheduler")
    {
        EntityKind::TriggerJob
    } else {
        EntityKind::Service
    }
}

/// Parse all workspace JS blueprint modules, ignoring unparseable files safely with diagnostics.
pub(super) fn load_parsed_modules(store: &Store) -> (Vec<ParsedJsModule>, Vec<String>) {
    let Ok(raw_modules) = store.list_js_modules() else {
        return (Vec::new(), Vec::new());
    };
    let mut parsed = Vec::new();
    let mut errors = Vec::new();
    for m in raw_modules {
        match parse_js_module(&m.namespace, &m.code) {
            Ok(pm) => parsed.push(pm),
            Err(err) => errors.push(format!("{}: {err}", m.rel_file)),
        }
    }
    (parsed, errors)
}

/// Build the unified Knowledge Graph across pure JS modules, semantic relations, and legacy entities/graphs.
pub(super) fn build_knowledge_graph(store: &Store) -> Result<KnowledgeGraphSnapshot> {
    let (parsed_modules, _) = load_parsed_modules(store);
    let semantic_relations = store.relations().unwrap_or_default().relations;
    let manifest = store.manifest()?;
    let legacy_entities = if manifest.is_some() {
        store.entities().unwrap_or_default().entities
    } else {
        Vec::new()
    };
    let legacy_graphs = manifest
        .as_ref()
        .and_then(|m| store.all_graphs(m).ok())
        .unwrap_or_default();

    let mut nodes: Vec<KgNode> = Vec::new();
    let mut edges: Vec<KgEdge> = Vec::new();
    let mut namespaces = BTreeSet::<String>::new();

    // Lookup maps to resolve `extends`, `composes`, and `calls` targets to canonical KgNode IDs.
    let mut by_qualified = BTreeMap::<String, String>::new();
    let mut by_bare = BTreeMap::<String, Vec<String>>::new();

    // 1. Ingest pure JS module classes.
    for module in &parsed_modules {
        namespaces.insert(module.namespace.clone());
        for cls in &module.classes {
            let qualified = format!("{}.{}", cls.namespace, cls.name);
            by_qualified.insert(qualified.clone(), cls.id.clone());
            by_bare.entry(cls.name.clone()).or_default().push(cls.id.clone());

            let properties = cls
                .properties
                .iter()
                .enumerate()
                .map(|(idx, p)| EntityProperty {
                    id: format!("prop-{idx}-{}", p.name),
                    name: p.name.clone(),
                    kind: p.kind,
                    value: p.value.clone(),
                    summary: if p.is_static {
                        "static".into()
                    } else {
                        String::new()
                    },
                })
                .collect();

            let ports = cls
                .methods
                .iter()
                .map(|m| Port {
                    id: m.name.clone(),
                    name: format!("{}({})", m.name, m.params.join(", ")),
                    direction: Direction::Both,
                    kind: PortKind::Method,
                    symbol: Some(m.name.clone()),
                    line_start: Some(m.line_start),
                    line_end: Some(m.line_end),
                    reads: m.anchor_files.clone(),
                    summary: m.summary.clone(),
                })
                .collect();

            let kind = infer_js_class_kind(&cls.name, &cls.namespace);

            nodes.push(KgNode {
                id: cls.id.clone(),
                namespace: cls.namespace.clone(),
                name: cls.name.clone(),
                kind,
                entity_kind: cls.entity_kind.clone(),
                tags: cls.tags.clone(),
                domain: cls.domain.clone(),
                source_kind: "js".into(),
                module_file: Some(module.rel_file.clone()),
                extends: cls.extends.clone(),
                summary: cls.summary.clone(),
                anchors: cls.anchors.clone(),
                rules: cls.rules.clone(),
                provenance: cls.provenance.clone(),
                properties,
                ports,
            });
        }
    }

    for module in &parsed_modules {
        for (local, exported) in module.export_aliases.iter().map(|(local, exported)| (local.as_str(), exported.as_str()))
            .chain(module.default_export.as_deref().map(|local| (local, "default")))
        {
            if let Some(class) = module.classes.iter().find(|class| class.name == local) {
                by_qualified.insert(format!("{}.{exported}", module.namespace), class.id.clone());
            }
        }
    }

    // 2. Ingest legacy JSON entities (avoid duplicates if already represented by same ID).
    let mut node_ids: BTreeSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
    for entity in &legacy_entities {
        if !node_ids.insert(entity.id.clone()) {
            continue;
        }
        let ns = if !entity.namespace.trim().is_empty() {
            entity.namespace.trim().to_owned()
        } else if let Some(fp) = entity.file_path.as_deref() {
            let norm = normalize_rel_path(fp);
            norm.rsplit_once('/')
                .map(|(dir, _)| dir.replace('/', "."))
                .unwrap_or_else(|| "default".into())
        } else {
            "default".into()
        };
        namespaces.insert(ns.clone());
        by_qualified.entry(format!("{ns}.{}", entity.name)).or_insert_with(|| entity.id.clone());
        by_qualified.insert(entity.id.clone(), entity.id.clone());
        by_bare
            .entry(entity.name.clone())
            .or_default()
            .push(entity.id.clone());

        let mut anchors = BTreeSet::new();
        if let Some(fp) = entity.file_path.as_deref()
            && let Some(clean) = clean_anchor_path(fp)
        {
            anchors.insert(clean);
        }
        let mut rules = Vec::new();
        for prop in &entity.properties {
            if prop.kind == PropertyKind::File
                && let Some(clean) = clean_anchor_path(&prop.value)
            {
                anchors.insert(clean);
            } else if prop.kind == PropertyKind::Rule && !prop.value.trim().is_empty() {
                rules.push(prop.value.trim().to_owned());
            }
        }
        let domain = ns.split('.').next().unwrap_or("default").to_owned();
        nodes.push(KgNode {
            id: entity.id.clone(),
            namespace: ns,
            name: entity.name.clone(),
            kind: entity.kind,
            entity_kind: None,
            tags: Vec::new(),
            domain,
            source_kind: "entity".into(),
            module_file: entity.file_path.clone(),
            extends: entity.extends.clone(),
            summary: entity.summary.clone(),
            anchors: anchors.into_iter().collect(),
            rules,
            provenance: Vec::new(),
            properties: entity.properties.clone(),
            ports: entity.ports.clone(),
        });
    }

    let resolve_target = |raw: &str| -> Option<String> {
        if node_ids.contains(raw) {
            return Some(raw.to_owned());
        }
        if let Some(id) = by_qualified.get(raw) {
            return Some(id.clone());
        }
        if !raw.contains('.')
            && let Some(list) = by_bare.get(raw)
            && list.len() == 1
        {
            return Some(list[0].clone());
        }
        None
    };

    let resolve_ast_target = |namespace: &str, raw: &str| -> Option<String> {
        if raw.contains('.') || raw.starts_with("js:") {
            resolve_target(raw)
        } else {
            by_qualified.get(&format!("{namespace}.{raw}")).cloned()
        }
    };

    let mut edge_keys = BTreeSet::<String>::new();
    let mut push_edge = |edge: KgEdge| {
        let key = format!(
            "{}:{}:{}:{}:{:?}",
            edge.source_entity,
            edge.source_port,
            edge.target_entity,
            edge.target_port,
            edge.relation
        );
        if edge_keys.insert(key) {
            edges.push(edge);
        }
    };

    // 3. Emit AST-derived edges: EXTENDS, COMPOSES, CALLS.
    for module in &parsed_modules {
        for cls in &module.classes {
            if let Some(ext) = &cls.extends
                && let Some(target_id) = resolve_ast_target(&cls.namespace, ext)
            {
                push_edge(KgEdge {
                    id: format!("ast-ext:{}:{}", cls.id, target_id),
                    source_entity: cls.id.clone(),
                    source_port: "__extends__".into(),
                    target_entity: target_id,
                    target_port: "__class__".into(),
                    relation: Relation::Extends,
                    label: "extends".into(),
                    invariant: None,
                    severity: Severity::Info,
                    origin: "ast".into(),
                    provenance: Vec::new(),
                });
            }
            for prop in &cls.properties {
                if let Some(target_cls) = &prop.target_class
                    && let Some(target_id) = resolve_ast_target(&cls.namespace, target_cls)
                {
                    push_edge(KgEdge {
                        id: format!("ast-comp:{}:{}:{}", cls.id, prop.name, target_id),
                        source_entity: cls.id.clone(),
                        source_port: format!("prop:{}", prop.name),
                        target_entity: target_id,
                        target_port: "__class__".into(),
                        relation: Relation::Composes,
                        label: format!("has {}", prop.name),
                        invariant: None,
                        severity: Severity::Info,
                        origin: "ast".into(),
                    provenance: Vec::new(),
                    });
                }
            }
            for method in &cls.methods {
                for call in &method.calls {
                    if let Some(target_cls) = &call.target_class
                        && let Some(target_id) = resolve_ast_target(&cls.namespace, target_cls)
                    {
                        if target_id == cls.id && call.target_method == method.name {
                            continue;
                        }
                        let fallback_call = call
                            .via_prop
                            .as_ref()
                            .map(|p| format!("{p}.{}()", call.target_method))
                            .unwrap_or_else(|| format!("{}()", call.target_method));
                        let label = if !call.comment.is_empty() {
                            if call.order > 0 {
                                format!("#{} {}", call.order, call.comment)
                            } else {
                                call.comment.clone()
                            }
                        } else if call.order > 0 {
                            format!("#{} {fallback_call}", call.order)
                        } else {
                            fallback_call
                        };
                        let invariant = (!call.comment.is_empty()).then(|| call.comment.clone());
                        push_edge(KgEdge {
                            id: format!(
                                "ast-call:{}:{}:{}:{}",
                                cls.id, method.name, target_id, call.target_method
                            ),
                            source_entity: cls.id.clone(),
                            source_port: method.name.clone(),
                            target_entity: target_id,
                            target_port: call.target_method.clone(),
                            relation: Relation::Calls,
                            label,
                            invariant,
                            severity: Severity::Info,
                            origin: "ast".into(),
                    provenance: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    // 4. Emit explicit semantic relations (`relations.json`).
    for rel in semantic_relations {
        let src = resolve_target(&rel.source_entity).unwrap_or(rel.source_entity);
        let dst = resolve_target(&rel.target_entity).unwrap_or(rel.target_entity);
        if node_ids.contains(&src) && node_ids.contains(&dst) {
            push_edge(KgEdge {
                id: rel.id,
                source_entity: src,
                source_port: rel.source_port,
                target_entity: dst,
                target_port: rel.target_port,
                relation: rel.relation,
                label: rel.label,
                invariant: rel.invariant,
                severity: rel.severity,
                origin: "semantic".into(),
                provenance: rel.provenance,
            });
        }
    }

    // 5. Emit legacy graph edges.
    for graph in &legacy_graphs {
        for edge in &graph.edges {
            if node_ids.contains(&edge.source_entity) && node_ids.contains(&edge.target_entity) {
                push_edge(KgEdge {
                    id: format!("graph:{}:{}", graph.meta.id, edge.id),
                    source_entity: edge.source_entity.clone(),
                    source_port: edge.source_port.clone(),
                    target_entity: edge.target_entity.clone(),
                    target_port: edge.target_port.clone(),
                    relation: edge.relation,
                    label: edge.label.clone(),
                    invariant: edge.invariant.clone(),
                    severity: edge.severity,
                    origin: "graph".into(),
                    provenance: Vec::new(),
                });
            }
        }
    }

    // 6. Detect similar classes (shared anchors or high name/method overlap) for merge/base-class hints.
    let mut similar_pairs = Vec::new();
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let a = &nodes[i];
            let b = &nodes[j];
            // Skip pairs already linked by EXTENDS.
            if edges.iter().any(|e| {
                e.relation == Relation::Extends
                    && ((e.source_entity == a.id && e.target_entity == b.id)
                        || (e.source_entity == b.id && e.target_entity == a.id))
            }) {
                continue;
            }
            let a_anchors: BTreeSet<&str> = a.anchors.iter().map(String::as_str).collect();
            let b_anchors: BTreeSet<&str> = b.anchors.iter().map(String::as_str).collect();
            let shared_anchors: Vec<String> = a_anchors
                .intersection(&b_anchors)
                .map(|s| (*s).to_owned())
                .collect();
            let a_methods: BTreeSet<&str> = a.ports.iter().map(|p| p.id.as_str()).collect();
            let b_methods: BTreeSet<&str> = b.ports.iter().map(|p| p.id.as_str()).collect();
            let shared_methods = a_methods.intersection(&b_methods).count();
            if !shared_anchors.is_empty() {
                similar_pairs.push(SimilarClassHint {
                    a: a.id.clone(),
                    b: b.id.clone(),
                    reason: format!("共享 {} 个源码锚点，可考虑合并或抽取公共基类", shared_anchors.len()),
                    shared_anchors,
                });
            } else if shared_methods >= 2 {
                similar_pairs.push(SimilarClassHint {
                    a: a.id.clone(),
                    b: b.id.clone(),
                    reason: format!("共享 {} 个同名方法，可考虑抽取公共基类 (extends)", shared_methods),
                    shared_anchors: Vec::new(),
                });
            }
            if similar_pairs.len() >= 16 {
                break;
            }
        }
        if similar_pairs.len() >= 16 {
            break;
        }
    }

    let playbook_count = manifest.as_ref().map(|m| m.playbooks.len()).unwrap_or(0);
    Ok(KnowledgeGraphSnapshot {
        namespaces: namespaces.into_iter().collect(),
        nodes,
        edges,
        similar_pairs,
        module_count: parsed_modules.len(),
        playbook_count,
    })
}

/// Multi-facet Knowledge Graph search shared by all Observers and Main Agents.
pub(super) fn search_knowledge_graph(
    store: &Store,
    query: Option<&str>,
    namespace_filter: Option<&str>,
    file_path_filter: Option<&str>,
    limit: usize,
) -> Result<Value> {
    let kg = build_knowledge_graph(store)?;
    let liveness = super::verify::inspect_kg_top_down(store, &kg, None);
    let manifest = store.manifest()?;
    let playbooks = manifest
        .as_ref()
        .and_then(|m| store.all_playbooks(m).ok())
        .unwrap_or_default();

    let q_raw = query.unwrap_or("").trim().to_lowercase();
    let q_tokens = tokenize(&q_raw);
    let ns_filter = namespace_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let fp_filter = file_path_filter
        .and_then(clean_anchor_path)
        .map(|s| s.to_lowercase());

    let mut scored_nodes: Vec<(usize, &KgNode)> = Vec::new();
    for node in &kg.nodes {
        if let Some(ref nsf) = ns_filter
            && !node.namespace.to_lowercase().starts_with(nsf)
        {
            continue;
        }
        if let Some(ref fpf) = fp_filter {
            let hits_file = node
                .anchors
                .iter()
                .any(|a| a.to_lowercase().contains(fpf))
                || node
                    .module_file
                    .as_deref()
                    .is_some_and(|f| f.to_lowercase().contains(fpf));
            if !hits_file {
                continue;
            }
        }
        let mut score = 0usize;
        if q_raw.is_empty() {
            score = 10;
        } else {
            let name_l = node.name.to_lowercase();
            let ns_l = node.namespace.to_lowercase();
            let sum_l = node.summary.to_lowercase();
            let metadata = format!("{} {} {}", node.entity_kind.as_deref().unwrap_or(""), node.tags.join(" "), node.domain).to_lowercase();
            if name_l == q_raw || format!("{ns_l}.{name_l}") == q_raw {
                score += 100;
            } else if name_l.contains(&q_raw) {
                score += 60;
            }
            if ns_l.contains(&q_raw) {
                score += 35;
            }
            if sum_l.contains(&q_raw) {
                score += 20;
            }
            if metadata.contains(&q_raw) { score += 45; }
            for port in &node.ports {
                if port.id.to_lowercase().contains(&q_raw)
                    || port.name.to_lowercase().contains(&q_raw)
                    || port.summary.to_lowercase().contains(&q_raw)
                {
                    score += 30;
                }
            }
            for anchor in &node.anchors {
                if anchor.to_lowercase().contains(&q_raw) {
                    score += 40;
                }
            }
            for rule in &node.rules {
                if rule.to_lowercase().contains(&q_raw) {
                    score += 25;
                }
            }
            if score == 0 && !q_tokens.is_empty() {
                let haystack = format!(
                    "{} {} {} {} {} {} {} {}",
                    node.namespace,
                    node.name,
                    node.summary,
                    node.entity_kind.as_deref().unwrap_or(""),
                    node.tags.join(" "),
                    node.domain,
                    node.anchors.join(" "),
                    node.ports
                        .iter()
                        .map(|p| p.id.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                );
                let h_tokens = tokenize(&haystack);
                let overlap = q_tokens.intersection(&h_tokens).count();
                if overlap > 0 {
                    score += (overlap * 5).min(19);
                }
            }
        }
        if score > 0 {
            scored_nodes.push((score, node));
        }
    }
    scored_nodes.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    scored_nodes.truncate(limit.clamp(1, 50));

    let matched_ids: BTreeSet<&str> = scored_nodes.iter().map(|(_, n)| n.id.as_str()).collect();
    let mut related_edges: Vec<&KgEdge> = Vec::new();
    let mut pruned_edges: Vec<Value> = Vec::new();
    for e in kg.edges.iter().filter(|e| {
        matched_ids.contains(e.source_entity.as_str())
            || matched_ids.contains(e.target_entity.as_str())
    }) {
        if liveness.has_live_workspace_code {
            let src_dead = liveness
                .entities
                .get(&e.source_entity)
                .is_some_and(|s| s.status == PortStatus::Missing);
            let tgt_dead = liveness
                .entities
                .get(&e.target_entity)
                .is_some_and(|s| s.status == PortStatus::Missing);
            if src_dead || tgt_dead {
                pruned_edges.push(json!({
                    "id": e.id,
                    "source_entity": e.source_entity,
                    "target_entity": e.target_entity,
                    "relation": e.relation,
                    "reason": if src_dead && tgt_dead {
                        "both_entities_missing"
                    } else if src_dead {
                        "source_entity_missing"
                    } else {
                        "target_entity_missing"
                    }
                }));
                continue;
            }
        }
        if related_edges.len() < 40 {
            related_edges.push(e);
        }
    }

    let mut matched_playbooks: Vec<(usize, &Playbook)> = Vec::new();
    for pb in &playbooks {
        if let Some(ref fpf) = fp_filter
            && !pb
                .anchor_files
                .iter()
                .any(|a| a.to_lowercase().contains(fpf))
        {
            continue;
        }
        let mut score = if q_raw.is_empty() { 10 } else { 0 };
        if !q_raw.is_empty() {
            if pb.title.to_lowercase().contains(&q_raw) {
                score += 50;
            }
            if pb.trigger.to_lowercase().contains(&q_raw)
                || pb.summary.to_lowercase().contains(&q_raw)
            {
                score += 25;
            }
            if pb
                .anchor_files
                .iter()
                .any(|a| a.to_lowercase().contains(&q_raw))
            {
                score += 40;
            }
            if pb
                .environment
                .iter()
                .chain(pb.pitfalls.iter())
                .chain(pb.verify_commands.iter())
                .any(|s| s.to_lowercase().contains(&q_raw))
            {
                score += 20;
            }
        }
        if score > 0 {
            matched_playbooks.push((score, pb));
        }
    }
    matched_playbooks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.updated_at.cmp(&a.1.updated_at)));
    matched_playbooks.truncate(limit.clamp(1, 20));

    let class_hits: Vec<Value> = scored_nodes
        .iter()
        .map(|(score, n)| {
            let live = liveness.entities.get(&n.id);
            let status = live.map(|s| s.status).unwrap_or(PortStatus::Ok);
            let mut obj = json!({
                "id": n.id,
                "namespace": n.namespace,
                "name": n.name,
                "qualified_name": format!("{}.{}", n.namespace, n.name),
                "source_kind": n.source_kind,
                "module_file": n.module_file,
                "extends": n.extends,
                "summary": n.summary,
                "entity_kind": n.entity_kind,
                "tags": n.tags,
                "domain": n.domain,
                "anchors": n.anchors,
                "rules": n.rules,
                "methods": n.ports.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
                "liveness": status,
                "score": score
            });
            if let Some(s) = live
                && status != PortStatus::Ok
            {
                if !s.missing_anchors.is_empty() {
                    obj["missing_anchors"] = json!(s.missing_anchors);
                }
                if !s.missing_ports.is_empty() {
                    obj["missing_ports"] = json!(s.missing_ports);
                }
                if s.relations_pruned {
                    obj["relations_pruned"] = json!(true);
                    obj["pruned_relation_count"] = json!(s.pruned_relation_count);
                }
            }
            obj
        })
        .collect();

    let minimal_updates: Vec<&MinimalUpdateItem> = if liveness.has_live_workspace_code {
        liveness
            .minimal_updates
            .iter()
            .filter(|item| matched_ids.contains(item.target_id.as_str()))
            .collect()
    } else {
        Vec::new()
    };

    let pb_hits: Vec<Value> = matched_playbooks
        .iter()
        .map(|(score, pb)| {
            json!({
                "id": pb.id,
                "title": pb.title,
                "trigger": pb.trigger,
                "summary": pb.summary,
                "anchor_files": pb.anchor_files,
                "environment": pb.environment,
                "pitfalls": pb.pitfalls,
                "verify_commands": pb.verify_commands,
                "pinned": pb.pinned,
                "source": pb.source,
                "score": score
            })
        })
        .collect();

    Ok(json!({
        "namespaces": kg.namespaces,
        "total_classes": kg.nodes.len(),
        "total_edges": kg.edges.len(),
        "classes": class_hits,
        "edges": related_edges,
        "pruned_edges": pruned_edges,
        "minimal_updates": minimal_updates,
        "playbooks": pb_hits,
        "similar_pairs": kg.similar_pairs
    }))
}

/// Find the shortest relationship path between two classes in the Knowledge Graph (BFS).
pub(super) fn shortest_path(
    store: &Store,
    from: &str,
    to: &str,
    max_depth: usize,
) -> Result<Value> {
    let kg = build_knowledge_graph(store)?;
    let liveness = super::verify::inspect_kg_top_down(store, &kg, None);
    let resolve = |q: &str| -> Option<String> {
        let ql = q.trim().to_lowercase();
        kg.nodes
            .iter()
            .find(|n| {
                n.id.to_lowercase() == ql
                    || format!("{}.{}", n.namespace, n.name).to_lowercase() == ql
                    || n.name.to_lowercase() == ql
            })
            .map(|n| n.id.clone())
    };
    let Some(start) = resolve(from) else {
        return Ok(json!({"found": false, "error": format!("source class `{from}` not found")}));
    };
    let Some(goal) = resolve(to) else {
        return Ok(json!({"found": false, "error": format!("target class `{to}` not found")}));
    };
    if liveness.has_live_workspace_code {
        for (role, id) in [("source", &start), ("target", &goal)] {
            if let Some(ent) = liveness.entities.get(id)
                && ent.status == PortStatus::Missing
            {
                return Ok(json!({
                    "found": false,
                    "pruned": true,
                    "reason": format!("{role}_entity_missing"),
                    "missing_entity": id,
                    "semantic_anchors": ent.semantic_anchors,
                    "missing_anchors": ent.missing_anchors,
                    "repair_hint": "Entity's local code anchors vanished; its relations were short-circuit pruned. Re-bind this stable semantic anchor or call `blueprint__prune_stale({})`."
                }));
            }
        }
    }
    if start == goal {
        return Ok(json!({"found": true, "nodes": [start], "edges": []}));
    }

    let mut adj: BTreeMap<&str, Vec<(&str, &KgEdge)>> = BTreeMap::new();
    let mut pruned_edges_skipped = 0usize;
    for edge in &kg.edges {
        if liveness.has_live_workspace_code {
            let src_dead = liveness
                .entities
                .get(&edge.source_entity)
                .is_some_and(|s| s.status == PortStatus::Missing);
            let tgt_dead = liveness
                .entities
                .get(&edge.target_entity)
                .is_some_and(|s| s.status == PortStatus::Missing);
            if src_dead || tgt_dead {
                pruned_edges_skipped += 1;
                continue;
            }
        }
        adj.entry(edge.source_entity.as_str())
            .or_default()
            .push((edge.target_entity.as_str(), edge));
        adj.entry(edge.target_entity.as_str())
            .or_default()
            .push((edge.source_entity.as_str(), edge));
    }

    let cap = max_depth.clamp(1, 10);
    let mut visited = BTreeSet::<String>::from([start.clone()]);
    let mut queue: VecDeque<(String, Vec<String>, Vec<KgEdge>)> =
        VecDeque::from([(start.clone(), vec![start.clone()], Vec::new())]);

    while let Some((cur, path_nodes, path_edges)) = queue.pop_front() {
        if path_edges.len() >= cap {
            continue;
        }
        if let Some(neighbors) = adj.get(cur.as_str()) {
            for &(next, edge) in neighbors {
                if !visited.insert(next.to_owned()) {
                    continue;
                }
                let mut next_nodes = path_nodes.clone();
                next_nodes.push(next.to_owned());
                let mut next_edges = path_edges.clone();
                next_edges.push((*edge).clone());
                if next == goal {
                    return Ok(json!({
                        "found": true,
                        "hops": next_edges.len(),
                        "nodes": next_nodes,
                        "edges": next_edges,
                        "pruned_edges_skipped": pruned_edges_skipped
                    }));
                }
                queue.push_back((next.to_owned(), next_nodes, next_edges));
            }
        }
    }

    Ok(json!({
        "found": false,
        "from": start,
        "to": goal,
        "max_depth": cap,
        "pruned_edges_skipped": pruned_edges_skipped
    }))
}
