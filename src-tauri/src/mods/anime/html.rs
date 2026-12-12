//! HTML5 → sxd DOM, XPath 1.0 evaluation and charset decoding.
//!
//! XPath runs over a real HTML5 DOM (`html5ever` + `markup5ever_rcdom`
//! converted into `sxd_document`), which is the same split Kazumi uses
//! (`package:html` + `package:xpath`).
//!
//! `sxd-xpath` treats a leading `//` as absolute (whole document) while Kazumi's
//! `package:xpath` treats it as relative to the context node. [`relative_selector`]
//! rewrites each `|`-separated alternative so an item/road-context selector means
//! what the rule author wrote: `//x` → `.//x`, `/x` → `.x`.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use html5ever::tendril::TendrilSink;
use html5ever::{parse_document, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use sxd_document::dom::{Document, Element};
use sxd_document::Package;
use sxd_xpath::nodeset::Node;
use sxd_xpath::{Context, Factory, Value};

use super::error::{AnimeError, AnimeResult};

/// How much of the body is scanned for `<meta charset>`.
const META_SNIFF_LIMIT: usize = 4096;

/// A parsed page. The `Package` owns the arena the XPath nodes point into.
pub struct HtmlDocument {
    package: Package,
}

impl HtmlDocument {
    pub fn parse(html: &str) -> Self {
        let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
        let package = Package::new();

        {
            let document = package.as_document();
            let root = document.root();
            for child in dom.document.children.borrow().iter() {
                // An sxd root can only hold elements; html5ever emits whitespace
                // text next to `<html>`, which XPath does not need.
                if matches!(child.data, NodeData::Element { .. }) {
                    let element = build_element(document, child);
                    root.append_child(element);
                }
            }
        }

        Self { package }
    }

    /// The document node, for document-context selectors.
    pub fn root(&self) -> Node<'_> {
        let document = self.package.as_document();
        Node::Root(document.root())
    }

    /// Evaluates `selector` relative to `context`.
    ///
    /// Element contexts are rewritten to be relative (Kazumi semantics); a
    /// document node evaluates the selector untouched.
    pub fn query<'d>(&'d self, context: Node<'d>, selector: &str) -> AnimeResult<Vec<Node<'d>>> {
        let expression = match context {
            Node::Root(_) => selector.trim().to_owned(),
            _ => relative_selector(selector),
        };
        self.evaluate(context, &expression)
    }

    /// Evaluates a raw expression without rewriting.
    pub fn evaluate<'d>(
        &'d self,
        context: Node<'d>,
        expression: &str,
    ) -> AnimeResult<Vec<Node<'d>>> {
        if expression.trim().is_empty() {
            return Err(AnimeError::bad_rule("xpath expression is empty"));
        }

        let factory = Factory::new();
        let xpath = factory
            .build(expression)
            .map_err(|err| {
                AnimeError::bad_rule(format!("invalid xpath `{expression}`"))
                    .with_details(err.to_string())
            })?
            .ok_or_else(|| AnimeError::bad_rule(format!("invalid xpath `{expression}`")))?;

        let value = xpath.evaluate(&Context::new(), context).map_err(|err| {
            AnimeError::parse(format!("xpath `{expression}` failed")).with_details(err.to_string())
        })?;

        match value {
            // `Nodeset` is a `HashSet`: iterating it directly yields nodes in
            // hash order, which would scramble episode order. XPath node-sets
            // are document-ordered, so sort before handing them out.
            Value::Nodeset(set) => Ok(set.document_order()),
            _ => Err(AnimeError::bad_rule(format!(
                "xpath `{expression}` must select nodes"
            ))),
        }
    }

    /// First match of `selector` relative to `context`.
    pub fn query_first<'d>(
        &'d self,
        context: Node<'d>,
        selector: &str,
    ) -> AnimeResult<Option<Node<'d>>> {
        Ok(self.query(context, selector)?.into_iter().next())
    }
}

/// The string value of a node, as XPath defines it.
pub fn string_value(node: Node<'_>) -> String {
    node.string_value()
}

/// `element.attributes['href']`, trimmed.
pub fn attribute(node: Node<'_>, name: &str) -> Option<String> {
    match node {
        Node::Element(element) => element
            .attribute_value(name)
            .map(|value| value.trim().to_owned()),
        Node::Attribute(attr) => attr.value().trim().to_owned().into(),
        _ => None,
    }
}

/// Rewrites a selector so a leading `//` / `/` is relative to the context node.
pub fn relative_selector(selector: &str) -> String {
    split_unions(selector)
        .into_iter()
        .map(|alternative| {
            let trimmed = alternative.trim();
            if let Some(rest) = trimmed.strip_prefix("//") {
                format!(".//{rest}")
            } else if let Some(rest) = trimmed.strip_prefix('/') {
                // `/x` from a context node means its child `x`, i.e. `./x`;
                // `.x` would not even parse.
                format!("./{rest}")
            } else {
                trimmed.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Splits a union expression on `|` outside of quoted string literals.
fn split_unions(selector: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;

    for (index, character) in selector.char_indices() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None => match character {
                '\'' | '"' => quote = Some(character),
                '|' => {
                    parts.push(&selector[start..index]);
                    start = index + character.len_utf8();
                }
                _ => {}
            },
        }
    }

    parts.push(&selector[start..]);
    parts
}

fn build_element<'d>(document: Document<'d>, handle: &Handle) -> Element<'d> {
    let NodeData::Element { name, attrs, .. } = &handle.data else {
        // Only called for element handles.
        return document.create_element("div");
    };

    let tag = sanitize_name(name.local.as_ref());
    let element = document.create_element(tag.as_str());

    for attribute in attrs.borrow().iter() {
        let attribute_name = sanitize_name(attribute.name.local.as_ref());
        element.set_attribute_value(attribute_name.as_str(), attribute.value.as_ref());
    }

    for child in handle.children.borrow().iter() {
        match &child.data {
            NodeData::Element { .. } => {
                let nested = build_element(document, child);
                element.append_child(nested);
            }
            NodeData::Text { contents } => {
                let contents = contents.borrow();
                if !contents.is_empty() {
                    let text = document.create_text(contents.as_ref());
                    element.append_child(text);
                }
            }
            // Comments, doctypes and PIs are not addressable by rule selectors.
            _ => {}
        }
    }

    element
}

/// Keeps HTML names addressable in XPath: anything outside `[A-Za-z0-9_.-]`
/// becomes `_`, so a stray `:` can never be read as a namespace prefix.
fn sanitize_name(raw: &str) -> String {
    if raw.is_empty() {
        return "div".to_owned();
    }
    let sanitized: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        sanitized
    } else {
        format!("_{sanitized}")
    }
}

/// Decodes a response body: header charset → `<meta charset>` in the first 4 KiB
/// → `chardetng` → UTF-8 lossy.
pub fn decode_body(bytes: &[u8], content_type: Option<&str>) -> String {
    if let Some(encoding) = content_type
        .and_then(charset_from_content_type)
        .and_then(|label| lookup_encoding(&label))
    {
        return decode_with(encoding, bytes);
    }

    let prefix = &bytes[..bytes.len().min(META_SNIFF_LIMIT)];
    if let Some(encoding) = charset_from_meta(prefix).and_then(|label| lookup_encoding(&label)) {
        return decode_with(encoding, bytes);
    }

    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let encoding = detector.guess(None, Utf8Detection::Allow);
    decode_with(encoding, bytes)
}

fn decode_with(encoding: &'static Encoding, bytes: &[u8]) -> String {
    let (decoded, _, _) = encoding.decode(bytes);
    decoded.into_owned()
}

fn lookup_encoding(label: &str) -> Option<&'static Encoding> {
    let label = label.trim().trim_matches(['"', '\'']).trim();
    if label.is_empty() {
        return None;
    }
    Encoding::for_label(label.as_bytes())
}

/// `text/html; charset=gbk` → `gbk`.
fn charset_from_content_type(content_type: &str) -> Option<String> {
    let lower = content_type.to_ascii_lowercase();
    let start = lower.find("charset")?;
    let rest = &content_type[start + "charset".len()..];
    let rest = rest.trim_start_matches(['=', ' ', '\'', '"']);
    let label: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    (!label.is_empty()).then_some(label)
}

/// Scans the first KiBs for `<meta charset>` / `<meta http-equiv>`.
fn charset_from_meta(prefix: &[u8]) -> Option<String> {
    let lower = String::from_utf8_lossy(prefix).to_ascii_lowercase();
    let mut search_from = 0;

    while let Some(offset) = lower[search_from..].find("<meta") {
        let start = search_from + offset;
        let end = lower[start..]
            .find('>')
            .map_or(lower.len(), |gt| start + gt + 1);
        let tag = &lower[start..end.min(lower.len())];

        if let Some(position) = tag.find("charset") {
            let rest = &tag[position + "charset".len()..];
            let rest = rest.trim_start_matches(['=', ' ', '\'', '"']);
            let label: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            if !label.is_empty() {
                return Some(label);
            }
        }

        search_from = end.max(start + 1);
        if search_from >= lower.len() {
            break;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<html><body>
        <div class="list">
            <div class="item"><h5><a href="/detail/1">Alpha</a></h5></div>
            <div class="item"><h5><a href="/detail/2">Beta</a></h5></div>
        </div>
        <div class="roads">
            <ul><li><a href="/play/1">第01集</a></li><li><a href="/play/2">第02集</a></li></ul>
            <ul><li><a href="/play/3">第01集</a></li></ul>
        </div>
    </body></html>"#;

    #[test]
    fn document_context_selects_all_items() {
        let document = HtmlDocument::parse(HTML);
        let items = document
            .query(document.root(), "//div[@class='item']")
            .unwrap();
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn item_context_is_relative() {
        let document = HtmlDocument::parse(HTML);
        let items = document
            .query(document.root(), "//div[@class='item']")
            .unwrap();
        let root = document.root();

        // `//h5/a` in item context must stay inside the item…
        for (index, item) in items.iter().enumerate() {
            let link = document.query_first(*item, "//h5/a").unwrap().unwrap();
            let expected = format!("/detail/{}", index + 1);
            assert_eq!(attribute(link, "href").as_deref(), Some(expected.as_str()));
        }
        // …while the same selector in document context sees every item.
        assert_eq!(document.query(root, "//h5/a").unwrap().len(), 2);
    }

    #[test]
    fn text_attribute_union_predicates_and_text_nodes() {
        let document = HtmlDocument::parse(HTML);
        let root = document.root();

        let names: Vec<String> = document
            .query(root, "//div[@class='item']//h5/a/text()")
            .unwrap()
            .into_iter()
            .map(string_value)
            .collect();
        assert_eq!(names, vec!["Alpha", "Beta"]);

        let second = document
            .query_first(root, "//div[@class='item'][2]//h5/a")
            .unwrap()
            .unwrap();
        assert_eq!(string_value(second), "Beta");

        let contains = document
            .query(root, "//a[contains(@href, '/play/')]")
            .unwrap();
        assert_eq!(contains.len(), 3);

        let union = document.query(root, "//ul[1] | //ul[2]").unwrap();
        assert_eq!(union.len(), 2);
        let union = document.query(root, "//ul[1]/li/a | //ul[2]/li/a").unwrap();
        assert_eq!(union.len(), 3);

        // ancestor axis from a link back to its list
        let link = document
            .query_first(root, "//ul[1]/li[2]/a")
            .unwrap()
            .unwrap();
        let ancestors = document.query(link, "ancestor::ul").unwrap();
        assert_eq!(ancestors.len(), 1);
        assert_eq!(document.query(ancestors[0], "./li").unwrap().len(), 2);
    }

    #[test]
    fn relative_selector_rewrites_each_alternative() {
        assert_eq!(relative_selector("//h3/a"), ".//h3/a");
        assert_eq!(relative_selector("/div/x"), "./div/x");
        assert_eq!(relative_selector(".//a"), ".//a");
        assert_eq!(relative_selector("//a | //b"), ".//a | .//b");
        assert_eq!(relative_selector("ul/li"), "ul/li");
        assert_eq!(
            relative_selector("//a[contains(@href,'x|y')] | //b"),
            ".//a[contains(@href,'x|y')] | .//b"
        );
    }

    #[test]
    fn invalid_selector_is_a_rule_error() {
        let document = HtmlDocument::parse(HTML);
        let error = document.query(document.root(), "//div[").unwrap_err();
        assert_eq!(error.code, super::super::error::BAD_RULE);
    }

    #[test]
    fn charset_from_header_and_meta() {
        assert_eq!(
            charset_from_content_type("text/html; charset=GBK").as_deref(),
            Some("GBK")
        );
        assert!(charset_from_content_type("text/html").is_none());
        assert_eq!(
            charset_from_meta(
                br#"<meta http-equiv="Content-Type" content="text/html; charset=big5">"#
            )
            .as_deref(),
            Some("big5")
        );
        assert_eq!(
            charset_from_meta(br#"<meta charset="gb2312">"#).as_deref(),
            Some("gb2312")
        );

        let gbk = &[
            0xC4, 0xE3, 0xBA, 0xC3, // 你好 in GBK
        ][..];
        assert_eq!(decode_body(gbk, Some("text/html; charset=gbk")), "你好");
        assert_eq!(
            decode_body(b"<meta charset=\"gbk\">\xc4\xe3\xba\xc3", None),
            "<meta charset=\"gbk\">你好"
        );
        assert_eq!(decode_body("你好".as_bytes(), None), "你好");
    }
}
