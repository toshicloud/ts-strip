//! Statement-level TypeScript stripping helpers: `import type`, `export` modifiers, `class`
//! type headers (`<T>`, `implements`), and simple string/numeric `enum` desugaring.

use super::{Kind, Stripper};

impl<'a> Stripper<'a> {
    /// `import type Foo from "m";`, `import type { A, B } from "m";`, `import type * as N from "m";`
    pub(super) fn import_type(&mut self, k: usize) {
        if !self.is_word(k + 1, "type") || self.nl(k + 1) {
            return;
        }
        let is_type_import = self.punct(k + 2, "{")
            || self.punct(k + 2, "*")
            || (self.name(k + 2) && !self.is_word(k + 2, "from"));
        if is_type_import {
            self.erase_type_import_or_export(k);
        }
    }

    /// `export type { ... }`, `export default function/class/...`, `export const/function/interface/...`
    pub(super) fn export_stmt(&mut self, k: usize) {
        if self.nl(k + 1) {
            return;
        }
        if self.is_word(k + 1, "type") && (self.punct(k + 2, "{") || self.punct(k + 2, "*")) {
            self.erase_type_import_or_export(k);
        } else if self.is_word(k + 1, "default")
            && !self.nl(k + 2)
            && matches!(
                self.word(k + 2),
                Some("function" | "async" | "class" | "interface" | "abstract")
            )
        {
            self.erase(k, k + 1);
        } else if matches!(
            self.word(k + 1),
            Some(
                "const"
                    | "let"
                    | "var"
                    | "function"
                    | "async"
                    | "class"
                    | "interface"
                    | "type"
                    | "declare"
                    | "enum"
                    | "abstract"
            )
        ) {
            self.erase(k, k);
        }
    }

    fn erase_type_import_or_export(&mut self, k: usize) {
        let mut depth = 0usize;
        let mut j = k + 2;
        while !self.end(j) {
            if self.kind(j) == Some(Kind::Punct) {
                match self.text(j) {
                    "{" | "(" | "[" => depth += 1,
                    "}" | ")" | "]" => depth = depth.saturating_sub(1),
                    ";" if depth == 0 => {
                        self.erase(k, j);
                        return;
                    }
                    _ => {}
                }
            }
            if depth == 0
                && (self.kind(j) == Some(Kind::Str) || self.punct(j, "}"))
                && (self.end(j + 1) || self.nl(j + 1))
                && !self.is_word(j + 1, "from")
            {
                self.erase(k, j);
                return;
            }
            j += 1;
        }
        self.erase(k, self.toks.len() - 1);
    }

    /// `class Foo<T> extends Base<U> implements A, B<T> {`
    pub(super) fn class_head(&mut self, k: usize) {
        let mut j = k + 1;
        if self.name(j) {
            j += 1;
        }
        if self.punct(j, "<")
            && let Some(end) = self.ty_params(j, 0)
        {
            self.erase(j, end - 1);
            j = end;
        }
        if self.is_word(j, "extends") {
            j += 1;
            while !self.end(j) && !self.punct(j, "{") && !self.is_word(j, "implements") {
                if self.punct(j, "<")
                    && let Some(end) = self.ty_args(j, 0)
                    && (self.punct(end, "{") || self.is_word(end, "implements"))
                {
                    self.erase(j, end - 1);
                    j = end;
                    break;
                }
                j += 1;
            }
        }
        if self.is_word(j, "implements") {
            let start = j;
            while !self.end(j) && !self.punct(j, "{") {
                j += 1;
            }
            if self.punct(j, "{") && j > start {
                self.erase(start, j - 1);
            }
        }
    }

    /// Desugars simple string/numeric `enum Name { ... }` and `const enum Name { ... }` into JS objects
    /// (`let Name = { ... }` / `const Name = { ... }`), preserving exact byte length when in-place fits
    /// and line count otherwise.
    pub(super) fn enum_decl(
        &mut self,
        k: usize,
        is_const: bool,
        splices: &mut Vec<(usize, usize, String)>,
    ) {
        let enum_k = if is_const { k + 1 } else { k };
        let name_k = enum_k + 1;
        let open = name_k + 1;
        if !self.name(name_k) || self.nl(name_k) || !self.punct(open, "{") {
            return;
        }
        let Some(close) = self.pair(open) else { return };
        struct Member {
            key_k: usize,
            eq_k: Option<usize>,
            val_span: Option<(usize, usize)>,
            auto: Option<i64>,
        }
        let mut members = Vec::new();
        let mut next_num: Option<i64> = Some(0);
        let mut j = open + 1;
        while j < close {
            if !matches!(self.kind(j), Some(Kind::Ident | Kind::Str)) {
                return;
            }
            let key_k = j;
            j += 1;
            if self.punct(j, "=") {
                let eq_k = j;
                j += 1;
                let val_start = j;
                let mut d = 0usize;
                while j < close && !(d == 0 && self.punct(j, ",")) {
                    if self.kind(j) == Some(Kind::Punct) {
                        match self.text(j) {
                            "(" | "[" | "{" => d += 1,
                            ")" | "]" | "}" => d = d.saturating_sub(1),
                            _ => {}
                        }
                    }
                    j += 1;
                }
                if j == val_start {
                    return;
                }
                next_num = self
                    .parse_enum_int(val_start, j)
                    .and_then(|v| v.checked_add(1));
                members.push(Member {
                    key_k,
                    eq_k: Some(eq_k),
                    val_span: Some((val_start, j - 1)),
                    auto: None,
                });
            } else {
                let Some(val) = next_num else { return };
                next_num = val.checked_add(1);
                members.push(Member {
                    key_k,
                    eq_k: None,
                    val_span: None,
                    auto: Some(val),
                });
            }
            if j < close {
                if !self.punct(j, ",") {
                    return;
                }
                j += 1;
            }
        }
        let eq_slot = (self.toks[name_k].end..self.toks[open].start)
            .rev()
            .find(|&p| matches!(self.out[p], b' ' | b'\t'));
        let needs_semi = !self.end(close + 1)
            && !self.nl(close + 1)
            && !self.punct(close + 1, ";")
            && !self.punct(close + 1, "}");
        let semi_slot = if needs_semi {
            let after_close = self.toks[close].end;
            self.out
                .get(after_close)
                .is_some_and(|b| matches!(b, b' ' | b'\t'))
                .then_some(after_close)
        } else {
            None
        };
        let semi_fits = !needs_semi || semi_slot.is_some();
        let auto_fits = members.iter().all(|m| match m.auto {
            None => true,
            Some(v) => {
                let need = format!(":{v}").len();
                let start = self.toks[m.key_k].start;
                let mut ws = 0;
                while ws < start && matches!(self.out[start - 1 - ws], b' ' | b'\t') {
                    ws += 1;
                }
                ws >= need
            }
        });
        if let Some(slot) = eq_slot
            && auto_fits
            && semi_fits
        {
            let (es, ee) = (self.toks[enum_k].start, self.toks[enum_k].end);
            self.out[es..ee].copy_from_slice(if is_const { b"    " } else { b"let " });
            self.out[slot] = b'=';
            if let Some(semi) = semi_slot {
                self.out[semi] = b';';
            }
            for m in &members {
                if let Some(eq) = m.eq_k {
                    self.out[self.toks[eq].start] = b':';
                } else if let Some(v) = m.auto {
                    let (ks, ke) = (self.toks[m.key_k].start, self.toks[m.key_k].end);
                    let text = format!("{}:{v}", &self.src[ks..ke]);
                    let dst = ke - text.len();
                    self.out[dst..ke].copy_from_slice(text.as_bytes());
                }
            }
        } else {
            let span_start = self.toks[k].start;
            let span_end = self.toks[close].end;
            let total_newlines = self.src[span_start..span_end]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            let mut out = format!(
                "{} {} = {{",
                if is_const { "const" } else { "let" },
                self.text(name_k)
            );
            let mut cursor = span_start;
            let mut emitted_nl = 0usize;
            for (idx, m) in members.iter().enumerate() {
                let ks = self.toks[m.key_k].start;
                let nl = self.src[cursor..ks].bytes().filter(|&b| b == b'\n').count();
                for _ in 0..nl {
                    out.push('\n');
                }
                emitted_nl += nl;
                if nl == 0 {
                    out.push(' ');
                }
                cursor = ks;
                out.push_str(self.text(m.key_k));
                out.push_str(": ");
                if let Some((vs, ve)) = m.val_span {
                    let val_src = &self.src[self.toks[vs].start..self.toks[ve].end];
                    out.push_str(val_src);
                    emitted_nl += val_src.bytes().filter(|&b| b == b'\n').count();
                    cursor = self.toks[ve].end;
                } else if let Some(v) = m.auto {
                    out.push_str(&v.to_string());
                    cursor = self.toks[m.key_k].end;
                }
                if idx + 1 < members.len() {
                    out.push(',');
                }
            }
            for _ in emitted_nl..total_newlines {
                out.push('\n');
            }
            if emitted_nl == total_newlines {
                out.push(' ');
            }
            out.push('}');
            if !self.punct(close + 1, ";") {
                out.push(';');
            }
            splices.push((span_start, span_end, out));
        }
        for flag in &mut self.erased[k..=close] {
            *flag = true;
        }
    }

    /// Emits `this.<prop> = <prop>;` assignments on the same line for constructor parameter properties,
    /// placing them immediately after `{` in base classes or after each `super(...)` call in derived classes.
    pub(super) fn emit_param_prop_inits(
        &self,
        body_open: usize,
        props: &[&str],
        splices: &mut Vec<(usize, usize, String)>,
    ) {
        let Some(body_close) = self.pair(body_open) else {
            return;
        };
        let init: String = props.iter().map(|p| format!(" this.{p} = {p};")).collect();
        let mut super_calls = Vec::new();
        let mut j = body_open + 1;
        while j < body_close {
            // Skip nested function/class bodies so their `super(...)` calls are not treated as ours.
            if (self.is_word(j, "function") || self.is_word(j, "class"))
                && !(j > 0 && (self.punct(j - 1, ".") || self.punct(j - 1, "?.")))
            {
                let mut k = j + 1;
                while k < body_close && !self.punct(k, "{") {
                    k += 1;
                }
                if let Some(close) = self.pair(k)
                    && close < body_close
                {
                    j = close + 1;
                    continue;
                }
            }
            if self.punct(j, "=>")
                && self.punct(j + 1, "{")
                && let Some(close) = self.pair(j + 1)
                && close < body_close
            {
                j = close + 1;
                continue;
            }
            if self.is_word(j, "super")
                && !(j > 0 && (self.punct(j - 1, ".") || self.punct(j - 1, "?.")))
                && self.punct(j + 1, "(")
                && let Some(close) = self.pair(j + 1)
                && close < body_close
            {
                super_calls.push((j, close));
                j = close + 1;
                continue;
            }
            j += 1;
        }
        if super_calls.is_empty() {
            let pos = self.toks[body_open].end;
            splices.push((pos, pos, init));
            return;
        }
        // In derived constructors, wrap each `super(...)` in `(super(...), this.p = p, ..., this)`.
        // Because `super(...)` evaluates to `this`, this preserves expression semantics everywhere
        // (chained `super().setup()`, unbraced `if (x) super().setup(); else super();`, `const s = super()`).
        let expr_init: String = props.iter().map(|p| format!(", this.{p} = {p}")).collect();
        for (super_k, super_close) in super_calls {
            let start_pos = self.toks[super_k].start;
            let end_pos = self.toks[super_close].end;
            let needs_leading_semi = self.nl(super_k)
                && super_k > body_open + 1
                && !self.punct(super_k - 1, ";")
                && !self.punct(super_k - 1, "{")
                && !self.punct(super_k - 1, "}")
                && !self.punct(super_k - 1, ")")
                && !self.is_word(super_k - 1, "else")
                && !self.punct(super_k - 1, "=")
                && !self.punct(super_k - 1, "(")
                && !self.punct(super_k - 1, ",");
            let prefix = if needs_leading_semi { ";(" } else { "(" };
            splices.push((start_pos, start_pos, prefix.to_owned()));
            splices.push((end_pos, end_pos, format!("{expr_init}, this)")));
        }
    }

    fn parse_enum_int(&self, start: usize, end: usize) -> Option<i64> {
        if end == start + 1 && self.kind(start) == Some(Kind::Num) {
            self.text(start).parse::<i64>().ok()
        } else if end == start + 2
            && self.punct(start, "-")
            && self.kind(start + 1) == Some(Kind::Num)
        {
            self.text(start + 1)
                .parse::<i64>()
                .ok()
                .and_then(i64::checked_neg)
        } else {
            None
        }
    }
}
