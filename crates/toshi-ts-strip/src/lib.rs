#![forbid(unsafe_code)]
//! Zero-dependency, line-preserving TypeScript type stripper.
//!
//! `toshi-ts-strip` erases TypeScript type syntax from source text before it reaches a
//! JavaScript-only engine. It lexes the input the way a JavaScript engine does (strings,
//! template literals and the expressions inside `${ ... }`, comments, and regular expressions
//! told apart from division by the token before them), then removes only the type syntax it
//! recognizes:
//!
//! - `type Name<...> = Type;`, `interface Name<...> extends ... { ... }` and `declare ...` statements;
//! - a `const`/`let`/`var` binding's annotation (`const x: T = ...`, `let x!: T;`);
//! - parameter annotations and optional marks (`(a: T, b?: U = 1)`) and return types (`): R {`, `): R =>`) of
//!   functions, methods and arrow functions, and a `catch (e: unknown)` binding;
//! - `import type ...` / `export type ...` statements and `export` / `abstract` modifiers;
//! - class type parameters and `implements` clauses, and type arguments right before a call's `(`
//!   (`new Map<K, V>()`, `f<T>(x)`);
//! - `as Type`, `as const` and `satisfies Type`;
//! - a postfix non-null `!` (`x!.y`, `f()!`);
//! - `enum` declarations and constructor parameter properties, desugared into equivalent JavaScript.
//!
//! Erased bytes become ASCII spaces and every line break stays where it was, so line numbers
//! (and, for pure type erasure, byte lengths and columns) in the output match the input exactly.
//! Desugared `enum` declarations and parameter properties keep line numbers too; only their
//! byte length can grow. Anything the stripper does not recognize is left as written: plain
//! JavaScript comes out byte for byte unchanged.
//!
//! # Examples
//!
//! ```
//! use toshi_ts_strip::strip_types;
//!
//! let source = "interface Point { x: number; y: number }\nconst p: Point = { x: 1, y: 2 };\nconsole.log(p.x);";
//! let js = strip_types(source);
//!
//! assert_eq!(js.lines().count(), source.lines().count());
//! assert_eq!(js.len(), source.len());
//! assert!(!js.contains("interface"));
//! assert!(js.contains("const p"));
//! ```
//!
//! ```
//! use toshi_ts_strip::strip_types;
//!
//! let source = "const n: number = 1;\nfunction id<T>(x: T): T { return x; }";
//! let js = strip_types(source);
//!
//! assert_eq!(js.len(), source.len());
//! assert_eq!(js, "const n         = 1;\nfunction id   (x   )    { return x; }");
//! ```

/// Deepest nesting of type syntax the stripper follows; a deeper type is left as written.
const MAX_TYPE_DEPTH: usize = 64;

/// Words that never start a type or name a binding.
const KEYWORDS: &[&str] = &[
    "as",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "keyof",
    "let",
    "new",
    "of",
    "return",
    "satisfies",
    "switch",
    "throw",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Words after which a `/` starts a regular expression rather than a division.
const REGEX_AFTER: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
];

/// Words before a `(` whose parenthesized part is never a parameter list.
const NOT_FUNCTION_HEAD: &[&str] = &[
    "if",
    "while",
    "for",
    "switch",
    "with",
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
];

/// Multi-character punctuators, longest first. `>` is always lexed alone so `Array<Array<T>>` closes twice.
const PUNCTUATORS: &[&str] = &[
    "...", "===", "!==", "**=", "<<=", "&&=", "||=", "??=", "=>", "==", "!=", "<=", "<<", "&&",
    "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**",
];

/// `source` with its TypeScript type syntax replaced by spaces; every line break, and so every line number, is
/// kept. A program without type syntax comes back unchanged.
pub fn strip_types(source: &str) -> String {
    let mut stripper = Stripper::new(source);
    stripper.run();
    String::from_utf8(stripper.out).unwrap_or_else(|_| source.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Ident,
    Num,
    Str,
    /// A template literal's text up to and including a `${`.
    TplOpen,
    /// A template literal's text up to and including its closing backtick.
    TplClose,
    Regex,
    Punct,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tok {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// A line break sits between this token and the one before it.
    nl_before: bool,
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$' | b'#') || byte >= 0x80
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

pub(crate) fn lex(src: &str) -> Vec<Tok> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut toks: Vec<Tok> = Vec::new();
    // One entry per open `{`: true when it is a template literal's `${`.
    let mut braces: Vec<bool> = Vec::new();
    let mut nl = false;
    let mut i = 0;
    while i < n {
        let c = bytes[i];
        match c {
            b'\n' => {
                nl = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' | 0x0b | 0x0c => {
                i += 1;
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < n && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let mut j = i + 2;
                while j < n && (bytes[j] != b'*' || bytes.get(j + 1) != Some(&b'/')) {
                    if bytes[j] == b'\n' {
                        nl = true;
                    }
                    j += 1;
                }
                i = (j + 2).min(n);
                continue;
            }
            _ => {}
        }
        let start = i;
        let kind = if c == b'\'' || c == b'"' {
            i = scan_string(bytes, i);
            Kind::Str
        } else if c == b'`' || (c == b'}' && braces.last() == Some(&true)) {
            if c == b'}' {
                braces.pop();
            }
            let (end, open) = scan_template(bytes, i + 1);
            i = end;
            if open {
                braces.push(true);
                Kind::TplOpen
            } else {
                Kind::TplClose
            }
        } else if is_ident_start(c) {
            i += 1;
            while i < n && is_ident_byte(bytes[i]) {
                i += 1;
            }
            Kind::Ident
        } else if c.is_ascii_digit()
            || (c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            i = scan_number(bytes, i);
            Kind::Num
        } else if c == b'/'
            && regex_allowed(src, &toks)
            && let Some(end) = scan_regex(bytes, i)
        {
            i = end;
            Kind::Regex
        } else {
            i = punct_end(bytes, i);
            match c {
                b'{' => braces.push(false),
                b'}' => {
                    braces.pop();
                }
                _ => {}
            }
            Kind::Punct
        };
        toks.push(Tok {
            kind,
            start,
            end: i,
            nl_before: nl,
        });
        nl = false;
    }
    toks
}

fn scan_string(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut j = start + 1;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            // An unterminated string ends at its line, as the engine will report.
            b'\n' => return j,
            byte if byte == quote => return j + 1,
            _ => j += 1,
        }
    }
    bytes.len()
}

/// Scans template text from `j` to its closing backtick (`false`) or the end of its next `${` (`true`).
fn scan_template(bytes: &[u8], mut j: usize) -> (usize, bool) {
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'`' => return (j + 1, false),
            b'$' if bytes.get(j + 1) == Some(&b'{') => return (j + 2, true),
            _ => j += 1,
        }
    }
    (bytes.len(), false)
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let hex = bytes[start] == b'0' && matches!(bytes.get(start + 1), Some(b'x' | b'X'));
    let mut j = start + 1;
    while j < bytes.len() {
        let byte = bytes[j];
        let digit = byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.';
        let exponent_sign =
            matches!(byte, b'+' | b'-') && !hex && matches!(bytes[j - 1], b'e' | b'E');
        if digit || exponent_sign {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// The end of a regular expression literal starting at `start`, or `None` when the line ends first.
fn scan_regex(bytes: &[u8], start: usize) -> Option<usize> {
    let mut j = start + 1;
    let mut class = false;
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b'\n' => return None,
            b'[' => {
                class = true;
                j += 1;
            }
            b']' => {
                class = false;
                j += 1;
            }
            b'/' if !class => {
                j += 1;
                while j < bytes.len() && is_ident_byte(bytes[j]) {
                    j += 1;
                }
                return Some(j);
            }
            _ => j += 1,
        }
    }
    None
}

fn regex_allowed(src: &str, toks: &[Tok]) -> bool {
    let Some(prev) = toks.last() else {
        return true;
    };
    let text = &src[prev.start..prev.end];
    match prev.kind {
        Kind::Punct if text == ")" => closes_control_head(src, toks),
        Kind::Punct => !matches!(text, "]" | "}" | "++" | "--"),
        Kind::Ident => REGEX_AFTER.contains(&text),
        Kind::TplOpen => true,
        Kind::Num | Kind::Str | Kind::TplClose | Kind::Regex => false,
    }
}

/// Whether the `)` at the end of `toks` closes an `if`/`while`/`for`/`with` header (after which `/` starts a regex).
fn closes_control_head(src: &str, toks: &[Tok]) -> bool {
    let mut depth = 0usize;
    for k in (0..toks.len()).rev() {
        if toks[k].kind != Kind::Punct {
            continue;
        }
        match &src[toks[k].start..toks[k].end] {
            ")" => depth += 1,
            "(" => {
                depth -= 1;
                if depth == 0 {
                    let is_member = k >= 2
                        && toks[k - 2].kind == Kind::Punct
                        && matches!(&src[toks[k - 2].start..toks[k - 2].end], "." | "?.");
                    return !is_member
                        && k > 0
                        && toks[k - 1].kind == Kind::Ident
                        && matches!(
                            &src[toks[k - 1].start..toks[k - 1].end],
                            "if" | "while" | "for" | "with"
                        );
                }
            }
            _ => {}
        }
    }
    false
}

fn punct_end(bytes: &[u8], i: usize) -> usize {
    let rest = &bytes[i..];
    for punct in PUNCTUATORS {
        if rest.starts_with(punct.as_bytes()) {
            // `a?.5:b` is a conditional, not optional chaining.
            if *punct == "?." && bytes.get(i + 2).is_some_and(u8::is_ascii_digit) {
                continue;
            }
            return i + punct.len();
        }
    }
    i + 1
}

fn matching(src: &str, toks: &[Tok]) -> Vec<Option<usize>> {
    let mut pairs = vec![None; toks.len()];
    let mut open: Vec<usize> = Vec::new();
    for (k, tok) in toks.iter().enumerate() {
        if tok.kind != Kind::Punct {
            continue;
        }
        let want = match &src[tok.start..tok.end] {
            "(" | "[" | "{" => {
                open.push(k);
                continue;
            }
            ")" => "(",
            "]" => "[",
            "}" => "{",
            _ => continue,
        };
        if let Some(&o) = open.last()
            && src.get(toks[o].start..toks[o].end) == Some(want)
        {
            open.pop();
            pairs[o] = Some(k);
            pairs[k] = Some(o);
        }
    }
    pairs
}

struct Stripper<'a> {
    src: &'a str,
    toks: Vec<Tok>,
    pairs: Vec<Option<usize>>,
    erased: Vec<bool>,
    out: Vec<u8>,
}

mod statements;
mod stripper;

#[cfg(test)]
mod tests;
