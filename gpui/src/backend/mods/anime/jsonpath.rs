//! The `RestrictedJsonPath` subset Kazumi validates (`lib/services/plugin/
//! api_rule_strategy.dart`).
//!
//! Supported: `$`, `.name` (`[A-Za-z0-9_$-]+`), `[123]`, `[*]`, `['quoted']`,
//! `["quoted"]`. No filters, unions or recursion — anything else is a rule error
//! rather than a silent empty result.
//!
//! A path without a trailing `[*]` still yields the single matched value as one
//! element, matching `package:json_path`'s `readValues`.

use serde_json::Value;

use super::error::{AnimeError, AnimeResult};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Key(String),
    Index(usize),
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonPath {
    segments: Vec<Segment>,
}

impl JsonPath {
    /// Parses and validates an expression; errors mirror Kazumi's wording so a
    /// rule author sees the same complaint.
    pub fn parse(expression: &str) -> AnimeResult<Self> {
        let chars: Vec<char> = expression.chars().collect();
        if chars.is_empty() || chars[0] != '$' {
            return Err(AnimeError::bad_rule(format!(
                "JSONPath must start with $: {expression}"
            )));
        }

        let mut segments = Vec::new();
        let mut index = 1;
        while index < chars.len() {
            match chars[index] {
                '.' => {
                    index += 1;
                    let start = index;
                    while index < chars.len() && is_name_char(chars[index]) {
                        index += 1;
                    }
                    if index == start {
                        return Err(AnimeError::bad_rule(format!(
                            "unsupported JSONPath: {expression}"
                        )));
                    }
                    segments.push(Segment::Key(chars[start..index].iter().collect()));
                }
                '[' => {
                    let end = find_bracket_end(&chars, index).ok_or_else(|| {
                        AnimeError::bad_rule(format!("JSONPath is missing ]: {expression}"))
                    })?;
                    let content: String = chars[index + 1..end].iter().collect();
                    let content = content.trim();
                    if content == "*" {
                        segments.push(Segment::All);
                    } else if !content.is_empty() && content.chars().all(|c| c.is_ascii_digit()) {
                        segments.push(Segment::Index(content.parse().unwrap_or(0)));
                    } else if is_quoted(content) {
                        segments.push(Segment::Key(unescape(&content[1..content.len() - 1])));
                    } else {
                        return Err(AnimeError::bad_rule(format!(
                            "unsupported JSONPath segment: [{content}]"
                        )));
                    }
                    index = end + 1;
                }
                _ => {
                    return Err(AnimeError::bad_rule(format!(
                        "unsupported JSONPath: {expression}"
                    )));
                }
            }
        }

        Ok(Self { segments })
    }

    /// Every value the path selects, in document order.
    pub fn read(&self, document: &Value) -> Vec<Value> {
        let mut current = vec![document.clone()];
        for segment in &self.segments {
            let mut next = Vec::new();
            for value in &current {
                match (segment, value) {
                    (Segment::Key(key), Value::Object(map)) => {
                        if let Some(child) = map.get(key) {
                            next.push(child.clone());
                        }
                    }
                    (Segment::Index(index), Value::Array(items)) => {
                        if let Some(child) = items.get(*index) {
                            next.push(child.clone());
                        }
                    }
                    (Segment::All, Value::Array(items)) => next.extend(items.iter().cloned()),
                    (Segment::All, Value::Object(map)) => next.extend(map.values().cloned()),
                    _ => {}
                }
            }
            current = next;
        }
        current
    }

    /// First match, or `None`.
    pub fn read_first(&self, document: &Value) -> Option<Value> {
        self.read(document).into_iter().next()
    }
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '-')
}

fn is_quoted(content: &str) -> bool {
    let bytes: Vec<char> = content.chars().collect();
    bytes.len() >= 2
        && ((bytes[0] == '\'' && bytes[bytes.len() - 1] == '\'')
            || (bytes[0] == '"' && bytes[bytes.len() - 1] == '"'))
}

/// A quoted key's escapes: `it\'s` reads as `it's`.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();

    while let Some(character) = chars.next() {
        if character == '\\' {
            if let Some(escaped) = chars.next() {
                out.push(escaped);
            }
            continue;
        }
        out.push(character);
    }

    out
}

/// Index of the `]` closing the bracket opened at `start`, honouring quotes.
fn find_bracket_end(chars: &[char], start: usize) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (offset, c) in chars[start + 1..].iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '\'' | '"' => {
                if quote == Some(*c) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(*c);
                }
            }
            ']' if quote.is_none() => return Some(start + 1 + offset),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_properties_indices_and_wildcards() {
        let document = json!({
            "list": [
                {"name": "A", "id": 1, "nested": {"k": ["x", "y"]}},
                {"name": "B", "id": 2, "nested": {"k": []}}
            ],
            "single": {"name": "C"}
        });

        let all = JsonPath::parse("$.list[*]").unwrap().read(&document);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0]["name"], "A");

        let first = JsonPath::parse("$.list[0].name").unwrap();
        assert_eq!(first.read_first(&document), Some(json!("A")));

        let deep = JsonPath::parse("$.list[1].nested.k[0]").unwrap();
        assert_eq!(deep.read_first(&document), None);

        let single = JsonPath::parse("$.single.name").unwrap();
        assert_eq!(single.read(&document), vec![json!("C")]);

        let quoted = JsonPath::parse("$.single['name']").unwrap();
        assert_eq!(quoted.read_first(&document), Some(json!("C")));

        let double = JsonPath::parse(r#"$.single["name"]"#).unwrap();
        assert_eq!(double.read_first(&document), Some(json!("C")));
    }

    #[test]
    fn rejects_unsupported_syntax() {
        for bad in ["", "list", "$.", "$[?(@.a)]", "$..name", "$.a.b()", "$['a'"] {
            assert!(JsonPath::parse(bad).is_err(), "{bad} should be rejected");
        }
        assert!(JsonPath::parse("$.data.list[*].name").is_ok());
        assert!(JsonPath::parse("$.a-b_c$d").is_ok());
    }
}
