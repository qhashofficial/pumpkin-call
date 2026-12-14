//! Cleans the text a graph takes from Pumpkin's source, so that it holds nothing a reader
//! cannot see and no comment of any length.

use serde_json::Value;

use crate::graph::Graph;

/// Characters kept of a comment, and shown of a signature or a value.
pub const TEXT: usize = 2000;

/// Cleans every string of `g`.
pub fn graph(g: &mut Graph) {
    for node in &mut g.nodes {
        node.doc = doc(&node.doc);
        for text in [
            &mut node.key,
            &mut node.name,
            &mut node.file,
            &mut node.signature,
        ] {
            clean(text);
        }
        node.data.values_mut().for_each(values);
    }
    for edge in &mut g.edges {
        for text in [&mut edge.src, &mut edge.dst, &mut edge.file] {
            clean(text);
        }
        edge.data.values_mut().for_each(values);
    }
    g.meta.values_mut().chain(&mut g.warnings).for_each(clean);
}

fn values(value: &mut Value) {
    match value {
        Value::String(text) => clean(text),
        Value::Array(items) => items.iter_mut().for_each(values),
        Value::Object(fields) => fields.values_mut().for_each(values),
        _ => {}
    }
}

fn clean(text: &mut String) {
    // Nearly all text is clean already.
    if text.chars().any(|c| c.is_control() || invisible(c)) {
        *text = line(text);
    }
}

/// `text` as one line without invisible characters.
pub fn line(text: &str) -> String {
    visible(text).replace('\n', " ")
}

/// A comment without invisible characters, cut to what a graph keeps.
fn doc(text: &str) -> String {
    cut(&visible(text), TEXT)
}

/// The first `max` characters of `text`, with an ellipsis if there are more.
pub fn cut(text: &str, max: usize) -> String {
    text.char_indices()
        .nth(max)
        .map_or_else(|| text.to_string(), |(end, _)| format!("{}…", &text[..end]))
}

/// Drops control and invisible characters. Those that separate text become a space, only
/// the line feed stays.
fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // A terminal sequence like `ESC [ 31 m` goes with its parameters.
            '\u{1b}' | '\u{9b}' if c == '\u{9b}' || chars.next_if_eq(&'[').is_some() => {
                while chars.next_if(|c| (' '..='?').contains(c)).is_some() {}
                chars.next_if(|c| ('@'..='~').contains(c));
            }
            '\n' => out.push(c),
            '\t' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => out.push(' '),
            _ if c.is_control() || invisible(c) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Unicode's `Default_Ignorable_Code_Point` (joiners, direction marks, fillers, variation
/// selectors, tags), line separators and annotation marks.
const fn invisible(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

#[cfg(test)]
mod tests {
    use anyhow::Result;
    use serde_json::json;

    use super::*;
    use crate::graph::{Edge, Node};

    /// Text with one of everything that has to go, around the letters `a` to `k`.
    const HOSTILE: &str = "a\u{1b}[31mb\u{9b}2Jc\u{0}\u{8}\u{7f}d\u{200b}\u{200e}\u{202e}e\
                           \u{2066}\u{feff}f\u{ad}\u{61c}\u{180e}g\u{e0041}\u{fe0f}\u{e0100}h\
                           \u{3164}\u{115f}\u{ffa0}\u{34f}i\u{fff9}\u{1b}j\r\u{206f}k";

    #[test]
    fn invisible_text_is_removed() {
        assert_eq!(doc(HOSTILE), "abcdefghijk");
        assert_eq!(line(HOSTILE), "abcdefghijk");
        assert_eq!(doc("one\r\ntwo\n\nthree\tfour"), "one\ntwo\n\nthree four");
        assert_eq!(
            doc("one\u{2028}two\u{b}three\u{85}four"),
            "one two three four"
        );
        assert_eq!(line("one\ntwo\u{2029}three"), "one two three");
    }

    #[test]
    fn a_long_comment_is_cut() {
        assert_eq!(doc(&"é".repeat(2000)), "é".repeat(2000));
        assert_eq!(doc(&"é".repeat(2001)), "é".repeat(2000) + "…");
        assert_eq!(line(&"é".repeat(2001)), "é".repeat(2001));
    }

    #[test]
    fn ordinary_text_is_unchanged() {
        for text in [
            "Sent when the player uses `SUseItem` (see <https://example.com/a_b?c=d#e>).",
            "Zażółć gęślą jaźń, 漢字, عربى, עברית, हिन्दी, 🎃, ½ ≤ ∞ → …",
            "fn f<'a>(x: &'a [u8; 4]) -> Option<(i32, \"\\x1b[31m\")>",
            "",
        ] {
            assert_eq!(doc(text), text);
            assert_eq!(line(text), text);
        }
        let lines = "First line.\n\n    indented\n- a list";
        assert_eq!(doc(lines), lines);
    }

    #[test]
    fn no_string_of_a_graph_is_missed() -> Result<()> {
        let key = |name: &str| format!("fn:{name}{HOSTILE}");
        let mut g = Graph::default();
        for name in ["one", "two", "two\u{200b}"] {
            let text = || HOSTILE.to_string();
            g.add(Node {
                key: key(name),
                kind: "fn".into(),
                name: text(),
                file: text(),
                line: 1,
                signature: text(),
                doc: text(),
                data: json!({ "a": HOSTILE, "b": [HOSTILE, { "c": HOSTILE }] })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            });
        }
        let edge = Edge::new(&key("one"), &key("two"), "uses", HOSTILE, 1);
        g.add_edge(edge.with("d", HOSTILE));
        g.warnings.push(HOSTILE.into());
        g.meta.insert("version".into(), HOSTILE.into());
        graph(&mut g);
        g.finish();

        let json = serde_json::to_string(&g)?;
        assert_eq!(json.matches("abcdefghijk").count(), 2 * 8 + 4 + 2, "{json}");
        assert!(json.is_ascii() && !json.contains("\\u"), "{json}");
        // Two keys that differ only in what was removed are one node.
        let keys: Vec<&str> = g.nodes.iter().map(|n| n.key.as_str()).collect();
        assert_eq!(keys, ["fn:oneabcdefghijk", "fn:twoabcdefghijk"]);
        assert_eq!(g.out_edges("fn:oneabcdefghijk").count(), 1);
        Ok(())
    }
}
