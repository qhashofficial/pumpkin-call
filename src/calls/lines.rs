//! Finds functions and calls in the lines of a file, from the places that the MIR has of them.

use super::mir::Span;

/// Whether `line` has the word `word` and then `after`.
fn has(line: &str, word: &str, after: impl Fn(&str) -> bool) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        let rest = &line[at + word.len()..];
        !line[..at].ends_with(part) && !rest.starts_with(part) && after(rest)
    })
}

/// The first and the last line of a function or a constant. The MIR has the line with the type of
/// its result, or the one of a macro that wrote it anew.
pub fn range(lines: &[String], start: u32, name: &str) -> (u32, u32) {
    let at = (start as usize).min(lines.len());
    let first = at.saturating_sub(60);
    let has_name = |line: &String| {
        let mut words = ["fn", "const", "static"].iter();
        words.any(|word| has(line, word, |rest| has(rest, name, |_| true)))
    };
    // Of a function with an attribute it has the line of that, which is before the name.
    let before = lines[first..at].iter().rposition(has_name);
    let before = before.filter(|found| end(lines, (first + found) as u32 + 1) >= start);
    let last = (end(lines, start) as usize).min(lines.len());
    let after = || Some(at + lines.get(at..last)?.iter().position(has_name)?);
    let line = before.map(|found| first + found).or_else(after);
    line.map_or((start, start), |line| {
        let line = line as u32 + 1;
        (line, end(lines, line))
    })
}

/// The last line of the function that starts at `line`.
fn end(lines: &[String], line: u32) -> u32 {
    let from = (line as usize).saturating_sub(1);
    let Some(first) = lines.get(from) else {
        return line;
    };
    if first.trim_end().ends_with(['}', ';']) {
        return line;
    }
    let indent = &first[..first.len() - first.trim_start().len()];
    let closes = |l: &String| {
        let line = l.strip_prefix(indent).unwrap_or_default().trim_end();
        line == "}" || line.ends_with(';') && !line.starts_with(char::is_whitespace)
    };
    let found = lines[from..].iter().position(closes);
    found.map_or(line, |at| line + at as u32)
}

/// The line of `span` that has the name of its call. The arguments of the call end where `span`
/// does, so the name is before the bracket that they start with. Around the whole call can be more
/// brackets.
pub fn place(lines: &[String], span: &Span, name: &str) -> u32 {
    let mut depth = 0;
    let mut inside: Option<(u32, u32)> = None;
    let last = span.last_line.min(lines.len() as u32);
    for number in (span.line.max(1)..=last).rev() {
        let line = lines.get(number as usize - 1).map_or("", String::as_str);
        let end = line
            .char_indices()
            .nth((span.end_column as usize).saturating_sub(1));
        let end = end.filter(|_| number == span.last_line);
        let line = &line[..end.map_or(line.len(), |(at, _)| at)];
        for (at, sign) in line.char_indices().rev() {
            match sign {
                ')' => depth += 1,
                '(' => {
                    let called = |rest: &str| rest.is_empty() || rest.starts_with("::<");
                    if has(&line[..at], name, called) && inside.is_none_or(|(of, _)| depth < of) {
                        inside = Some((depth, number));
                    }
                    if depth <= 1 {
                        return inside.map_or(span.line, |(_, number)| number);
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
    }
    span.line
}
