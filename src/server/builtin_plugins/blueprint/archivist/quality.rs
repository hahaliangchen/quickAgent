//! Validation for background writes only. A manual patch is not a turn summary.
use super::super::{js_modules, knowledge_graph, model, store::Store, turn_evidence};
use super::TurnEvidenceCard;
use anyhow::{Result, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::HashSet, path::Path, sync::LazyLock};

// Do not silently edit a model's prose. Reject the draft with an actionable error so it
// can resubmit a stable rule; the original observation remains in turn evidence.
fn transient(s: &str) -> bool {
    static RUN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:pid|进程号|进程\s*id)\s*[:：=#为]?\s*\d+|",
            r"(?:[01]?\d|2[0-3]):[0-5]\d:[0-5]\d|",
            r"(?:^|[^a-z])turn\s*#?\s*\d+|第\s*\d+\s*轮(?:实测|验证|归档)|",
            r"\d+\s*(?:passed\b|failed\b|ignored\b|项(?:测试)?通过)|",
            r"(?:本轮|本次|这次)(?:实测|运行结果|验证结果|共耗时)|",
            r"(?:/tmp/|/var/tmp/|[a-z]:[\\/]users[\\/][^\\/]+[\\/]appdata[\\/]local[\\/]temp[\\/])"
        ))
        .unwrap()
    });
    RUN.is_match(s)
}

fn stable(s: &str) -> Result<()> {
    ensure!(
        !transient(s),
        "运行数据只留在证据卡；去掉 PID、时刻、轮次、临时目录和测试计数，重写为通用规则"
    );
    ensure!(
        ![
            "旧规则已过时",
            "以下旧规则失效",
            "引用前先查",
            "旧限制已失效",
            "旧规则已失效"
        ]
        .iter()
        .any(|phrase| s.contains(phrase)),
        "不要追加免责声明；用 remove_rules 精确删除失效规则，核实后再 add_rules"
    );
    Ok(())
}

// Only flag identical constraints with different values. Never guess which value wins.
fn conflicting(a: &str, b: &str) -> bool {
    static LIMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:上限|最多|至多|最大|最少|下限|限额|不得超过|\bmax(?:imum)?\b|\blimit\b|<=|>=|≤|≥)"
    ).unwrap()
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());
    let compact = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
    if !LIMIT.is_match(a) || !NUMBER.is_match(a) || !NUMBER.is_match(b) {
        return false;
    }
    let (a, b) = (compact(a), compact(b));
    a != b && NUMBER.replace_all(&a, "#") == NUMBER.replace_all(&b, "#")
}

fn check_rules(existing: &[String], args: &Value) -> Result<()> {
    let remove = args["remove_rules"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    for old in remove {
        ensure!(
            existing.iter().any(|s| old == s.as_str()),
            "remove_rules 必须逐字匹配原规则，请重新 read_module"
        );
    }
    let mut retained: Vec<_> = existing
        .iter()
        .filter(|s| !remove.iter().any(|v| v == s.as_str()))
        .map(String::as_str)
        .collect();
    for rule in args["add_rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        stable(rule)?;
        ensure!(
            !remove.iter().any(|s| s == rule),
            "同一规则不可同时添加和删除"
        );
        ensure!(
            !retained.iter().any(|old| conflicting(old, rule)),
            "同一限制的新旧值冲突；请在同一次 patch 中用 remove_rules 删除原规则，并同步更新关系"
        );
        retained.push(rule);
    }
    stable(args["summary"].as_str().unwrap_or_default())
}

pub(super) fn validate(root: &Path, tool: &str, args: &Value) -> Result<()> {
    let store = Store::open(root)?;
    match tool {
        "blueprint__patch_class_metadata" => {
            let ns = args["namespace"].as_str().unwrap_or_default();
            let m = store
                .read_js_module(ns)?
                .ok_or_else(|| anyhow::anyhow!("先 read_module 确认 namespace"))?;
            let parsed = js_modules::parse_js_module(ns, &m.code)?;
            let class = parsed
                .classes
                .iter()
                .find(|c| args["class_name"] == c.name.as_str())
                .ok_or_else(|| anyhow::anyhow!("请按 read_module 返回的 class_name 选择已有类"))?;
            check_rules(&class.rules, args)?;
        }
        "blueprint__upsert_module" => {
            let ns = args["namespace"].as_str().unwrap_or_default();
            ensure!(
                store.read_js_module(ns)?.is_none(),
                "已有模块只能增量 patch_class_metadata，不可覆盖"
            );
            let m = js_modules::parse_js_module(ns, args["code"].as_str().unwrap_or_default())?;
            for class in m.classes {
                check_rules(
                    &[],
                    &json!({"add_rules":class.rules,"summary":class.summary}),
                )?;
            }
        }
        "blueprint__upsert_relations" => {
            ensure!(args["replace_all"] != true, "归档只能增量更新关系");
            let graph = knowledge_graph::build_knowledge_graph(&store)?;
            for edge in args["relations"].as_array().into_iter().flatten() {
                for key in ["source_entity", "target_entity"] {
                    ensure!(
                        graph.nodes.iter().any(|n| edge[key] == n.id.as_str()),
                        "{key} 必须是 search 返回的现有实体 ID，禁止写入示例关系"
                    );
                }
                for key in ["label", "invariant"] {
                    stable(edge[key].as_str().unwrap_or_default())?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn review(rules: &[String], summary: &str) -> Vec<&'static str> {
    let mut warnings = Vec::new();
    if transient(summary) || rules.iter().any(|s| transient(s)) {
        warnings.push("execution_details");
    }
    if rules
        .iter()
        .take(128)
        .enumerate()
        .any(|(i, rule)| rules[..i].iter().any(|s| conflicting(s, rule)))
    {
        warnings.push("conflicting_limits");
    }
    warnings
}

pub(super) fn anchor_path(raw: &str) -> Option<String> {
    let file = raw.split('#').next()?.split("::").next()?;
    model::clean_anchor_path(file)
}

// Freeze narrowly scoped evidence before the child starts. A blueprint anchor alone
// never authorizes a read. Do not grant a live filesystem tool to the child.
pub(super) fn reference_lines(store: &Store, card: &TurnEvidenceCard) -> Result<Vec<Value>> {
    if card.read_files.is_empty() {
        return Ok(Vec::new());
    }
    let graph = knowledge_graph::build_knowledge_graph(store)?;
    let anchors: HashSet<_> = graph
        .nodes
        .iter()
        .flat_map(|n| &n.anchors)
        .filter_map(|a| anchor_path(a))
        .collect();
    let mut evidence = Vec::new();
    let mut budget = 12 * 1024;
    for path in card
        .read_files
        .iter()
        .filter(|p| {
            anchors.contains(*p)
                && card.full_reads.contains(*p)
                && !card.edited_files.contains(*p)
                && turn_evidence::is_source_path(p)
                && !p.split('/').any(|part| part.starts_with('.'))
        })
        .take(6)
    {
        let Ok(Some(text)) = store.source(path) else {
            continue;
        };
        if text.len() > 1024 * 1024 {
            continue;
        }
        let mut lines = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.len() > 240 || line.starts_with("//") || line.starts_with('#') {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            if ["secret", "password", "api_key", "token", "private_key"]
                .iter()
                .any(|word| lower.contains(word))
            {
                continue;
            }
            let declaration = line
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|s| {
                    s.len() >= 5
                        && (card.assistant_summary.contains(s) || card.user_intent.contains(s))
                });
            if !declaration
                && ![".take(", "limit", "max_", ".retain("]
                    .iter()
                    .any(|s| lower.contains(s))
            {
                continue;
            }
            let entry = format!("{}: {line}", i + 1);
            if lines.len() >= 24 || entry.len() > budget {
                break;
            }
            budget -= entry.len();
            lines.push(entry);
        }
        if !lines.is_empty() {
            evidence.push(json!({"path":path,"lines":lines}));
        }
    }
    Ok(evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_constraints_replace_exact_old_rules_without_runtime_noise() {
        let old = vec!["证据卡上限 6 KB".to_string()];
        let mut patch = json!({"add_rules":["证据卡上限 64 KB"]});
        assert!(check_rules(&old, &patch).is_err());
        patch["remove_rules"] = json!(old);
        check_rules(&old, &patch).unwrap();
        assert!(check_rules(&old, &json!({"remove_rules":["证据卡上限"]})).is_err());
        for s in [
            "不要写入 PID 519037",
            "15:18:30",
            "71 passed",
            "turn 9 核对",
            "输出在 /tmp/example",
        ] {
            assert!(stable(s).is_err(), "{s}");
        }
        stable("按进程 PID 和启动路径核对是否重启，测试数以当轮实测为准").unwrap();
        assert_eq!(
            review(&[old[0].clone(), "证据卡上限 64 KB".into()], ""),
            ["conflicting_limits"]
        );
    }

    #[test]
    fn only_reference_files_read_and_previously_anchored() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .upsert_js_module(
                "ops.task",
                r#"export class Task { static anchors = ["one.rs#LIMIT", "two.rs"]; }"#,
            )
            .unwrap();
        for name in ["one.rs", "two.rs", "three.rs"] {
            std::fs::write(
                dir.path().join(name),
                "const LIMIT: usize = 42;\nconst SECRET_LIMIT: usize = 10;",
            )
            .unwrap();
        }
        let mut card = TurnEvidenceCard {
            read_files: vec!["one.rs".into(), "three.rs".into()],
            ..Default::default()
        };
        assert!(reference_lines(&store, &card).unwrap().is_empty());
        card.full_reads.extend(card.read_files.iter().cloned());
        let refs = reference_lines(&store, &card).unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0]["path"], "one.rs");
        assert_eq!(refs[0]["lines"], json!(["1: const LIMIT: usize = 42;"]));
        card.edited_files.push("one.rs".into());
        assert!(reference_lines(&store, &card).unwrap().is_empty());
        assert!(
            validate(
                dir.path(),
                "blueprint__upsert_relations",
                &json!({"relations":[{"source_entity":"x","target_entity":"y"}]})
            )
            .is_err()
        );
        assert!(
            validate(
                dir.path(),
                "blueprint__upsert_module",
                &json!({"namespace":"ops.task","code":"export class Another {}"})
            )
            .is_err()
        );
    }
}
