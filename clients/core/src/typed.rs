//! Typed text stays out of the run's printed log.
//!
//! The client prints its session log when a run ends (confirmations, brain
//! errors), and that output is often kept: a redirect, a terminal's
//! scrollback. A confirmation's summary is the line it asks about, so a
//! `type "..."` line would print the value the user said yes to. Here the
//! text of every type line becomes its length: `type [typed 7 chars]`.
//! The command itself still carries the text to the OS backend.

const QUOTES: [(char, char); 5] = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’'), ('`', '`')];

/// `s` with the text of each `type "..."`, `type #N "..."` and `write "..."`
/// replaced by its length, to the closing quote on that line or, without
/// one, to the end of the line.
pub fn without_typed_text(s: &str) -> String {
    s.split_inclusive('\n').map(line).collect()
}

fn is_quote(ch: char) -> bool {
    QUOTES.iter().any(|q| q.0 == ch || q.1 == ch)
}

fn closing_quote(open: char) -> char {
    QUOTES.iter().find(|q| q.0 == open).map_or(open, |q| q.1)
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn is_suffix_boundary(chars: &[char], pos: usize, limit: usize) -> bool {
    if pos >= limit {
        return true;
    }
    let ch = chars[pos];
    if matches!(ch, ')' | ',' | ';' | ']' | '}' | '\'' | ':') {
        return true;
    }
    if ch.is_whitespace() {
        let mut k = pos;
        while k < limit && chars[k].is_whitespace() {
            k += 1;
        }
        return k >= limit || matches!(chars[k], '(' | ',' | ';' | ')' | ']' | '}' | ':');
    }
    false
}

fn unescaped_quotes(chars: &[char], start: usize, end: usize, close: char, escapes: bool) -> Vec<usize> {
    let mut qs = Vec::new();
    let mut j = start;
    while j < end {
        if escapes && chars[j] == '\\' && j + 1 < end {
            j += 2;
            continue;
        }
        if chars[j] == close {
            qs.push(j);
        }
        j += 1;
    }
    qs
}

fn unescaped_len(chars: &[char], escapes: bool) -> usize {
    if !escapes {
        return chars.len();
    }
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], 'n' | 't' | 'r' | '"' | '\'' | '\\') {
            i += 2;
        } else {
            i += 1;
        }
        count += 1;
    }
    count
}

fn line(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut body_end = chars.len();
    if body_end > 0 && chars[body_end - 1] == '\n' {
        body_end -= 1;
    }
    if body_end > 0 && chars[body_end - 1] == '\r' {
        body_end -= 1;
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < body_end {
        if let Some((verb_end, open)) = type_start(&chars[..body_end], i) {
            let quoted = is_quote(chars[open]);
            let (n, tail) = if !quoted {
                // Unquoted (`type hunter2`): the value is the rest of the line.
                (body_end - open, body_end)
            } else {
                let start = open + 1;
                let close = closing_quote(chars[open]);
                let escapes = chars[open] != '`';
                // First unescaped closing quote on this line.
                let mut q0 = None;
                let mut j = start;
                while j < body_end {
                    if escapes && chars[j] == '\\' && j + 1 < body_end {
                        j += 2;
                        continue;
                    }
                    if chars[j] == close {
                        q0 = Some(j);
                        break;
                    }
                    j += 1;
                }
                match q0 {
                    None => (unescaped_len(&chars[start..body_end], escapes), body_end),
                    Some(q0) => {
                        let later = (q0 + 1..body_end).find(|&k| type_start(&chars[..body_end], k).is_some());
                        let limit = later.unwrap_or(body_end);
                        let rest_qs = unescaped_quotes(&chars, q0 + 1, limit, close, escapes);
                        let at_boundary = q0 + 1 >= limit || !is_word_char(chars[q0 + 1]);
                        let (val_end, tail) = if rest_qs.is_empty() {
                            if at_boundary { (q0, q0 + 1) } else { (limit, limit) }
                        } else if rest_qs.len() % 2 == 0
                            && at_boundary
                            && (later.is_some() || is_suffix_boundary(&chars, q0 + 1, limit))
                        {
                            // Paired quotes in a suffix such as `(field "Password")` or before a
                            // later `type` on the same line: stop at the first closing quote.
                            (q0, q0 + 1)
                        } else {
                            // Odd unescaped quotes (e.g. `type "Tr0ub4"dor"`): fail closed to
                            // the last quote before any later command so nothing leaks.
                            let close_pos = *rest_qs.last().unwrap();
                            (close_pos, close_pos + 1)
                        };
                        (unescaped_len(&chars[start..val_end], escapes), tail)
                    }
                }
            };
            out.extend(&chars[i..verb_end]);
            out.push_str(&format!(" [typed {n} char{}]", if n == 1 { "" } else { "s" }));
            i = tail;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out.extend(&chars[body_end..]);
    out
}

/// At `i`, a `type` or `write` word, an optional `#N`, a space or a colon,
/// then a quote: (where the verb and its `#N` end, where the quote is).
fn type_start(c: &[char], i: usize) -> Option<(usize, usize)> {
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return None;
    }
    let word = ["type", "write"].into_iter().find(|w| {
        let n = w.len();
        i + n <= c.len() && c[i..i + n].iter().collect::<String>().eq_ignore_ascii_case(w)
    })?;
    let mut j = i + word.len();
    if j < c.len() && (c[j].is_alphanumeric() || c[j] == '_') {
        return None;
    }
    let mut verb_end = j;
    // An element id: type #3 "..."
    let mut k = j;
    while k < c.len() && c[k].is_whitespace() {
        k += 1;
    }
    if k < c.len() && c[k] == '#' {
        let mut d = k + 1;
        while d < c.len() && c[d].is_whitespace() {
            d += 1;
        }
        let start = d;
        while d < c.len() && c[d].is_ascii_digit() {
            d += 1;
        }
        if d > start {
            verb_end = d;
            j = d;
        }
    }
    // A space or a colon, so a JSON key ("type": "x") is left alone.
    let mut k = j;
    let mut sep = false;
    while k < c.len() && c[k].is_whitespace() && c[k] != '\n' {
        k += 1;
        sep = true;
    }
    if k < c.len() && c[k] == ':' {
        k += 1;
        sep = true;
        while k < c.len() && c[k].is_whitespace() && c[k] != '\n' {
            k += 1;
        }
    }
    if !sep || k >= c.len() || c[k] == '\n' {
        return None;
    }
    if QUOTES.iter().any(|q| q.0 == c[k] || q.1 == c[k]) {
        return Some((verb_end, k));
    }
    // Unquoted, as the parser also takes it (`type hunter2`, `type: hunter2`):
    // lowercase like a command, where a command line stands, never a value
    // already shown as its length.
    let lowercase = c[i..i + word.len()].iter().collect::<String>() == word;
    (lowercase && c[k] != '[' && at_command(c, i)).then_some((verb_end, k))
}

/// The start of a line (after spaces and bullets) or right after ": ".
fn at_command(c: &[char], i: usize) -> bool {
    let mut j = i;
    while j > 0 && matches!(c[j - 1], ' ' | '\t' | '-' | '*' | '>' | '`') {
        j -= 1;
    }
    j == 0 || c[j - 1] == '\n' || (i >= 2 && c[i - 2] == ':' && c[i - 1] == ' ')
}

#[cfg(test)]
mod tests {
    use super::without_typed_text as w;

    #[test]
    fn type_lines_keep_only_their_length() {
        assert_eq!(
            w("confirm true: type \"hunter2\" (password field)"),
            "confirm true: type [typed 7 chars] (password field)"
        );
        assert_eq!(w("type #4 \"4111 1111 1111 1111\""), "type #4 [typed 19 chars]");
        assert_eq!(w("write: “ok”"), "write [typed 2 chars]");
        // Unquoted, as the parser takes it.
        assert_eq!(w("confirm true: type hunter2x"), "confirm true: type [typed 8 chars]");
        assert_eq!(w("type: hunter2x"), "type [typed 8 chars]");
        assert_eq!(w("type #3 hunter2x\nnext"), "type #3 [typed 8 chars]\nnext");
        assert_eq!(w("- type hunter2x"), "- type [typed 8 chars]");
        assert_eq!(
            w("brain error x: type 'unterminated"),
            "brain error x: type [typed 12 chars]"
        );
        assert_eq!(w("type \"a\"\npress return\n"), "type [typed 1 char]\npress return\n");
    }

    #[test]
    fn multiple_type_lines_confirm_suffixes_escapes_and_crlf() {
        // Second type/write on the same line (different quotes, same quotes, or unterminated).
        assert_eq!(
            w("brain error bad_command: expected type 'str': type \"Tr0ub4dor&3\""),
            "brain error bad_command: expected type [typed 3 chars]: type [typed 11 chars]"
        );
        assert_eq!(
            w("write \"hi\" then type 'hunter2'"),
            "write [typed 2 chars] then type [typed 7 chars]"
        );
        assert_eq!(
            w("type \"user\" (ok); type \"Tr0ub4dor&3\" (ok)"),
            "type [typed 4 chars] (ok); type [typed 11 chars] (ok)"
        );
        assert_eq!(
            w("type \"a\"; type \"hunter2"),
            "type [typed 1 char]; type [typed 7 chars]"
        );
        // Confirmation summaries that quote the target field keep the reason and exact length.
        assert_eq!(
            w("confirm true: type #2 \"4111 1111 1111 1111\" (always asks: payment: field \"Card number\")"),
            "confirm true: type #2 [typed 19 chars] (always asks: payment: field \"Card number\")"
        );
        assert_eq!(
            w("confirm true: type \"Tr0ub4\\\"dor\\n3\" (field \"Password\")"),
            "confirm true: type [typed 12 chars] (field \"Password\")"
        );
        // Unescaped inner quotes fail closed: nothing after the inner quote leaks.
        for secret in [
            "type \"Tr0ub4\"dor\"",
            "type \"foo\" bar\"",
            "type \"foo\" \"bar\"",
            "type \"Tr0ub4\"dor",
        ] {
            let out = w(secret);
            assert!(
                !out.contains("dor") && !out.contains("bar") && !out.contains("foo"),
                "{secret} -> {out}"
            );
        }
        // Windows CRLF line endings stay intact and do not count '\r' as a typed char.
        assert_eq!(w("type hunter2\r\n"), "type [typed 7 chars]\r\n");
        assert_eq!(w("type \"hunter2\"\r\nnext\r\n"), "type [typed 7 chars]\r\nnext\r\n");
    }

    #[test]
    fn other_text_is_left_alone() {
        for s in [
            "press #2 (button \"Send\")",
            "{\"type\": \"object\"}",
            "prototype \"x\"",
            "typed \"x\"",
            "brain error x: the type of the field is unknown",
            "Type the query into the box",
            "type [typed 7 chars]",
            "",
        ] {
            assert_eq!(w(s), s);
        }
    }
}
