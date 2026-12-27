// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bundled pack is fixed at build time. An id is never a path.
use super::{Deserialize, JsonSchema, Value, json};

const GUIDES: [(&str, &str); 3] = [
    ("core", include_str!("../../../../packs/agent-knowledge/guides/core.md")),
    ("pop-form", include_str!("../../../../packs/agent-knowledge/guides/pop-form.md")),
    ("house", include_str!("../../../../packs/agent-knowledge/guides/house.md")),
];
const PATTERNS: [&str; 2] = [
    include_str!("../../../../packs/agent-knowledge/patterns/pop-form.jsonl"),
    include_str!("../../../../packs/agent-knowledge/patterns/house.jsonl"),
];

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// Exact guide or pattern id from the index.
    pub id: Option<String>,
    /// Up to 128 bytes of search terms. All words must occur in a pattern.
    pub query: Option<String>,
}

pub(super) fn lookup(p: Lookup) -> Result<Value, &'static str> {
    if p.id.is_some() && p.query.is_some() {
        return Err("give either id or query");
    }
    let id = p.id.as_deref().map(str::trim);
    if let Some((name, text)) = GUIDES.iter().find(|(name, _)| Some(*name) == id) {
        return Ok(json!({"id":name,"guide":text}));
    }
    if p.query.as_ref().is_some_and(|q| q.len() > 128 || q.trim().is_empty()) {
        return Err("query must contain words and fit in 128 bytes");
    }
    let query = p.query.as_deref().unwrap_or_default().to_lowercase();
    let mut patterns = Vec::new();
    for line in PATTERNS.into_iter().flat_map(str::lines).filter(|line| !line.trim().is_empty()) {
        if !query.is_empty() {
            let lower = line.to_lowercase();
            if !query.split_whitespace().all(|word| lower.contains(word)) {
                continue;
            }
        }
        let record: Value = serde_json::from_str(line).map_err(|_| "invalid bundled pattern")?;
        let key = record.get("id").and_then(Value::as_str).ok_or("missing pattern id")?;
        if let Some(id) = id {
            if id == key {
                return Ok(record);
            }
        } else if query.is_empty() {
            patterns.push(json!(key));
        } else {
            patterns.push(record);
        }
    }
    if id.is_some() {
        return Err("unknown guide or pattern id");
    }
    if query.is_empty() {
        return Ok(json!({"guides":GUIDES.map(|(name,_)| name),"patterns":patterns}));
    }
    Ok(json!({"patterns":patterns}))
}

#[test]
fn every_pack_entry_is_retrievable_by_unique_id() {
    let index = lookup(Lookup { id: None, query: None }).unwrap();
    let mut seen = std::collections::HashSet::new();
    for group in ["guides", "patterns"] {
        for key in index[group].as_array().unwrap() {
            let id = key.as_str().unwrap();
            assert!(seen.insert(id));
            let item = lookup(Lookup { id: Some(id.into()), query: None }).unwrap();
            assert_eq!(item["id"], id);
            if group == "patterns" {
                assert_eq!(item["license"], "CC0-1.0");
            } else {
                assert!(item["guide"].as_str().unwrap().contains(&format!("name: {id}")));
            }
        }
    }
    assert_eq!(seen.len(), 40);
    assert!(lookup(Lookup { id: Some("../core".into()), query: None }).is_err());
    assert!(lookup(Lookup { id: None, query: Some(" ".into()) }).is_err());
    assert!(lookup(Lookup { id: Some("house".into()), query: Some("kick".into()) }).is_err());
}
