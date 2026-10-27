//! Portable Voice Creator frontend. NWU isiZulu/isiXhosa rules are CC BY 3.0;
//! attribution and the exact rules travel inside each frontend sidecar.
use std::collections::HashMap;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use std::sync::LazyLock;

pub struct VoiceCreatorFrontend {
    engine: String,
    lexicon: HashMap<String, String>,
    rules: Option<Vec<(String, String, String, String, bool)>>,
    post_rules: Option<Vec<(String, String, String, String, bool)>>,
    normalization: Option<Value>,
    overrides: Vec<Phrase>,
    text_pattern: Option<regex::Regex>,
    abbreviations: Vec<(Vec<String>, String)>,
}
struct Phrase { tokens: Vec<String>, spoken: String, phones: String }
fn validate_text_data(data: &Value, language: &str, large: bool) -> Result<(), String> {
    if data["Mode"].as_str() != Some(if language == "tn" { "setswana-text-v1" } else if large { "nguni-text-v2" } else { "nguni-text-v1" }) || data["Language"].as_str() != Some(language)
        || data["Digits"].as_array().map(Vec::len) != Some(10) || data["Months"].as_array().map(Vec::len) != Some(12) { return Err("Text normalization mismatch".into()); }
    for key in ["Digits", "Months"] {
        if data[key].as_array().unwrap().iter().any(|v| v.as_str().is_none_or(|s| s.is_empty())) { return Err("Invalid text labels".into()); }
    }
    for key in ["Numbers", "Labels", "Abbreviations", "Units", "Currencies"] {
        let values = data[key].as_object().ok_or("Missing text normalization table")?;
        if values.len() > 10000 || values.iter().any(|(k,v)| k.is_empty() || v.as_str().is_none_or(|s| s.is_empty())) { return Err("Invalid text normalization table".into()); }
    }
    for key in ["Decimal", "Minus", "Plus", "Hour", "Minute", "Second"] { if !data["Labels"][key].is_string() { return Err("Missing number label".into()); } }
    let pattern = data["NumericPattern"].as_str().ok_or("Missing numeric tokenizer")?;
    if pattern.len() > 4000 { return Err("Numeric pattern too long".into()); }
    regex::Regex::new(pattern).map_err(|e| e.to_string())?;
    if large {
        let scales = data["LargeScales"].as_array().ok_or("Missing large-number scales")?;
        if scales.len() != 2 { return Err("Invalid large-number scales".into()); }
        for (scale, value) in scales.iter().zip([1000000,1000]) {
            if scale["Value"].as_u64() != Some(value) || !scale["SingularLink"].is_string() || !scale["PluralLink"].is_string() { return Err("Invalid scale metadata".into()); }
            for n in 1..1000 { if scale["Forms"][n.to_string()].as_str().is_none_or(|s| s.is_empty()) || data["RemainderLinks"][n.to_string()].as_str().is_none_or(|s| s.is_empty()) { return Err("Missing scale/counting form".into()); } }
        }
    }
    Ok(())
}
fn text_pattern(data: &Value) -> Result<regex::Regex, String> {
    let pattern = format!(r"{}|[A-Za-z]+-?[0-9]+[A-Za-z0-9]*|[\p{{L}}\p{{M}}]+(?:['’\-][\p{{L}}\p{{M}}]+)*|\p{{N}}+|[^\s]", data["NumericPattern"].as_str().ok_or("Missing numeric pattern")?);
    regex::Regex::new(&pattern).map_err(|e| e.to_string())
}
fn text_tokens(text: &str, data: &Value) -> Result<Vec<String>, String> {
    let regex = text_pattern(data)?;
    Ok(regex.find_iter(&text.nfc().collect::<String>()).map(|m| m.as_str().to_string()).collect())
}
fn text_number(token: &str, data: &Value) -> Option<String> {
    if token.is_empty() || token.len() > 64 || !token.bytes().all(|b| b.is_ascii_digit()) { return None; }
    if (token.len() == 1 || !token.starts_with('0')) && data["Numbers"][token].is_string() { return data["Numbers"][token].as_str().map(str::to_string); }
    if !token.starts_with('0') && token.len() <= 9 {
        if let Some(scales) = data["LargeScales"].as_array() {
            let mut remaining: u64 = token.parse().ok()?; let mut result = String::new(); let mut prefix = "";
            let append = |out: &mut String, text: &str, prefix: &str, link: Option<&str>| {
                if out.is_empty() { out.push_str(text); }
                else {
                    let joined = link.map(str::to_string).unwrap_or_else(|| if let Some(join) = data["JoinWord"].as_str() { format!("{join} {text}") } else if text.starts_with('i') { format!("ne{}", &text[1..]) } else if text.starts_with('a') { format!("na{}", &text[1..]) } else { format!("na{text}") });
                    out.push(' '); out.push_str(prefix); out.push_str(&joined);
                }
            };
            for scale in scales {
                let value = scale["Value"].as_u64()?; let coefficient = remaining.checked_div(value)?;
                remaining %= value;
                if coefficient == 0 { continue; }
                append(&mut result, scale["Forms"][coefficient.to_string()].as_str()?, prefix, None);
                prefix = scale[if coefficient == 1 { "SingularLink" } else { "PluralLink" }].as_str()?;
            }
            if remaining > 0 { append(&mut result, data["Numbers"][remaining.to_string()].as_str()?, prefix, data["RemainderLinks"][remaining.to_string()].as_str()); }
            return Some(result);
        }
    }
    Some(token.bytes().map(|b| data["Digits"][(b-b'0') as usize].as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?.join(" "))
}
static EXPANSION_PATTERNS: LazyLock<Vec<regex::Regex>> = LazyLock::new(|| [
    r"^([0-9]{4})-([0-9]{2})-([0-9]{2})$",
    r"^([0-9]{1,2})/([0-9]{1,2})/([0-9]{4})$",
    r"^([0-9]{1,2}):([0-9]{2})(?::([0-9]{2}))?$",
    r"^(ZAR|USD|EUR|GBP|R)[ ]*([+\-−]?(?:[0-9]+(?:[ .,\u00a0\u202f][0-9]+)*|[.,][0-9]+))$",
    r"^([+\-−]?(?:[0-9]+(?:[.,][0-9]+)?|[.,][0-9]+))([A-Za-z%°][A-Za-z0-9%°]*)$",
    r"^[0-9]{1,3}(?:[ \u00a0\u202f][0-9]{3})+(?:[.,][0-9]+)?$",
    r"^([0-9]*)[.,]([0-9]+)$",
    r"^([0-9]{1,2}:[0-9]{2}(?::[0-9]{2})?)([AaPp][Mm])$",
    r"^(BWP|ZAR|P|R)[ ]*([+\-−]?(?:[0-9]+(?:[ .,\u00a0\u202f][0-9]+)*|[.,][0-9]+))$",
].iter().map(|p| regex::Regex::new(p).unwrap()).collect());
fn text_expand(token: &str, data: &Value) -> Option<String> {
    let re = &EXPANSION_PATTERNS;
    if let Some(m) = re[7].captures(token) {
        let h: u32 = m[1].split(':').next()?.parse().ok()?;
        if !(1..=12).contains(&h) { return None; }
        return Some(format!("{} {}", text_expand(&m[1], data)?, data["Abbreviations"][m[2].to_uppercase()].as_str()?));
    }
    let date_re = &re[0];
    let local_re = &re[1];
    let date = date_re.captures(token); let local = local_re.captures(token);
    if date.is_some() || local.is_some() {
        let iso = date.is_some(); let m = date.or(local)?;
        let year: u32 = m[if iso { 1 } else { 3 }].parse().ok()?;
        let month: u32 = m[2].parse().ok()?;
        let day: u32 = m[if iso { 3 } else { 1 }].parse().ok()?;
        if year == 0 || !(1..=12).contains(&month) { return None; }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month { 2 => if leap { 29 } else { 28 }, 4|6|9|11 => 30, _ => 31 };
        if day == 0 || day > days { return None; }
        return Some(format!("{} {} {}", text_number(&day.to_string(), data)?, data["Months"][(month-1) as usize].as_str()?, text_number(&year.to_string(), data)?));
    }
    let time_re = &re[2];
    if let Some(m) = time_re.captures(token) {
        let h: u32 = m[1].parse().ok()?; let minute: u32 = m[2].parse().ok()?; let s: u32 = m.get(3).map_or("0", |s| s.as_str()).parse().ok()?;
        if h > 23 || minute > 59 || s > 59 { return None; }
        return Some(format!("{} {} {} {}{}", data["Labels"]["Hour"].as_str()?, text_number(&h.to_string(), data)?, data["Labels"]["Minute"].as_str()?, text_number(&minute.to_string(), data)?, if m.get(3).is_some() { format!(" {} {}", data["Labels"]["Second"].as_str()?, text_number(&s.to_string(), data)?) } else { String::new() }));
    }
    if let Some(m) = re[if data["Language"].as_str() == Some("tn") { 8 } else { 3 }].captures(token) {
        return Some(format!("{} {}", data["Currencies"][&m[1]].as_str()?, text_expand(&m[2], data)?));
    }
    if let Some(m) = re[4].captures(token) {
        return Some(format!("{} {}", data["Units"][&m[2]].as_str()?, text_expand(&m[1], data)?));
    }
    let mut number = token.to_string(); let mut sign = String::new();
    if number.starts_with('-') || number.starts_with('−') { let c = number.chars().next()?; number.drain(..c.len_utf8()); sign = format!("{} ", data["Labels"]["Minus"].as_str()?); }
    else if number.starts_with('+') { number.remove(0); sign = format!("{} ", data["Labels"]["Plus"].as_str()?); }
    if re[5].is_match(&number) { number.retain(|c| ![' ', '\u{00a0}', '\u{202f}'].contains(&c)); }
    if let Some(words) = text_number(&number, data) { return Some(sign + &words); }
    if let Some(m) = re[6].captures(&number) {
        if m[1].len() + m[2].len() > 64 { return None; }
        let fraction = m[2].bytes().map(|b| data["Digits"][(b-b'0') as usize].as_str().map(str::to_string)).collect::<Option<Vec<_>>>()?.join(" ");
        return Some(format!("{sign}{} {} {fraction}", text_number(if m[1].is_empty() { "0" } else { &m[1] }, data)?, data["Labels"]["Decimal"].as_str()?));
    }
    None
}
fn v2_tokens(text: &str) -> Vec<String> {
    let pattern = regex::Regex::new(r"[0-9]+(?:[.,:/\-][0-9]+)+|[.,][0-9]+|[A-Za-z]+[0-9]+|[0-9]+[A-Za-z]+|[\p{L}\p{M}]+(?:['’\-][\p{L}\p{M}]+)*|\p{N}+|[^\s]").unwrap();
    pattern.find_iter(&text.nfc().collect::<String>()).map(|m| m.as_str().to_string()).collect()
}

impl VoiceCreatorFrontend {
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let engine = root["engine"].as_str().ok_or("Missing frontend engine")?;
        let rules = match engine {
            "isizulu-nwu-v1" | "isizulu-nwu-v2" | "isizulu-nwu-v3" | "isizulu-nwu-v4" | "isixhosa-nwu-v1" | "isixhosa-nwu-v2" | "isixhosa-nwu-v3" | "setswana-nwu-v1" => {
                let language = root["Language"].as_str().unwrap_or("").to_lowercase();
                let allowed: &[&str] = if engine == "setswana-nwu-v1" { &["tn", "tn-za", "tn-bw", "tsn"] } else if engine.starts_with("isixhosa-") { &["xh", "xh-za"] } else { &["zu", "zu-za"] };
                if !allowed.contains(&language.as_str()) { return Err("Frontend language mismatch".into()); }
                let mut rules = Vec::new();
                for r in root["rules"].as_array().ok_or("Missing pronunciation rules")? {
                    let get = |k: &str| r[k].as_str().map(str::to_owned).ok_or_else(|| format!("Invalid rule {k}"));
                    let input = get("Input")?;
                    if input.is_empty() || !input.chars().all(|c| c.is_ascii_lowercase() || engine == "setswana-nwu-v1" && "êôš".contains(c)) { return Err("Invalid rule input".into()); }
                    let output = get("Output")?;
                    let reprocess = (engine.starts_with("isixhosa-") || engine == "setswana-nwu-v1") && r["Reprocess"].as_bool().ok_or("Missing rewrite flag")?;
                    if reprocess && (!output.bytes().all(|b| b.is_ascii_lowercase()) || output.len() > input.len()) { return Err("Invalid spelling rewrite".into()); }
                    rules.push((input, output, get("Before")?, get("After")?, reprocess));
                }
                if rules.is_empty() || rules.len() > 1000 { return Err("Invalid rule count".into()); }
                Some(rules)
            },
            "exact-word-lexicon-v1" => None,
            _ => return Err("Unsupported Voice Creator frontend engine".into()),
        };
        let post_rules = if engine.starts_with("isixhosa-") {
            let raw = root["postRules"].as_array().ok_or("Missing isiXhosa adjustments")?;
            if raw.is_empty() || raw.len() > 1000 { return Err("Invalid adjustment count".into()); }
            let mut result = Vec::new();
            for r in raw {
                let get = |k: &str| r[k].as_str().map(str::to_owned).ok_or_else(|| format!("Invalid adjustment {k}"));
                let input = get("Input")?;
                if input.is_empty() { return Err("Empty adjustment input".into()); }
                result.push((input, get("Output")?, get("Before")?, get("After")?, r["AtEnd"].as_bool().ok_or("Missing end condition")?));
            }
            Some(result)
        } else { None };
        let mut lexicon = HashMap::new();
        for e in root["entries"].as_array().ok_or("Missing frontend entries")? {
            if e["Reviewed"].as_bool() != Some(true) { continue; }
            let word: String = e["Word"].as_str().ok_or("Missing word")?.trim().nfc().collect::<String>().to_lowercase();
            let phones: String = e["Pronunciation"].as_str().ok_or("Missing pronunciation")?.trim().nfd().collect();
            if word.is_empty() || phones.is_empty() { return Err("Empty reviewed pronunciation".into()); }
            if lexicon.insert(word, phones.clone()).is_some_and(|p| p != phones) { return Err("Conflicting reviewed pronunciations".into()); }
        }
        let mut overrides = Vec::new();
        let enhanced = matches!(engine, "isizulu-nwu-v3" | "isizulu-nwu-v4" | "isixhosa-nwu-v2" | "isixhosa-nwu-v3" | "setswana-nwu-v1");
        let normalization = if engine == "isizulu-nwu-v2" || enhanced {
            let n = &root["normalization"];
            if enhanced { validate_text_data(n, if engine == "setswana-nwu-v1" { "tn" } else if engine.starts_with("isixhosa-") { "xh" } else { "zu" }, matches!(engine, "isizulu-nwu-v4" | "isixhosa-nwu-v3" | "setswana-nwu-v1"))?; }
            else if n["Mode"].as_str() != Some("counting-0-99-otherwise-digits-v1") || n["Digits"].as_array().map(Vec::len) != Some(10) || !n["Numbers"].is_object() { return Err("Unsupported isiZulu normalization".into()); }
            let mut seen = HashMap::new();
            for e in root["overrides"].as_array().ok_or("Missing text overrides")? {
                if e["Reviewed"].as_bool() != Some(true) { continue; }
                let text = e["Text"].as_str().ok_or("Missing override text")?;
                let tokens: Vec<String> = (if enhanced { text_tokens(text, n)? } else { v2_tokens(text) }).into_iter().map(|t| t.to_lowercase()).collect();
                let spoken = e["SpokenText"].as_str().ok_or("Missing spoken expansion")?.to_string();
                let phones: String = e["Pronunciation"].as_str().ok_or("Missing phrase pronunciation")?.nfd().collect();
                if tokens.is_empty() || tokens.len() > 32 || spoken.trim().is_empty() == phones.trim().is_empty() || e["Evidence"].as_str().unwrap_or("").trim().is_empty() || e["Reviewer"].as_str().unwrap_or("").trim().is_empty() { return Err("Invalid reviewed text override".into()); }
                let spoken_pattern = if engine == "setswana-nwu-v1" { r"^[\p{L}\p{M}]+(?: +[\p{L}\p{M}]+)*$" } else { r"^[A-Za-z]+(?: +[A-Za-z]+)*$" };
                if !spoken.is_empty() && !regex::Regex::new(spoken_pattern).unwrap().is_match(&spoken) { return Err("Invalid spoken expansion".into()); }
                let value = (spoken.to_lowercase(), phones.clone());
                if seen.insert(tokens.clone(), value.clone()).is_some_and(|old| old != value) { return Err("Conflicting text overrides".into()); }
                overrides.push(Phrase { tokens, spoken, phones });
            }
            overrides.sort_by_key(|p| std::cmp::Reverse(p.tokens.len()));
            Some(n.clone())
        } else { None };
        let text_pattern = if enhanced { Some(text_pattern(&root["normalization"])?) } else { None };
        let mut abbreviations = Vec::new();
        if let Some(pattern) = &text_pattern {
            for (key, value) in root["normalization"]["Abbreviations"].as_object().ok_or("Missing abbreviations")? {
                abbreviations.push((pattern.find_iter(&key.nfc().collect::<String>()).map(|m| m.as_str().to_lowercase()).collect::<Vec<_>>(), value.as_str().ok_or("Invalid abbreviation")?.to_string()));
            }
            abbreviations.sort_by_key(|e| std::cmp::Reverse(e.0.len()));
        }
        Ok(Self { engine: engine.to_string(), lexicon, rules, post_rules, normalization, overrides, text_pattern, abbreviations })
    }

    fn word(&self, word: &str) -> Option<String> {
        let rules = self.rules.as_ref()?;
        let setswana = self.engine == "setswana-nwu-v1";
        let normalized: String = word.nfc().collect();
        let word = normalized.as_str();
        if word.is_empty() || !word.chars().all(|c| c.is_ascii_lowercase() || setswana && "êôš".contains(c)) || setswana && word.contains(['q','x']) { return None; }
        let mut word = if self.post_rules.is_some() || setswana { word.to_string() } else { word.replace("qg", "gq") };
        let mut output = String::new();
        let mut i = 0;
        let mut remaining = 2 * word.len() + 1;
        while i < word.len() {
            remaining = remaining.checked_sub(1)?;
            let (input, phones, _, _, reprocess) = rules.iter().find(|(input, _, before, after, _)|
                word[i..].starts_with(input) && output.ends_with(before) && (if after == "$" { i + input.len() == word.len() } else { word[i + input.len()..].starts_with(after) }))?;
            if *reprocess { word.replace_range(i..i + input.len(), phones); continue; }
            output.push_str(phones); i += input.len();
        }
        if let Some(post_rules) = &self.post_rules {
            let first = output; output = String::new(); let mut i = 0;
            while i < first.len() {
                if let Some((input, phones, _, _, _)) = post_rules.iter().find(|(input, _, before, after, at_end)|
                    first[i..].starts_with(input) && output.ends_with(before) && first[i + input.len()..].starts_with(after) && (!at_end || i + input.len() == first.len())) {
                    output.push_str(phones); i += input.len();
                } else { let c = first[i..].chars().next()?; output.push(c); i += c.len_utf8(); }
            }
        } else if !setswana {
            for vowel in "aɛiɔu".chars() { output = output.replace(&format!("ɡh{vowel}"), &format!("ɡ{vowel}")); }
        }
        Some(output.nfd().collect())
    }

    pub fn phonemize(&self, text: &str) -> Result<Vec<String>, String> {
        if let Some(normalization) = &self.normalization {
            return if self.engine != "isizulu-nwu-v2" { self.phonemize_text(text, normalization) } else { self.phonemize_v2(text, normalization) };
        }
        let pattern = regex::Regex::new(r"[\p{L}\p{M}]+(?:['’\-][\p{L}\p{M}]+)*|\p{N}+|[^\s]").unwrap();
        let text: String = text.nfc().collect();
        let mut parts = Vec::new();
        for token in pattern.find_iter(&text) {
            let token = token.as_str().to_lowercase();
            if let Some(phones) = self.lexicon.get(&token) { parts.push(phones.clone()); }
            else if [".", ",", "?", "!", ";", ":"].contains(&token.as_str()) { parts.push(token); }
            else if ["\"", "“", "”", "(", ")"].contains(&token.as_str()) { }
            else if let Some(phones) = self.word(&token) { parts.push(phones); }
            else { return Err(format!("No pronunciation or text expansion for: {token}")); }
        }
        if parts.is_empty() { return Err("No pronounceable text".into()); }
        Ok(parts.join(" ").nfd().map(|c| c.to_string()).collect())
    }

    fn append_words(&self, words: &str, parts: &mut Vec<String>) -> Result<(), String> {
        for word in words.split_whitespace() {
            let lower = word.to_lowercase();
            let phones = self.lexicon.get(&lower).cloned().or_else(|| self.word(&lower)).ok_or_else(|| format!("No pronunciation for: {word}"))?;
            parts.push(phones);
        }
        Ok(())
    }
    fn phonemize_text(&self, text: &str, data: &Value) -> Result<Vec<String>, String> {
        let input = self.text_pattern.as_ref().ok_or("Missing tokenizer")?.find_iter(&text.nfc().collect::<String>()).map(|m| m.as_str().to_string()).collect::<Vec<_>>(); let mut parts = Vec::new(); let mut i = 0;
        let matches = |pattern: &[String], i: usize| pattern.len() <= input.len() - i && pattern.iter().eq(input[i..i+pattern.len()].iter().map(|s| s.to_lowercase()).collect::<Vec<_>>().iter());
        while i < input.len() {
            if let Some(p) = self.overrides.iter().find(|p| matches(&p.tokens, i)) {
                if !p.phones.is_empty() { parts.push(p.phones.clone()); } else { self.append_words(&p.spoken, &mut parts)?; }
                i += p.tokens.len(); continue;
            }
            if let Some(phones) = self.lexicon.get(&input[i].to_lowercase()) { parts.push(phones.clone()); i += 1; continue; }
            if let Some((pattern, words)) = self.abbreviations.iter().find(|(p,_)| matches(p, i)) { self.append_words(words, &mut parts)?; i += pattern.len(); continue; }
            let token = &input[i]; i += 1; let lower = token.to_lowercase();
            if let Some(phones) = self.lexicon.get(&lower) { parts.push(phones.clone()); continue; }
            if i < input.len() && token.contains(':') && ["AM", "PM"].contains(&input[i].to_uppercase().as_str()) && token.split(':').next().and_then(|s| s.parse::<u32>().ok()).is_some_and(|h| !(1..=12).contains(&h)) { return Err("Invalid 12-hour time".into()); }
            let quantity = text_expand(token, data);
            if i < input.len() {
                if let (Some(label), Some(value)) = (data["Units"][&input[i]].as_str().or_else(|| data["Currencies"][&input[i]].as_str()), quantity.as_ref()) {
                    self.append_words(&format!("{label} {value}"), &mut parts)?; i += 1; continue;
                }
                if let (Some(label), Some(amount)) = (data["Currencies"][token].as_str(), text_expand(&input[i], data)) { self.append_words(&format!("{label} {amount}"), &mut parts)?; i += 1; continue; }
            }
            if let Some(words) = quantity { self.append_words(&words, &mut parts)?; }
            else if [".", ",", "?", "!", ";", ":"].contains(&token.as_str()) { parts.push(token.clone()); }
            else if ["\"", "“", "”", "(", ")"].contains(&token.as_str()) { }
            else if data["ReviewTokens"].as_array().is_some_and(|tokens| tokens.iter().any(|t| t.as_str() == Some(lower.as_str()))) || token.len() > 1 && token.bytes().all(|b| b.is_ascii_uppercase()) || token.chars().any(|c| c.is_numeric() || ['-', '\'', '’'].contains(&c)) { return Err(format!("Needs a reviewed expansion: {token}")); }
            else { self.append_words(token, &mut parts)?; }
        }
        if parts.is_empty() { return Err("No pronounceable text".into()); }
        Ok(parts.join(" ").nfd().map(|c| c.to_string()).collect())
    }
    fn phonemize_v2(&self, text: &str, normalization: &Value) -> Result<Vec<String>, String> {
        let input = v2_tokens(text); let mut parts = Vec::new(); let mut i = 0;
        while i < input.len() {
            if let Some(p) = self.overrides.iter().find(|p| p.tokens.len() <= input.len() - i && p.tokens.iter().eq(input[i..i+p.tokens.len()].iter().map(|s| s.to_lowercase()).collect::<Vec<_>>().iter())) {
                if !p.phones.is_empty() { parts.push(p.phones.clone()); } else { self.append_words(&p.spoken, &mut parts)?; }
                i += p.tokens.len(); continue;
            }
            let token = &input[i]; i += 1; let lower = token.to_lowercase();
            if let Some(phones) = self.lexicon.get(&lower) { parts.push(phones.clone()); }
            else if normalization["ContextUnits"].as_array().is_some_and(|units| units.iter().any(|u| u.as_str() == Some(lower.as_str()))) && ((i >= 2 && input[i-2].bytes().any(|b| b.is_ascii_digit())) || (i < input.len() && input[i].bytes().any(|b| b.is_ascii_digit()))) { return Err(format!("Unit or currency needs reviewed expansion: {token}")); }
            else if !token.is_empty() && token.len() <= 64 && token.bytes().all(|b| b.is_ascii_digit()) {
                let words = if (token.len() == 1 || !token.starts_with('0')) && normalization["Numbers"][token].is_string() {
                    normalization["Numbers"][token].as_str().unwrap().to_string()
                } else {
                    token.bytes().map(|b| normalization["Digits"][(b-b'0') as usize].as_str().map(str::to_string).ok_or("Invalid digit expansion")).collect::<Result<Vec<_>, _>>()?.join(" ")
                };
                self.append_words(&words, &mut parts)?;
            }
            else if [".", ",", "?", "!", ";", ":"].contains(&token.as_str()) { parts.push(token.clone()); }
            else if ["\"", "“", "”", "(", ")"].contains(&token.as_str()) { }
            else if token.len() > 1 && token.bytes().all(|b| b.is_ascii_uppercase()) { return Err(format!("Acronym needs reviewed expansion: {token}")); }
            else { self.append_words(token, &mut parts)?; }
        }
        if parts.is_empty() { return Err("No pronounceable text".into()); }
        Ok(parts.join(" ").nfd().map(|c| c.to_string()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_setswana_fixtures() {
        let rules: Value=serde_json::from_str(include_str!("../data/voicecreator/setswana.json")).unwrap();
        let data: Value=serde_json::from_str(include_str!("../data/voicecreator/setswana-text.json")).unwrap();
        let base=serde_json::json!({"engine":"setswana-nwu-v1","Language":"tn-ZA","rules":rules["Rules"],"normalization":data,"overrides":[],"entries":[]});
        let f=VoiceCreatorFrontend::parse(&base.to_string()).unwrap();
        for source in [include_str!("../data/voicecreator/setswana-fixtures.json"),include_str!("../data/voicecreator/setswana-text-fixtures.json")] {
            let fixtures:Value=serde_json::from_str(source).unwrap();
            for fixture in fixtures.as_array().unwrap() {
                let mut front=base.clone(); front["overrides"]=fixture.get("overrides").cloned().unwrap_or(serde_json::json!([]));
                let expected=fixture["phones"].as_str().map(|s|s.nfd().collect::<String>()).or_else(||fixture["spoken"].as_str().map(|s|s.split_whitespace().map(|w|f.word(w).unwrap()).collect::<Vec<_>>().join(" ")));
                let actual=VoiceCreatorFrontend::parse(&front.to_string()).unwrap().phonemize(fixture["text"].as_str().unwrap());
                match expected {Some(phones)=>assert_eq!(actual.unwrap().concat(),phones,"{}",fixture["text"]),None=>assert!(actual.is_err(),"{}",fixture["text"])}
            }
        }
        for code in ["tn","tn-ZA","tn-BW","tsn"] {let mut front=base.clone();front["Language"]=serde_json::json!(code);assert!(VoiceCreatorFrontend::parse(&front.to_string()).is_ok());}
        let mut wrong=base.clone(); wrong["Language"]=serde_json::json!("zu-ZA"); assert!(VoiceCreatorFrontend::parse(&wrong.to_string()).is_err());
        let mut reviewed=base; reviewed["entries"]=serde_json::json!([{"Word":"qx","Pronunciation":"a","Reviewed":true}]);
        assert_eq!(VoiceCreatorFrontend::parse(&reviewed.to_string()).unwrap().phonemize("qx").unwrap(),vec!["a"]);
    }
    #[test]
    fn shared_large_number_fixtures() {
        let fixtures: Value = serde_json::from_str(include_str!("../data/voicecreator/nguni-large-number-fixtures.json")).unwrap();
        for (language, engine, rules_text, data_text) in [
            ("zu", "isizulu-nwu-v4", include_str!("../data/voicecreator/isizulu.json"), include_str!("../data/voicecreator/isizulu-text-large.json")),
            ("xh", "isixhosa-nwu-v3", include_str!("../data/voicecreator/isixhosa.json"), include_str!("../data/voicecreator/isixhosa-text-large.json")),
        ] {
            let rules: Value = serde_json::from_str(rules_text).unwrap(); let data: Value = serde_json::from_str(data_text).unwrap();
            let mut base = serde_json::json!({"engine":engine,"Language":language,"entries":[],"rules":rules["Rules"],"postRules":rules["PostRules"],"normalization":data,"overrides":[]});
            let f = VoiceCreatorFrontend::parse(&base.to_string()).unwrap();
            for fixture in fixtures.as_array().unwrap() {
                let expected = fixture[language].as_str().unwrap().split_whitespace().map(|w| f.word(w).unwrap()).collect::<Vec<_>>().join(" ");
                assert_eq!(f.phonemize(fixture["text"].as_str().unwrap()).unwrap().concat(), expected, "{language}: {}", fixture["text"]);
            }
            base["normalization"]["LargeScales"][0]["Value"] = serde_json::json!(0);
            assert!(VoiceCreatorFrontend::parse(&base.to_string()).is_err());
        }
    }
    #[test]
    fn shared_enhanced_text_fixtures() {
        let fixtures: Value = serde_json::from_str(include_str!("../data/voicecreator/nguni-text-fixtures.json")).unwrap();
        for (language, engine, rules_text, data_text) in [
            ("zu", "isizulu-nwu-v3", include_str!("../data/voicecreator/isizulu.json"), include_str!("../data/voicecreator/isizulu-text.json")),
            ("xh", "isixhosa-nwu-v2", include_str!("../data/voicecreator/isixhosa.json"), include_str!("../data/voicecreator/isixhosa-text.json")),
        ] {
            let rules: Value = serde_json::from_str(rules_text).unwrap(); let data: Value = serde_json::from_str(data_text).unwrap();
            let mut base = serde_json::json!({"engine":engine,"Language":language,"entries":[],"rules":rules["Rules"],"postRules":rules["PostRules"],"normalization":data,"overrides":[]});
            let f = VoiceCreatorFrontend::parse(&base.to_string()).unwrap();
            for fixture in fixtures.as_array().unwrap() {
                base["overrides"] = fixture.get("overrides").cloned().unwrap_or(serde_json::json!([]));
                let expected = fixture[format!("{language}Phones")].as_str().map(|s| s.nfd().collect::<String>()).or_else(|| fixture[language].as_str().map(|words| words.split_whitespace().map(|w| f.word(&w.to_lowercase()).unwrap()).collect::<Vec<_>>().join(" ")));
                let actual = VoiceCreatorFrontend::parse(&base.to_string()).unwrap().phonemize(fixture["text"].as_str().unwrap());
                match expected { Some(phones) => assert_eq!(actual.unwrap().concat(), phones, "{language}: {}", fixture["text"]), None => assert!(actual.is_err(), "{language}: {}", fixture["text"]) }
            }
            base["Language"] = serde_json::json!("en-US");
            assert!(VoiceCreatorFrontend::parse(&base.to_string()).is_err());
        }
    }
    #[test]
    fn shared_xhosa_fixtures() {
        let data: Value = serde_json::from_str(include_str!("../data/voicecreator/isixhosa.json")).unwrap();
        let mut frontend = serde_json::json!({"engine":"isixhosa-nwu-v1", "Language":"xh-ZA", "entries":[], "rules":data["Rules"], "postRules":data["PostRules"]});
        let f = VoiceCreatorFrontend::parse(&frontend.to_string()).unwrap();
        let fixtures: Value = serde_json::from_str(include_str!("../data/voicecreator/isixhosa-fixtures.json")).unwrap();
        for fixture in fixtures.as_array().unwrap() {
            let actual = f.phonemize(fixture["text"].as_str().unwrap());
            if let Some(expected) = fixture["phones"].as_str() { assert_eq!(actual.unwrap().concat(), expected.nfd().collect::<String>(), "{}", fixture["text"]); }
            else { assert!(actual.is_err(), "{}", fixture["text"]); }
        }
        frontend["entries"] = serde_json::json!([{"Word":"molo","Pronunciation":"a","Reviewed":true}]);
        assert_eq!(VoiceCreatorFrontend::parse(&frontend.to_string()).unwrap().phonemize("Molo").unwrap(), vec!["a"]);
        frontend["Language"] = serde_json::json!("zu-ZA");
        assert!(VoiceCreatorFrontend::parse(&frontend.to_string()).is_err());
        frontend["Language"] = serde_json::json!("xh");
        frontend["postRules"] = serde_json::json!([]);
        assert!(VoiceCreatorFrontend::parse(&frontend.to_string()).is_err());
    }
    #[test]
    fn shared_zulu_fixtures() {
        let data: Value = serde_json::from_str(include_str!("../data/voicecreator/isizulu.json")).unwrap();
        let frontend = serde_json::json!({"engine":"isizulu-nwu-v1", "Language":"zu-ZA", "entries":[], "rules":data["Rules"]});
        let f = VoiceCreatorFrontend::parse(&frontend.to_string()).unwrap();
        let fixtures: Value = serde_json::from_str(include_str!("../data/voicecreator/isizulu-fixtures.json")).unwrap();
        for fixture in fixtures.as_array().unwrap() {
            let actual = f.phonemize(fixture["text"].as_str().unwrap());
            if let Some(expected) = fixture["phones"].as_str() { assert_eq!(actual.unwrap().concat(), expected.nfd().collect::<String>()); }
            else { assert!(actual.is_err()); }
        }
    }
    #[test]
    fn shared_v2_fixtures() {
        let data: Value = serde_json::from_str(include_str!("../data/voicecreator/isizulu.json")).unwrap();
        let normalization: Value = serde_json::from_str(include_str!("../data/voicecreator/isizulu-normalization.json")).unwrap();
        let legacy = VoiceCreatorFrontend::parse(&serde_json::json!({"engine":"isizulu-nwu-v1", "Language":"zu-ZA", "entries":[], "rules":data["Rules"]}).to_string()).unwrap();
        let fixtures: Value = serde_json::from_str(include_str!("../data/voicecreator/isizulu-v2-fixtures.json")).unwrap();
        for fixture in fixtures.as_array().unwrap() {
            let frontend = serde_json::json!({"engine":"isizulu-nwu-v2", "Language":"zu-ZA", "entries":[], "rules":data["Rules"], "normalization":normalization, "overrides":fixture.get("overrides").cloned().unwrap_or(serde_json::json!([]))});
            let f = VoiceCreatorFrontend::parse(&frontend.to_string()).unwrap();
            let actual = f.phonemize(fixture["text"].as_str().unwrap());
            if let Some(expected) = fixture["phones"].as_str() { assert_eq!(actual.unwrap().concat(), expected.nfd().collect::<String>()); }
            else if let Some(spoken) = fixture["spoken"].as_str() { assert_eq!(actual.unwrap(), legacy.phonemize(spoken).unwrap()); }
            else { assert!(actual.is_err(), "{}", fixture["text"]); }
        }
    }
}
