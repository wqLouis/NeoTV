//! Template rendering for API rules.
//!
//! Mirrors Kazumi `ApiRuleStrategy._renderTemplate`/`_renderValue`:
//!
//! * `(?<![A-Za-z0-9_])@name` is substituted, so `/GV@source` still works.
//! * A value that is *exactly* `@name` keeps the variable's JSON type.
//! * Otherwise the variable is string-substituted; `encode` percent-encodes it.
//!
//! The encoders match `dart:core`'s `Uri.encodeComponent` (RFC 2396 unreserved
//! set) and `Uri.encodeQueryComponent` (RFC 3986 unreserved, space → `+`).

use serde_json::{Map, Value};

use super::error::{AnimeError, AnimeResult};

/// Dart `Uri.encodeComponent`.
pub fn encode_component(raw: &str) -> String {
    encode_with(
        raw,
        |c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '~' | '!' | '*' | '\'' | '(' | ')')
        },
        false,
    )
}

/// Dart `Uri.encodeQueryComponent`.
pub fn encode_query_component(raw: &str) -> String {
    encode_with(
        raw,
        |c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'),
        true,
    )
}

fn encode_with(raw: &str, keep: impl Fn(char) -> bool, space_to_plus: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        let c = *byte as char;
        if c.is_ascii() && keep(c) {
            out.push(c);
        } else if space_to_plus && *byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(hex_digit(byte >> 4));
            out.push(hex_digit(byte & 0x0f));
        }
    }
    out
}

fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        _ => (b'A' + nibble - 10) as char,
    }
}

/// Renders `template` with `variables`, optionally percent-encoding values.
pub fn render(template: &str, variables: &Map<String, Value>, encode: bool) -> AnimeResult<String> {
    let chars: Vec<char> = template.chars().collect();
    let mut out = String::with_capacity(template.len());
    let mut index = 0;

    while index < chars.len() {
        if chars[index] != '@' {
            out.push(chars[index]);
            index += 1;
            continue;
        }

        // The lookbehind: a preceding ASCII alphanumeric or `_` means this `@`
        // is part of a token (`a@b`), not a variable reference.
        let guarded =
            index > 0 && (chars[index - 1].is_ascii_alphanumeric() || chars[index - 1] == '_');
        let name_start = index + 1;
        let mut name_end = name_start;
        if name_start < chars.len()
            && (chars[name_start].is_ascii_alphabetic() || chars[name_start] == '_')
        {
            name_end += 1;
            while name_end < chars.len()
                && (chars[name_end].is_ascii_alphanumeric() || chars[name_end] == '_')
            {
                name_end += 1;
            }
        }

        if guarded || name_end == name_start {
            out.push('@');
            index += 1;
            continue;
        }

        let name: String = chars[name_start..name_end].iter().collect();
        let value = variables
            .get(&name)
            .ok_or_else(|| AnimeError::bad_rule(format!("template variable @{name} is missing")))?;
        let text = value_to_string(value);
        out.push_str(&if encode {
            encode_component(&text)
        } else {
            text
        });
        index = name_end;
    }

    Ok(out)
}

/// Renders a JSON value: an exact `@name` keeps the variable's JSON type.
pub fn render_value(value: &Value, variables: &Map<String, Value>) -> AnimeResult<Value> {
    match value {
        Value::String(text) => {
            if let Some(name) = exact_variable(text) {
                return variables.get(&name).cloned().ok_or_else(|| {
                    AnimeError::bad_rule(format!("template variable @{name} is missing"))
                });
            }
            Ok(Value::String(render(text, variables, false)?))
        }
        Value::Array(items) => {
            let mut rendered = Vec::with_capacity(items.len());
            for item in items {
                rendered.push(render_value(item, variables)?);
            }
            Ok(Value::Array(rendered))
        }
        Value::Object(map) => {
            let mut rendered = Map::new();
            for (key, item) in map {
                let _ = key;
                rendered.insert(key.clone(), render_value(item, variables)?);
            }
            Ok(Value::Object(rendered))
        }
        other => Ok(other.clone()),
    }
}

/// Renders a JSON object, keys included.
pub fn render_map(
    input: &Map<String, Value>,
    variables: &Map<String, Value>,
) -> AnimeResult<Map<String, Value>> {
    let mut rendered = Map::new();
    for (key, value) in input {
        let rendered_key = render(key, variables, false)?;
        rendered.insert(rendered_key, render_value(value, variables)?);
    }
    Ok(rendered)
}

/// `template.replaceAll('@source', Uri.encodeComponent(source))`, plain so that
/// `/GV@source` keeps working.
pub fn substitute_source(template: &str, source: &str) -> String {
    if template.is_empty() {
        return source.to_owned();
    }
    template.replace("@source", &encode_component(source))
}

/// `url.replaceAll('@keyword', Uri.encodeQueryComponent(keyword))` — Kazumi uses
/// plain replacement for the XPath search URL.
pub fn substitute_keyword(url: &str, keyword: &str) -> String {
    url.replace("@keyword", &encode_query_component(keyword))
}

/// `value?.toString() ?? ''` for the JSON scalars a template can see.
pub fn value_to_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn exact_variable(text: &str) -> Option<String> {
    let rest = text.strip_prefix('@')?;
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some(rest.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vars() -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("keyword".to_owned(), json!("芙莉莲 a&b"));
        map.insert("source".to_owned(), json!("42"));
        map.insert("vid".to_owned(), json!(7));
        map
    }

    #[test]
    fn renders_and_encodes_variables() {
        let vars = vars();
        assert_eq!(
            render("https://h/s?q=@keyword", &vars, true).unwrap(),
            "https://h/s?q=%E8%8A%99%E8%8E%89%E8%8E%B2%20a%26b"
        );
        assert_eq!(
            render("https://h/s?q=@keyword", &vars, false).unwrap(),
            "https://h/s?q=芙莉莲 a&b"
        );
        assert!(render("@missing", &vars, false).is_err());
    }

    #[test]
    fn negative_lookbehind_keeps_glued_at_signs() {
        let mut vars = Map::new();
        vars.insert("source".to_owned(), json!("id/1"));
        // Glued to a name character, `@source` is not a template reference.
        assert_eq!(render("/GV@source", &vars, true).unwrap(), "/GV@source");
        assert_eq!(render("a@source", &vars, false).unwrap(), "a@source");
        assert_eq!(render("x_@source", &vars, false).unwrap(), "x_@source");
        // Preceded by a non-name character, so it is a reference.
        assert_eq!(render("x-@source", &vars, false).unwrap(), "x-id/1");
        // The `@source` *template* uses plain replacement, so `/GV@source` works.
        assert_eq!(substitute_source("/GV@source", "id/1"), "/GVid%2F1");
    }

    #[test]
    fn exact_variable_keeps_json_type() {
        let vars = vars();
        assert_eq!(render_value(&json!("@source"), &vars).unwrap(), json!("42"));
        assert_eq!(render_value(&json!("@vid"), &vars).unwrap(), json!(7));
        assert_eq!(
            render_value(&json!("id=@vid"), &vars).unwrap(),
            json!("id=7")
        );
        assert!(render_value(&json!("@nope"), &vars).is_err());
    }

    #[test]
    fn query_component_matches_dart() {
        assert_eq!(encode_query_component("a b"), "a+b");
        assert_eq!(encode_query_component("a+b"), "a%2Bb");
        assert_eq!(encode_component("a b"), "a%20b");
        assert_eq!(encode_component("a/b?c=d"), "a%2Fb%3Fc%3Dd");
        assert_eq!(encode_component("!'()*~"), "!'()*~");
    }

    #[test]
    fn source_substitution_is_plain() {
        assert_eq!(
            substitute_source("https://h/anime/@source.html", "a b"),
            "https://h/anime/a%20b.html"
        );
        assert_eq!(substitute_source("", "raw"), "raw");
        assert_eq!(
            substitute_keyword("https://h/search?query=@keyword", "芙莉莲"),
            "https://h/search?query=%E8%8A%99%E8%8E%89%E8%8E%B2"
        );
    }
}
