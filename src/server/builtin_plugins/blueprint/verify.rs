use super::{
    knowledge_graph::{self, KgNode, KnowledgeGraphSnapshot},
    model::*,
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
};

fn is_resource_ref(value: &str) -> bool {
    ["https://", "http://", "db://", "ssh://", "doc://", "session://"]
        .iter().any(|prefix| value.to_ascii_lowercase().starts_with(prefix))
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.current_dir(root)
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd.output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn changes(root: &Path, base: Option<&str>) -> (Option<String>, BTreeSet<String>, bool) {
    let head = git(root, &["rev-parse", "--verify", "HEAD"])
        .map(|v| String::from_utf8_lossy(&v).trim().to_owned());
    let prefix = git(root, &["rev-parse", "--show-prefix"]).unwrap_or_default();
    let prefix = String::from_utf8_lossy(&prefix);
    let mut files = BTreeSet::new();
    let mut base_commit_missing = false;
    if let Some(status) = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--",
            ".",
        ],
    ) {
        for row in status.split(|&b| b == 0).filter(|row| row.len() > 3) {
            let path = String::from_utf8_lossy(&row[3..]);
            if let Some(path) = path.strip_prefix(prefix.trim_end_matches('\n')) {
                files.insert(path.to_owned());
            }
        }
    }
    // Only object IDs are accepted here, never user-supplied Git options or revision syntax.
    if let Some(base) = base.filter(|base| {
        (4..=64).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_hexdigit())
    }) {
        if let Some(diff) = git(
            root,
            &[
                "diff",
                "--name-only",
                "--no-renames",
                "--no-ext-diff",
                "--relative",
                "-z",
                &format!("{base}..HEAD"),
                "--",
                ".",
            ],
        ) {
            files.extend(
                diff.split(|&b| b == 0)
                    .filter(|p| !p.is_empty())
                    .map(|p| String::from_utf8_lossy(p).into_owned()),
            );
        } else if head.is_some() {
            // Repo exists and has HEAD, but `last_synced_commit` is no longer reachable (e.g. rebase/amend).
            base_commit_missing = true;
        }
    }
    files.retain(|p| !p.starts_with(".quickagent/blueprint/"));
    (head, files, base_commit_missing)
}

fn symbol_in_lines(symbol: &str, lines: &[&str]) -> Option<usize> {
    let matches = |line: &str| {
        line.match_indices(symbol).any(|(i, _)| {
            let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
            (!symbol.chars().next().is_some_and(ident)
                || !line[..i].chars().next_back().is_some_and(ident))
                && (!symbol.chars().next_back().is_some_and(ident)
                    || !line[i + symbol.len()..].chars().next().is_some_and(ident))
        })
    };
    lines
        .iter()
        .enumerate()
        .find(|(_, l)| matches(l))
        .map(|(i, _)| i + 1)
}

fn split_local_anchor(raw: &str) -> Option<(String, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || is_resource_ref(trimmed) {
        return None;
    }
    let (path_part, symbol_part) = match trimmed.split_once('#') {
        Some((file, sym)) => {
            let sym = sym.trim();
            (file.trim(), (!sym.is_empty()).then(|| sym.to_owned()))
        }
        None => (trimmed, None),
    };
    // Strip optional trailing `:line` or `:line-line` suffix without mangling Windows drive letters (`C:/...`).
    let path_clean = if let Some((head, tail)) = path_part.rsplit_once(':')
        && !head.is_empty()
        && head.len() > 1
        && tail
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'-')
        && !tail.is_empty()
    {
        head
    } else {
        path_part
    };
    let norm = normalize_rel_path(path_clean);
    if norm.is_empty() {
        return None;
    }
    Some((norm, symbol_part))
}

fn collect_node_semantic_anchors(node: &KgNode) -> Vec<String> {
    let mut out = Vec::new();
    let mut push = |val: &str| {
        let trimmed = val.trim();
        if !trimmed.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
        }
    };
    push(&node.domain);
    for tag in &node.tags {
        push(tag);
    }
    if let Some(kind) = node.entity_kind.as_deref() {
        push(kind);
    }
    push(&node.name);
    out
}

fn collect_node_local_anchors(node: &KgNode) -> Vec<(String, Option<String>)> {
    let mut anchors = Vec::new();
    let mut seen = BTreeSet::<(String, Option<String>)>::new();
    let mut push = |raw: &str| {
        if let Some(pair) = split_local_anchor(raw)
            && seen.insert(pair.clone())
        {
            anchors.push(pair);
        }
    };
    for raw in &node.anchors {
        push(raw);
    }
    for prop in &node.properties {
        match prop.kind {
            PropertyKind::File | PropertyKind::Symbol => {
                if prop.value.contains('/') || prop.value.contains('\\') || prop.value.contains('#') {
                    push(&prop.value);
                }
            }
            _ => {}
        }
    }
    anchors
}

/// Fast O(1) directory check: returns true if the workspace has real source/content outside
/// `.quickagent`, `.git`, and `.codex-workspace-mcp`.
pub(super) fn workspace_has_live_code(root: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(root) else {
        return false;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !matches!(
            name_str.as_ref(),
            ".quickagent" | ".git" | ".codex-workspace-mcp"
        ) {
            return true;
        }
    }
    false
}

/// Top-down ("由大到小") Knowledge Graph liveness inspection & minimal dirty-cut calculator:
/// 1. Level 1 (Stable Semantic Anchors): concept/abstract entities without local code anchors stay `Ok`.
/// 2. Level 2 (Entity Liveness + Short-Circuit): check entity's local code anchor files/symbols first.
///    If ALL local anchors of an entity disappeared externally, mark the entity `Missing`, skip port checks,
///    and immediately prune ALL incident relations without wasting edge verification work.
/// 3. Level 3 (Relation Drill-Down): ONLY for edges whose BOTH endpoints are alive, verify concrete
///    method/port endpoints and report `drifted_relations`.
/// 4. Level 4 (Minimal Dirty Cut): output exact minimal surgical update items (`minimal_updates`).
pub(super) fn inspect_kg_top_down(
    store: &Store,
    kg: &KnowledgeGraphSnapshot,
    changed_files: Option<&BTreeSet<String>>,
) -> KgSyncSnapshot {
    let has_live_workspace_code = workspace_has_live_code(&store.root);
    let mut sources = BTreeMap::<String, Option<String>>::new();
    let mut load_source = |path: &str| -> Option<String> {
        let norm = normalize_rel_path(path);
        sources
            .entry(norm.clone())
            .or_insert_with(|| store.source(&norm).ok().flatten())
            .clone()
    };

    let mut snap = KgSyncSnapshot {
        has_live_workspace_code,
        ..Default::default()
    };
    let mut node_by_id = BTreeMap::<&str, &KgNode>::new();

    // L1 + L2: Entity liveness check & short-circuit pruning
    for node in &kg.nodes {
        node_by_id.insert(node.id.as_str(), node);
        let semantic_anchors = collect_node_semantic_anchors(node);
        let local_anchors = collect_node_local_anchors(node);
        let mut liveness = KgEntityLiveness {
            entity_id: node.id.clone(),
            qualified_name: format!("{}.{}", node.namespace, node.name),
            status: PortStatus::Ok,
            semantic_anchors,
            local_anchor_count: local_anchors.len(),
            alive_anchor_count: 0,
            missing_anchors: Vec::new(),
            drifted_anchors: Vec::new(),
            missing_ports: Vec::new(),
            relations_pruned: false,
            pruned_relation_count: 0,
        };

        if local_anchors.is_empty() {
            // Pure concept / stable semantic anchor / resource ref without local code files.
            snap.entities.insert(node.id.clone(), liveness);
            continue;
        }

        let mut alive_file_sources: Vec<(String, String)> = Vec::new();
        for (file_path, opt_sym) in &local_anchors {
            let label = match opt_sym {
                Some(sym) => format!("{file_path}#{sym}"),
                None => file_path.clone(),
            };
            let Some(src) = load_source(file_path) else {
                liveness.missing_anchors.push(label);
                continue;
            };
            if let Some(sym) = opt_sym {
                let flines: Vec<&str> = src.lines().collect();
                if symbol_in_lines(sym, &flines).is_some() {
                    liveness.alive_anchor_count += 1;
                    alive_file_sources.push((file_path.clone(), src));
                } else {
                    liveness.missing_anchors.push(label);
                }
            } else {
                liveness.alive_anchor_count += 1;
                if changed_files.is_some_and(|set| set.contains(file_path)) {
                    liveness.drifted_anchors.push(label);
                }
                alive_file_sources.push((file_path.clone(), src));
            }
        }

        // Top-down short-circuit: entity vanished -> drop relations immediately, skip port checks!
        if liveness.alive_anchor_count == 0 {
            liveness.status = PortStatus::Missing;
            liveness.relations_pruned = true;
            snap.pruned_entities.push(node.id.clone());
            snap.entities.insert(node.id.clone(), liveness);
            continue;
        }

        // Entity is alive -> drill down into method/port anchors!
        let mut verified_symbol_ports = 0usize;
        for port in &node.ports {
            let mut port_missing = false;
            if !port.reads.is_empty() {
                let mut local_port_files = 0usize;
                let mut alive_port_files = 0usize;
                for raw_ref in &port.reads {
                    if let Some((pf, psym)) = split_local_anchor(raw_ref) {
                        local_port_files += 1;
                        if let Some(src) = load_source(&pf) {
                            if let Some(sym) = psym {
                                let lines: Vec<&str> = src.lines().collect();
                                if symbol_in_lines(&sym, &lines).is_some() {
                                    alive_port_files += 1;
                                }
                            } else {
                                alive_port_files += 1;
                            }
                        }
                    }
                }
                if local_port_files > 0 && alive_port_files == 0 {
                    port_missing = true;
                }
            } else if node.source_kind == "entity"
                && let Some(sym) = port.symbol.as_deref().filter(|s| !s.is_empty())
            {
                let found = alive_file_sources.iter().any(|(_, src)| {
                    let lines: Vec<&str> = src.lines().collect();
                    symbol_in_lines(sym, &lines).is_some()
                });
                if found {
                    verified_symbol_ports += 1;
                } else {
                    port_missing = true;
                }
            }
            if port_missing {
                liveness.missing_ports.push(port.id.clone());
            }
        }

        // Symbol-level drift immunity: if file was touched in git, yet all local anchors exist
        // AND all explicit symbol ports are still intact, avoid false-positive drift noise.
        if liveness.missing_anchors.is_empty()
            && liveness.missing_ports.is_empty()
            && verified_symbol_ports > 0
            && !liveness.drifted_anchors.is_empty()
        {
            liveness.drifted_anchors.clear();
        }

        if !liveness.missing_anchors.is_empty()
            || !liveness.drifted_anchors.is_empty()
            || !liveness.missing_ports.is_empty()
        {
            liveness.status = PortStatus::Drifted;
            snap.drifted_entities.push(node.id.clone());
        }
        snap.entities.insert(node.id.clone(), liveness);
    }

    // L3: Relation cascade pruning + drill-down on live endpoints ONLY
    for edge in &kg.edges {
        let src_missing = snap
            .entities
            .get(&edge.source_entity)
            .is_some_and(|s| s.status == PortStatus::Missing);
        let tgt_missing = snap
            .entities
            .get(&edge.target_entity)
            .is_some_and(|s| s.status == PortStatus::Missing);
        if src_missing || tgt_missing {
            let reason = match (src_missing, tgt_missing) {
                (true, true) => "both_entities_missing",
                (true, false) => "source_entity_missing",
                (false, true) => "target_entity_missing",
                (false, false) => unreachable!(),
            };
            if src_missing
                && let Some(ent) = snap.entities.get_mut(&edge.source_entity)
            {
                ent.pruned_relation_count += 1;
            }
            if tgt_missing
                && edge.target_entity != edge.source_entity
                && let Some(ent) = snap.entities.get_mut(&edge.target_entity)
            {
                ent.pruned_relation_count += 1;
            }
            snap.pruned_relations.push(PrunedRelation {
                edge_id: edge.id.clone(),
                source_entity: edge.source_entity.clone(),
                target_entity: edge.target_entity.clone(),
                relation: edge.relation,
                origin: edge.origin.clone(),
                reason: reason.into(),
            });
            continue;
        }

        // Both endpoints are alive -> verify concrete port anchors referenced by this edge
        let is_concrete_port = |port: &str| {
            !port.is_empty() && port != "__extends__" && !port.starts_with("prop:")
        };
        let src_port_missing = is_concrete_port(&edge.source_port)
            && snap
                .entities
                .get(&edge.source_entity)
                .is_some_and(|s| s.missing_ports.iter().any(|p| p == &edge.source_port));
        let tgt_port_missing = is_concrete_port(&edge.target_port)
            && snap
                .entities
                .get(&edge.target_entity)
                .is_some_and(|s| s.missing_ports.iter().any(|p| p == &edge.target_port));
        if src_port_missing || tgt_port_missing {
            let reason = match (src_port_missing, tgt_port_missing) {
                (true, true) => "both_relation_ports_missing",
                (true, false) => "source_port_missing",
                (false, true) => "target_port_missing",
                (false, false) => unreachable!(),
            };
            snap.drifted_relations.push(DriftedRelation {
                edge_id: edge.id.clone(),
                source_entity: edge.source_entity.clone(),
                source_port: edge.source_port.clone(),
                target_entity: edge.target_entity.clone(),
                target_port: edge.target_port.clone(),
                relation: edge.relation,
                origin: edge.origin.clone(),
                reason: reason.into(),
            });
        }
    }

    // L4: Build minimal dirty-cut update plan
    for id in &snap.pruned_entities {
        if let Some(ent) = snap.entities.get(id) {
            let module_file = node_by_id
                .get(id.as_str())
                .and_then(|n| n.module_file.clone());
            snap.minimal_updates.push(MinimalUpdateItem {
                kind: "prune_entity_and_relations".into(),
                target_id: id.clone(),
                module_file,
                semantic_anchors: ent.semantic_anchors.clone(),
                reason: format!(
                    "all {} local code anchor(s) vanished ({}); {} incident relation(s) short-circuit pruned",
                    ent.local_anchor_count,
                    ent.missing_anchors.join(", "),
                    ent.pruned_relation_count
                ),
                suggested_action: "Run `blueprint__prune_stale({})` to drop stale relations, or re-bind this stable semantic anchor to its relocated file via `blueprint__patch_class_metadata`.".into(),
            });
        }
    }
    for id in &snap.drifted_entities {
        if let Some(ent) = snap.entities.get(id) {
            let module_file = node_by_id
                .get(id.as_str())
                .and_then(|n| n.module_file.clone());
            let mut details = Vec::new();
            if !ent.missing_anchors.is_empty() {
                details.push(format!("missing anchors: {}", ent.missing_anchors.join(", ")));
            }
            if !ent.missing_ports.is_empty() {
                details.push(format!("missing ports: {}", ent.missing_ports.join(", ")));
            }
            if !ent.drifted_anchors.is_empty() {
                details.push(format!("changed files: {}", ent.drifted_anchors.join(", ")));
            }
            snap.minimal_updates.push(MinimalUpdateItem {
                kind: "reanchor_entity".into(),
                target_id: id.clone(),
                module_file,
                semantic_anchors: ent.semantic_anchors.clone(),
                reason: details.join("; "),
                suggested_action: "Patch only this entity's anchors/methods (`blueprint__patch_class_metadata` or `blueprint__upsert_class_method`) instead of refreshing the whole blueprint.".into(),
            });
        }
    }
    for rel in &snap.drifted_relations {
        snap.minimal_updates.push(MinimalUpdateItem {
            kind: "reverify_relation".into(),
            target_id: rel.edge_id.clone(),
            module_file: None,
            semantic_anchors: Vec::new(),
            reason: format!(
                "{:?} ({} -> {}): {}",
                rel.relation,
                rel.source_entity,
                rel.target_entity,
                rel.reason
            ),
            suggested_action: "Update or remove only this edge via `blueprint__upsert_relations` / `blueprint__set_class_relation`.".into(),
        });
    }

    snap
}

#[derive(Debug, Serialize)]
pub(super) struct PruneStaleReport {
    pub dry_run: bool,
    pub pruned_entities: Vec<String>,
    pub pruned_semantic_relations: Vec<String>,
    pub pruned_legacy_entities: Vec<String>,
    pub pruned_legacy_edges: usize,
    pub updated_synced_commit: Option<String>,
    pub remaining_minimal_updates: Vec<MinimalUpdateItem>,
}

/// Deterministic, zero-LLM self-healing for externally deleted/moved code:
/// drops dangling semantic relations in `relations.json` and dead legacy entities/edges whose
/// local code anchors completely vanished, leaving only minimal surgical re-anchor tasks for
/// living/JS entities.
pub(super) fn prune_stale(store: &Store, dry_run: bool) -> Result<PruneStaleReport> {
    let kg = knowledge_graph::build_knowledge_graph(store)?;
    let snap = inspect_kg_top_down(store, &kg, None);
    let dead_ids: BTreeSet<&str> = snap.pruned_entities.iter().map(String::as_str).collect();

    // 1. Identify dangling semantic relations in `relations.json`
    let rel_store = store.relations().unwrap_or_default();
    let mut kept_relations = Vec::with_capacity(rel_store.relations.len());
    let mut pruned_semantic_relations = Vec::new();
    for rel in rel_store.relations {
        if dead_ids.contains(rel.source_entity.as_str())
            || dead_ids.contains(rel.target_entity.as_str())
        {
            pruned_semantic_relations.push(rel.id.clone());
        } else {
            kept_relations.push(rel);
        }
    }

    // 2. Identify dead legacy entities in `entities.json` (non-`js:` entries)
    let legacy_store = store.entities().unwrap_or_default();
    let pruned_legacy_entities: Vec<String> = legacy_store
        .entities
        .iter()
        .filter(|e| dead_ids.contains(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect();
    let pruned_legacy_set: BTreeSet<&str> =
        pruned_legacy_entities.iter().map(String::as_str).collect();

    let mut pruned_legacy_edges = 0usize;
    let manifest = store.manifest()?;
    let graphs = manifest
        .as_ref()
        .map(|m| store.all_graphs(m))
        .transpose()?
        .unwrap_or_default();
    if !pruned_legacy_set.is_empty() {
        for g in &graphs {
            pruned_legacy_edges += g
                .edges
                .iter()
                .filter(|edge| {
                    pruned_legacy_set.contains(edge.source_entity.as_str())
                        || pruned_legacy_set.contains(edge.target_entity.as_str())
                })
                .count();
        }
    }

    let mut updated_synced_commit = None;
    if !dry_run {
        if !pruned_semantic_relations.is_empty() {
            store.upsert_relations(kept_relations, true)?;
        }
        if !pruned_legacy_entities.is_empty() {
            store.upsert_entities(EntityUpdate {
                remove_entity_ids: pruned_legacy_entities.clone(),
                ..Default::default()
            })?;
            for g in &graphs {
                let nodes: Vec<GraphNode> = g
                    .nodes
                    .iter()
                    .filter(|n| !pruned_legacy_set.contains(n.entity_id.as_str()))
                    .cloned()
                    .collect();
                let edges: Vec<BlueprintEdge> = g
                    .edges
                    .iter()
                    .filter(|e| {
                        !pruned_legacy_set.contains(e.source_entity.as_str())
                            && !pruned_legacy_set.contains(e.target_entity.as_str())
                    })
                    .cloned()
                    .collect();
                if nodes.len() != g.nodes.len() || edges.len() != g.edges.len() {
                    store.upsert_graph(
                        &g.meta.id,
                        GraphUpdate {
                            id: Some(g.meta.id.clone()),
                            nodes: Some(nodes),
                            edges: Some(edges),
                            ..Default::default()
                        },
                    )?;
                }
            }
        }
        // Recompute minimal remaining updates after pruning
        let remaining_kg = knowledge_graph::build_knowledge_graph(store)?;
        let (head_commit, changed, _) = changes(
            &store.root,
            manifest
                .as_ref()
                .and_then(|m| m.last_synced_commit.as_deref()),
        );
        let remaining_snap = inspect_kg_top_down(store, &remaining_kg, Some(&changed));
        if remaining_snap.minimal_updates.is_empty()
            && let Some(m) = store.manifest()?
            && head_commit.is_some()
            && m.last_synced_commit != head_commit
        {
            let _lock = store.write_lock();
            store.save_manifest(m, None, head_commit.clone())?;
            updated_synced_commit = head_commit;
        }
        return Ok(PruneStaleReport {
            dry_run,
            pruned_entities: snap.pruned_entities,
            pruned_semantic_relations,
            pruned_legacy_entities,
            pruned_legacy_edges,
            updated_synced_commit,
            remaining_minimal_updates: remaining_snap.minimal_updates,
        });
    }

    Ok(PruneStaleReport {
        dry_run,
        pruned_entities: snap.pruned_entities,
        pruned_semantic_relations,
        pruned_legacy_entities,
        pruned_legacy_edges,
        updated_synced_commit,
        remaining_minimal_updates: snap.minimal_updates,
    })
}

pub(super) fn verify(
    store: &Store,
    manifest: Option<&Manifest>,
    entities: &[Entity],
    graphs: &[BlueprintGraph],
    playbooks: &[Playbook],
) -> VerifyReport {
    let Some(manifest) = manifest else {
        return VerifyReport::default();
    };
    let (head_commit, changed, base_commit_missing) =
        changes(&store.root, manifest.last_synced_commit.as_deref());
    let loaded_graph_ids: BTreeSet<&str> = graphs.iter().map(|g| g.meta.id.as_str()).collect();
    let missing_graphs: Vec<String> = manifest
        .graphs
        .iter()
        .filter(|g| !loaded_graph_ids.contains(g.id.as_str()))
        .map(|g| g.id.clone())
        .collect();
    let mut report = VerifyReport {
        exists: true,
        head_commit,
        last_synced_commit: manifest.last_synced_commit.clone(),
        base_commit_missing,
        changed_files: changed.iter().cloned().collect(),
        missing_graphs,
        ..Default::default()
    };
    let mut affected = BTreeSet::new();
    let mut sources = BTreeMap::<String, Option<String>>::new();
    let mut load_source = |path: &str| -> Option<String> {
        let norm = normalize_rel_path(path);
        sources
            .entry(norm.clone())
            .or_insert_with(|| store.source(&norm).ok().flatten())
            .clone()
    };
    for e in entities {
        let mut status = EntityStatus::default();
        let file_norm = e.file_path.as_deref().map(normalize_rel_path);
        let file = file_norm.as_deref().and_then(&mut load_source);
        let file_is_local = file_norm.as_deref().is_some_and(|path| !is_resource_ref(path));
        let mut modified = file_is_local
            && file_norm.as_deref().is_some_and(|norm| changed.contains(norm));
        if file_is_local && file.is_none() {
            status.status = PortStatus::Missing;
        }
        // Check coarse-grained class properties (anchors: file / path#symbol).
        for prop in &e.properties {
            let anchor = match prop.kind {
                PropertyKind::File if is_resource_ref(&prop.value) => Anchor {
                    status: PortStatus::Ok,
                    suggested_line: None,
                },
                PropertyKind::File => {
                    let norm = normalize_rel_path(&prop.value);
                    let src = load_source(&norm);
                    if src.is_none() {
                        Anchor {
                            status: PortStatus::Missing,
                            suggested_line: None,
                        }
                    } else if changed.contains(&norm) {
                        modified = true;
                        Anchor {
                            status: PortStatus::Drifted,
                            suggested_line: None,
                        }
                    } else {
                        Anchor {
                            status: PortStatus::Ok,
                            suggested_line: None,
                        }
                    }
                }
                PropertyKind::Symbol => {
                    let (target_file, sym) = match prop.value.split_once('#') {
                        Some((f, s)) => (Some(normalize_rel_path(f)), s.trim()),
                        None => (file_norm.clone(), prop.value.trim()),
                    };
                    if let Some(f) = target_file {
                        if let Some(src) = load_source(&f) {
                            let flines: Vec<&str> = src.lines().collect();
                            if let Some(line) = symbol_in_lines(sym, &flines) {
                                if changed.contains(&f) {
                                    modified = true;
                                }
                                Anchor {
                                    status: PortStatus::Ok,
                                    suggested_line: Some(line),
                                }
                            } else {
                                Anchor {
                                    status: PortStatus::Missing,
                                    suggested_line: None,
                                }
                            }
                        } else {
                            Anchor {
                                status: PortStatus::Missing,
                                suggested_line: None,
                            }
                        }
                    } else {
                        Anchor {
                            status: PortStatus::Ok,
                            suggested_line: None,
                        }
                    }
                }
                PropertyKind::Config
                | PropertyKind::Env
                | PropertyKind::Rule
                | PropertyKind::ClassRef => Anchor {
                    status: PortStatus::Ok,
                    suggested_line: None,
                },
            };
            match anchor.status {
                PortStatus::Missing => status.status = PortStatus::Missing,
                PortStatus::Drifted if status.status != PortStatus::Missing => {
                    status.status = PortStatus::Drifted;
                }
                _ => {}
            }
            status.properties.insert(prop.id.clone(), anchor);
        }
        status.file_modified = modified;
        let lines = file
            .as_deref()
            .map(|s| s.lines().collect::<Vec<_>>())
            .unwrap_or_default();
        for port in &e.ports {
            let anchor = if status.status == PortStatus::Missing && file.is_none() {
                Anchor {
                    status: PortStatus::Missing,
                    suggested_line: None,
                }
            } else if e.file_path.is_none() {
                Anchor {
                    status: PortStatus::Ok,
                    suggested_line: None,
                }
            } else {
                check(port, &lines, modified)
            };
            match anchor.status {
                PortStatus::Ok => report.ok_ports += 1,
                PortStatus::Drifted => {
                    report.drifted_ports += 1;
                    if status.status != PortStatus::Missing {
                        status.status = PortStatus::Drifted;
                    }
                }
                PortStatus::Missing => {
                    report.missing_ports += 1;
                    status.status = PortStatus::Missing;
                }
            }
            status.ports.insert(port.id.clone(), anchor);
        }
        if modified && status.status == PortStatus::Ok {
            status.status = PortStatus::Drifted;
        }
        if modified || status.status != PortStatus::Ok {
            affected.insert(e.id.clone());
        }
        report.entities.insert(e.id.clone(), status);
    }
    report.affected_graphs = graphs
        .iter()
        .filter(|g| g.nodes.iter().any(|n| affected.contains(&n.entity_id)))
        .map(|g| g.meta.id.clone())
        .collect();
    for pb in playbooks {
        let mut status = PlaybookStatus::default();
        for raw_path in &pb.anchor_files {
            let norm = normalize_rel_path(raw_path);
            let exists = load_source(&norm).is_some();
            if !exists {
                status.missing_files.push(norm);
            } else if changed.contains(&norm) {
                status.changed_files.push(norm);
            }
        }
        if !status.missing_files.is_empty() {
            status.status = PortStatus::Missing;
            report.missing_playbooks += 1;
            report.affected_playbooks.push(pb.id.clone());
        } else if !status.changed_files.is_empty() {
            status.status = PortStatus::Drifted;
            report.drifted_playbooks += 1;
            report.affected_playbooks.push(pb.id.clone());
        } else {
            status.status = PortStatus::Ok;
            report.ok_playbooks += 1;
        }
        report.playbooks.insert(pb.id.clone(), status);
    }
    if let Ok(kg) = knowledge_graph::build_knowledge_graph(store)
        && (!kg.nodes.is_empty() || !kg.edges.is_empty())
    {
        let kg_snap = inspect_kg_top_down(store, &kg, Some(&changed));
        report.kg_entities = kg_snap.entities;
        report.pruned_entities = kg_snap.pruned_entities;
        report.pruned_relations = kg_snap.pruned_relations;
        report.drifted_relations = kg_snap.drifted_relations;
        report.minimal_updates = kg_snap.minimal_updates;
    }
    for pb in playbooks {
        if let Some(status) = report.playbooks.get(&pb.id)
            && status.status != PortStatus::Ok
        {
            report.minimal_updates.push(MinimalUpdateItem {
                kind: "refresh_playbook".into(),
                target_id: pb.id.clone(),
                module_file: None,
                semantic_anchors: vec![pb.title.clone()],
                reason: if !status.missing_files.is_empty() {
                    format!("missing anchor files: {}", status.missing_files.join(", "))
                } else {
                    format!("changed anchor files: {}", status.changed_files.join(", "))
                },
                suggested_action: "Re-verify and update only this playbook via `blueprint__upsert_playbook`.".into(),
            });
        }
    }
    report.affected_entities = affected.into_iter().collect();
    report.stale = report.base_commit_missing
        || !report.missing_graphs.is_empty()
        || !report.affected_entities.is_empty()
        || !report.affected_playbooks.is_empty()
        || !report.pruned_entities.is_empty()
        || !report.pruned_relations.is_empty()
        || !report.drifted_relations.is_empty()
        || (report.last_synced_commit.is_some()
            && report.head_commit != report.last_synced_commit
            && !report.changed_files.is_empty());
    report
}

fn check(port: &Port, lines: &[&str], modified: bool) -> Anchor {
    let mut anchor = Anchor {
        status: PortStatus::Ok,
        suggested_line: None,
    };
    if let Some(symbol) = port.symbol.as_deref().filter(|s| !s.is_empty()) {
        let matches = |line: &str| {
            line.match_indices(symbol).any(|(i, _)| {
                let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
                (!symbol.chars().next().is_some_and(ident)
                    || !line[..i].chars().next_back().is_some_and(ident))
                    && (!symbol.chars().next_back().is_some_and(ident)
                        || !line[i + symbol.len()..].chars().next().is_some_and(ident))
            })
        };
        if let Some(start) = port.line_start {
            let low = start.saturating_sub(6).min(lines.len());
            let high = port
                .line_end
                .unwrap_or(start)
                .saturating_add(5)
                .min(lines.len());
            if lines
                .get(low..high)
                .is_some_and(|r| r.iter().any(|line| matches(line)))
            {
                return anchor;
            }
        }
        if let Some(i) = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches(l))
            .min_by_key(|(i, _)| port.line_start.map_or(*i, |s| (i + 1).abs_diff(s)))
            .map(|(i, _)| i + 1)
        {
            if port.line_start.is_some() {
                anchor.status = PortStatus::Drifted;
            }
            anchor.suggested_line = Some(i);
        } else {
            anchor.status = PortStatus::Missing;
        }
    } else if let Some(start) = port.line_start {
        if start == 0 || port.line_end.unwrap_or(start) > lines.len() {
            anchor.status = PortStatus::Missing;
        } else if modified {
            anchor.status = PortStatus::Drifted;
        }
    }
    anchor
}

#[derive(Serialize)]
pub(super) struct SourceSnippet {
    pub file_path: String,
    pub line_start: usize,
    pub line_end: usize,
    pub lines: Vec<SourceLine>,
}
#[derive(Serialize)]
pub(super) struct SourceLine {
    pub line: usize,
    pub text: String,
}
pub(super) fn read_source_snippet(
    store: &Store,
    file_path: &str,
    start: usize,
    end: usize,
    context: usize,
) -> Result<SourceSnippet> {
    ensure!(
        start > 0 && end >= start && end - start < 300 && context <= 50,
        "invalid source range"
    );
    let source = store.source(file_path)?.context("source file not found")?;
    let from = start.saturating_sub(context).max(1);
    let lines = source
        .lines()
        .enumerate()
        .skip(from - 1)
        .take(end.saturating_add(context) - (from - 1))
        .map(|(i, text)| SourceLine {
            line: i + 1,
            text: text.chars().take(2000).collect(),
        })
        .collect::<Vec<_>>();
    ensure!(
        lines.last().is_some_and(|line| line.line >= start),
        "source start line is outside file"
    );
    Ok(SourceSnippet {
        file_path: file_path.into(),
        line_start: from,
        line_end: lines.last().unwrap().line,
        lines,
    })
}
