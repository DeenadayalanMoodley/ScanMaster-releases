//! Loads misaki's US-English pronunciation dictionaries (`us_gold.json` /
//! `us_silver.json`, Apache-2.0) - direct port of `KokoroLexiconData.cs`.
//! Entries are either a plain IPA string or a tag-keyed map (a word whose
//! pronunciation depends on its part of speech), always with a "DEFAULT"
//! fallback.

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub enum LexiconEntry {
    Simple(String),
    Tagged(HashMap<String, Option<String>>),
}

impl LexiconEntry {
    fn from_json(value: &serde_json::Value) -> Self {
        if let Some(s) = value.as_str() {
            return LexiconEntry::Simple(s.to_string());
        }
        let mut tagged = HashMap::new();
        if let Some(obj) = value.as_object() {
            for (k, v) in obj {
                tagged.insert(k.clone(), v.as_str().map(|s| s.to_string()));
            }
        }
        LexiconEntry::Tagged(tagged)
    }
}

pub fn parse(json: &str) -> Result<HashMap<String, LexiconEntry>, String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("invalid lexicon JSON: {e}"))?;
    let mut result = HashMap::new();
    if let Some(obj) = root.as_object() {
        for (k, v) in obj {
            result.insert(k.clone(), LexiconEntry::from_json(v));
        }
    }
    Ok(result)
}

pub fn load(path: &Path) -> Result<HashMap<String, LexiconEntry>, String> {
    let json = std::fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    parse(&json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_simple_and_tagged_entries() {
        let json = r#"{"cat": "kˈæt", "read": {"VB": "ɹˈid", "VBD": "ɹˈɛd", "DEFAULT": "ɹˈid"}}"#;
        let map = parse(json).unwrap();
        assert!(matches!(map.get("cat"), Some(LexiconEntry::Simple(s)) if s == "kˈæt"));
        match map.get("read") {
            Some(LexiconEntry::Tagged(t)) => {
                assert_eq!(t.get("VB"), Some(&Some("ɹˈid".to_string())));
                assert_eq!(t.get("DEFAULT"), Some(&Some("ɹˈid".to_string())));
            }
            _ => panic!("expected tagged entry"),
        }
    }
}
