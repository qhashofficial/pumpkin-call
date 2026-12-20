//! Names in MIR: types without their parameters, and what a call or an `impl` is about.

/// What a call names, with the types as the MIR writes them.
pub enum Callee<'a> {
    /// `<Type as Trait>::function`
    Trait {
        of: &'a str,
        of_trait: &'a str,
        function: String,
    },
    /// `Type::function`, or `module::function`, or only `function`
    Own { of: &'a str, function: String },
}

/// What an `impl` is about, as the source writes it.
pub struct Header {
    pub of: String,
    pub of_trait: Option<String>,
    /// Its parameters, which stand for any type.
    any: Vec<String>,
}

/// `path` without everything between `<` and `>`.
pub fn plain(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut depth = 0;
    let mut last = ' ';
    for c in path.chars() {
        match c {
            '<' => depth += 1,
            '>' if last != '-' && depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
        last = c;
    }
    while out.contains("::::") {
        out = out.replace("::::", "::");
    }
    out.trim_matches(':').trim().to_string()
}

/// The last part of a path.
pub fn last(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// `text` without these words and lifetimes at its start.
fn without<'a>(mut text: &'a str, words: &[&str], lifetimes: bool) -> &'a str {
    loop {
        let word = words.iter().find_map(|word| text.strip_prefix(word));
        let lifetime = || {
            let name = text.strip_prefix('\'').filter(|_| lifetimes)?;
            let (name, rest) = name.split_once(' ')?;
            (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
                .then_some(rest)
        };
        match word.or_else(lifetime) {
            Some(rest) => text = rest,
            None => return text,
        }
    }
}

/// The bare name of a type: `&mut a::B<C>` is `B`.
pub fn type_name(text: &str) -> String {
    let words = ["&", "*const ", "*mut ", "mut ", "dyn ", "impl "];
    let text = plain(without(text.trim(), &words, true));
    let text = text.split(" + ").next().unwrap_or("").trim();
    let text = without(text, &["&", "mut ", "dyn "], false);
    last(text).trim().to_string()
}

/// The crate a path starts with, if it has more than one part.
pub fn first(path: &str) -> Option<&str> {
    let words = ["&", "*const ", "*mut ", "mut ", "dyn ", "<"];
    let (first, _) = without(path.trim(), &words, true).split_once("::")?;
    Some(first)
}

/// The places of `word` in `text` outside of all brackets.
fn outside<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = text.as_bytes();
    let mut depth = 0;
    let places = bytes.iter().enumerate().filter(move |(at, byte)| {
        match byte {
            b'<' | b'(' | b'[' | b'{' => depth += 1,
            b'>' if *at > 0 && bytes[at - 1] == b'-' => {}
            b'>' | b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        depth == 0 && bytes[*at..].starts_with(word.as_bytes())
    });
    places.map(|(at, _)| at)
}

/// The parts of `text` between the commas outside of all brackets.
pub fn parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut from = 0;
    for at in outside(text, ",").chain([text.len()]) {
        parts.push(text[from..at].trim());
        from = at + 1;
    }
    parts
}

/// The end of the `<…>` that `text` starts with.
pub fn closing(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0;
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'<' => depth += 1,
            b'>' if at == 0 || bytes[at - 1] != b'-' => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    text.len().saturating_sub(1)
}

/// `<Type as Trait>::function` in its three parts.
fn qualified(path: &str) -> (&str, Option<&str>, String) {
    let end = closing(path);
    let inner = path.get(1..end).unwrap_or("");
    let rest = path.get(end + 1..).unwrap_or("").trim_start_matches(':');
    let function = plain(rest);
    let function = function.split("::").next().unwrap_or("").to_string();
    match outside(inner, " as ").next() {
        Some(at) => (&inner[..at], Some(&inner[at + 4..]), function),
        None => (inner, None, function),
    }
}

/// What the call of `path` names.
pub fn callee(path: &str) -> Callee<'_> {
    let path = path.trim();
    if path.starts_with('<') {
        let (of, of_trait, function) = qualified(path);
        return match of_trait {
            Some(of_trait) => Callee::Trait {
                of,
                of_trait,
                function,
            },
            None => Callee::Own { of, function },
        };
    }
    if let Some(at) = path.find("::<impl ") {
        let (of, _, function) = qualified(&path[at + 2..]);
        if !function.is_empty() {
            let of = of.trim_start_matches("impl ");
            return Callee::Own { of, function };
        }
    }
    let parts = outside(path, "::").filter(|at| !path[at + 2..].starts_with('<'));
    let (of, function) = parts
        .last()
        .map_or(("", path), |at| (&path[..at], &path[at + 2..]));
    Callee::Own {
        of,
        function: plain(function),
    }
}

/// Whether the call of `path` goes to a function or a closure that the caller got from elsewhere.
pub fn pointer(path: &str) -> bool {
    match callee(path) {
        Callee::Trait { of, of_trait, .. } => {
            let of = without(of, &["&", "mut "], true);
            ["Fn", "FnMut", "FnOnce"].contains(&type_name(of_trait).as_str())
                && !of.starts_with('{')
        }
        Callee::Own { function, .. } => ["copy ", "move "]
            .iter()
            .any(|word| function.starts_with(word)),
    }
}

/// Whether the MIR does not say which type it is: a parameter, or one that is known only when the
/// program runs.
pub fn open(of: &str) -> bool {
    let of = without(of.trim(), &["&", "mut ", "("], true);
    ["dyn ", "impl ", "<"]
        .iter()
        .any(|word| of.starts_with(word))
        || parameter(&type_name(of))
}

/// Whether a type has the name of a parameter.
pub fn parameter(name: &str) -> bool {
    let mut letters = name.chars();
    name == "Self"
        || (name.len() <= 2
            && letters.next().is_some_and(|c| c.is_ascii_uppercase())
            && letters.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
}

/// Whether a word of a type stands for a type that the MIR does not say.
pub fn unknown(word: &str) -> bool {
    parameter(word) || word == "impl"
}

/// The words and signs of a type, without its lifetimes and modules.
pub fn words(text: &str) -> Vec<&str> {
    let is_word = |c: char| c.is_alphanumeric() || "_$'".contains(c);
    let mut words: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = if is_word(first) {
            rest.find(|c| !is_word(c)).unwrap_or(rest.len())
        } else if rest.starts_with("->") {
            2
        } else {
            first.len_utf8()
        };
        let (word, after) = rest.split_at(end);
        rest = after;
        if word == ":"
            && rest
                .strip_prefix(':')
                .is_some_and(|r| r.starts_with(is_word))
        {
            words.pop();
        } else if !word.starts_with(['\'', ':', '+', ' ']) {
            words.push(word);
        }
    }
    words
}

impl Header {
    /// From the text an `impl` starts with. Code that a derive wrote starts with something else.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.split('{').next().unwrap_or("").trim();
        let text = text.strip_prefix("unsafe").map_or(text, str::trim_start);
        let mut text = text.strip_prefix("impl")?;
        let mut any = Vec::new();
        if text.starts_with('<') {
            let end = closing(text);
            let names = parts(&text[1..end]).into_iter().map(|part| {
                let part = part.trim_start_matches("const ");
                part.split([':', '=']).next().unwrap_or(part).trim()
            });
            any = names.map(str::to_string).collect();
            text = text.get(end + 1..).unwrap_or("");
        }
        let text = text.split(" where ").next().unwrap_or("").trim();
        let found = outside(text, " for ").find(|at| !text[at + 5..].starts_with('<'));
        let (of_trait, of) = found.map_or((None, text), |at| {
            (Some(text[..at].to_string()), &text[at + 5..])
        });
        Some(Self {
            of: of.to_string(),
            of_trait,
            any,
        })
    }

    /// Whether it is for all types that have some trait.
    pub fn wide(&self) -> bool {
        self.any.contains(&type_name(&self.of))
    }

    /// Whether a macro names the type.
    pub fn written(&self) -> bool {
        type_name(&self.of).starts_with('$')
    }

    /// Whether it can be the `impl` that a call of `of_trait` for the type `of` means.
    pub fn fits(&self, of: &str, of_trait: &str) -> bool {
        let own = self.of_trait.as_ref();
        self.matches(&self.of, of) && own.is_some_and(|own| self.matches(own, of_trait))
    }

    /// Whether `called` is `own` with something for each parameter.
    fn matches(&self, own: &str, called: &str) -> bool {
        let called = words(called);
        let mut at = 0;
        for word in words(own) {
            let Some(here) = called.get(at) else {
                return false;
            };
            if word.starts_with('$') || self.any.iter().any(|any| any == word) {
                let mut depth = 0;
                while let Some(next) = called.get(at) {
                    match *next {
                        "<" | "(" | "[" => depth += 1,
                        "," | ";" | ">" | ")" | "]" if depth == 0 => break,
                        ">" | ")" | "]" => depth -= 1,
                        _ => {}
                    }
                    at += 1;
                }
            } else if *here == word {
                at += 1;
            } else {
                // The call does not say either what its own parameters are.
                return unknown(here);
            }
        }
        at == called.len()
    }
}
