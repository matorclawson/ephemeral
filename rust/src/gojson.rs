//! JSON text as Go's `encoding/json` writes it, for bytes that go into the database.

/// Appends `s` as a quoted string. Go escapes `<`, `>`, `&`, U+2028 and U+2029 in addition to what JSON requires.
pub fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' | '\0'..='\u{1f}' => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

/// Writes an object or array body: each item is preceded by a comma except the first.
pub fn list<T>(
    out: &mut String,
    open: char,
    close: char,
    items: impl IntoIterator<Item = T>,
    mut item: impl FnMut(&mut String, T),
) {
    out.push(open);
    for (i, value) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        item(out, value);
    }
    out.push(close);
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_as_go_does() {
        let mut out = String::new();
        super::string(&mut out, "\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}<>&\u{2028}\u{2029}\u{7f}é");
        assert_eq!(
            out,
            "\"\\\"\\\\\\b\\f\\n\\r\\t\\u0000\\u001f\\u003c\\u003e\\u0026\\u2028\\u2029\u{7f}é\""
        );
    }
}
