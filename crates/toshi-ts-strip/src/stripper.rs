use super::{KEYWORDS, Kind, MAX_TYPE_DEPTH, NOT_FUNCTION_HEAD, Stripper, lex, matching};

impl<'a> Stripper<'a> {
    pub(super) fn new(src: &'a str) -> Self {
        let toks = lex(src);
        let pairs = matching(src, &toks);
        let erased = vec![false; toks.len()];
        Self {
            src,
            toks,
            pairs,
            erased,
            out: src.as_bytes().to_vec(),
        }
    }

    pub(super) fn text(&self, k: usize) -> &'a str {
        let src = self.src;
        self.toks.get(k).map_or("", |tok| &src[tok.start..tok.end])
    }

    pub(super) fn kind(&self, k: usize) -> Option<Kind> {
        self.toks.get(k).map(|tok| tok.kind)
    }

    pub(super) fn punct(&self, k: usize, punct: &str) -> bool {
        self.kind(k) == Some(Kind::Punct) && self.text(k) == punct
    }

    pub(super) fn word(&self, k: usize) -> Option<&'a str> {
        (self.kind(k) == Some(Kind::Ident)).then(|| self.text(k))
    }

    pub(super) fn is_word(&self, k: usize, word: &str) -> bool {
        self.word(k) == Some(word)
    }

    /// An identifier that can name a binding or a type.
    pub(super) fn name(&self, k: usize) -> bool {
        self.word(k).is_some_and(|word| !KEYWORDS.contains(&word))
    }

    pub(super) fn nl(&self, k: usize) -> bool {
        self.toks.get(k).is_some_and(|tok| tok.nl_before)
    }

    pub(super) fn end(&self, k: usize) -> bool {
        k >= self.toks.len()
    }

    pub(super) fn pair(&self, k: usize) -> Option<usize> {
        self.pairs.get(k).copied().flatten()
    }

    /// Replaces tokens `first..=last`, and whatever sits between them, with spaces, keeping line breaks.
    pub(super) fn erase(&mut self, first: usize, last: usize) {
        if first > last || last >= self.toks.len() {
            return;
        }
        let (start, end) = (self.toks[first].start, self.toks[last].end);
        for byte in &mut self.out[start..end] {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = b' ';
            }
        }
        for flag in &mut self.erased[first..=last] {
            *flag = true;
        }
    }

    /// The token ends an expression: a value, or a closing bracket.
    fn expr_end(&self, k: usize) -> bool {
        match self.kind(k) {
            Some(Kind::Ident) => !KEYWORDS.contains(&self.text(k)),
            Some(Kind::Num | Kind::Str | Kind::TplClose | Kind::Regex) => true,
            Some(Kind::Punct) => matches!(self.text(k), ")" | "]" | "}"),
            Some(Kind::TplOpen) | None => false,
        }
    }

    pub(super) fn run(&mut self) {
        let mut depth = 0usize;
        // The bracket depth of each `?` still waiting for its `:`.
        let mut ternary: Vec<usize> = Vec::new();
        // The bracket depth of each `const`/`let`/`var` declaration a `,` continues.
        let mut decls: Vec<usize> = Vec::new();
        let mut splices: Vec<(usize, usize, String)> = Vec::new();
        let mut last: Option<usize> = None;
        let mut k = 0;
        while k < self.toks.len() {
            if self.erased[k] {
                k += 1;
                continue;
            }
            match self.kind(k) {
                Some(Kind::Ident) => match self.text(k) {
                    "const"
                        if self.at_statement(k, last)
                            && self.is_word(k + 1, "enum")
                            && !self.nl(k + 1) =>
                    {
                        self.enum_decl(k, true, &mut splices);
                    }
                    "enum" if self.at_statement(k, last) => self.enum_decl(k, false, &mut splices),
                    "import" if self.at_statement(k, last) => self.import_type(k),
                    "export" if self.at_statement(k, last) => self.export_stmt(k),
                    "abstract"
                        if self.at_statement(k, last)
                            && self.is_word(k + 1, "class")
                            && !self.nl(k + 1) =>
                    {
                        self.erase(k, k);
                    }
                    "class" if !last.is_some_and(|l| self.punct(l, ".") || self.punct(l, "?.")) => {
                        self.class_head(k);
                    }
                    "const" | "let" | "var" if self.declares(k, last) => {
                        if decls.last() != Some(&depth) {
                            decls.push(depth);
                        }
                        self.binding(k + 1);
                    }
                    "type" if self.statement_start(k, last) => self.type_alias(k),
                    "interface" if self.statement_start(k, last) => self.interface(k),
                    "declare" if self.statement_start(k, last) => self.declare(k),
                    "as" | "satisfies"
                        if last.is_some_and(|l| self.expr_end(l))
                            && !self.nl(k)
                            && !self.method_head(k) =>
                    {
                        self.assertion(k);
                    }
                    _ => {}
                },
                Some(Kind::Punct) => match self.text(k) {
                    "," if decls.last() == Some(&depth) => self.binding(k + 1),
                    "(" => self.paren(k, last, ternary.last() == Some(&depth), &mut splices),
                    "<" => self.angle(k, last),
                    "!" => self.non_null(k, last),
                    _ => {}
                },
                _ => {}
            }
            if self.erased[k] {
                k += 1;
                continue;
            }
            if self.kind(k) == Some(Kind::Punct) {
                match self.text(k) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth = depth.saturating_sub(1);
                        ternary.retain(|open| *open <= depth);
                        decls.retain(|open| *open <= depth);
                    }
                    "?" => ternary.push(depth),
                    ":" if ternary.last() == Some(&depth) => {
                        ternary.pop();
                    }
                    ";" if decls.last() == Some(&depth) => {
                        decls.pop();
                    }
                    _ => {}
                }
            }
            last = Some(k);
            k += 1;
        }
        if !splices.is_empty() {
            splices.sort_by_key(|(s, e, _)| (*s, *e));
            let final_len = splices.iter().try_fold(self.out.len(), |acc, (s, e, r)| {
                acc.checked_sub(e - s)?.checked_add(r.len())
            });
            if final_len.is_some_and(|len| len <= 65_536) {
                for (start, end, repl) in splices.into_iter().rev() {
                    self.out.splice(start..end, repl.into_bytes());
                }
            }
        }
    }

    /// The `const`, `let` or `var` at `k` declares: it isn't a member's name (`o.const`) and a binding follows
    /// it. Anywhere else the word is a key or a name, as in `{ const: "a" }` or `{ let, b }`.
    fn declares(&self, k: usize, last: Option<usize>) -> bool {
        let member = last.is_some_and(|l| self.punct(l, ".") || self.punct(l, "?."));
        !member
            && (self.kind(k + 1) == Some(Kind::Ident)
                || self.punct(k + 1, "{")
                || self.punct(k + 1, "["))
    }

    /// The word at `k` names a method, as in `set as(v) {}`: a parameter list and then a body follow it.
    fn method_head(&self, k: usize) -> bool {
        if !self.punct(k + 1, "(") {
            return false;
        }
        let Some(close) = self.pair(k + 1) else {
            return false;
        };
        let mut body = close + 1;
        if self.punct(body, ":")
            && let Some(end) = self.return_type(body + 1)
        {
            body = end;
        }
        self.punct(body, "{") && !self.nl(body)
    }

    fn at_statement(&self, k: usize, last: Option<usize>) -> bool {
        match last {
            None => true,
            Some(l) => {
                self.punct(l, ";")
                    || self.punct(l, "{")
                    || self.punct(l, "}")
                    || (self.nl(k) && self.expr_end(l))
            }
        }
    }

    /// `k` starts a statement and is followed, on its line, by a name: `type Name`, `interface Name`.
    fn statement_start(&self, k: usize, last: Option<usize>) -> bool {
        self.word(k + 1).is_some() && !self.nl(k + 1) && self.at_statement(k, last)
    }

    // ---- types ----------------------------------------------------------------------------------------------

    /// The token after the type starting at `k`, or `None` when no type starts there.
    fn ty(&self, k: usize, depth: usize) -> Option<usize> {
        if depth > MAX_TYPE_DEPTH {
            return None;
        }
        let mut k = k;
        if self.punct(k, "|") || self.punct(k, "&") {
            k += 1;
        }
        k = self.ty_operand(k, depth)?;
        while self.punct(k, "|") || self.punct(k, "&") {
            k = self.ty_operand(k + 1, depth)?;
        }
        Some(k)
    }

    fn type_start(&self, k: usize) -> bool {
        match self.kind(k) {
            Some(Kind::Ident) => self.name(k),
            Some(Kind::Str | Kind::Num) => true,
            Some(Kind::Punct) => matches!(self.text(k), "(" | "[" | "{" | "-"),
            _ => false,
        }
    }

    fn ty_operand(&self, k: usize, depth: usize) -> Option<usize> {
        let mut k = k;
        while matches!(
            self.word(k),
            Some("keyof" | "typeof" | "readonly" | "unique" | "infer")
        ) && self.type_start(k + 1)
        {
            k += 1;
        }
        k = self.ty_primary(k, depth)?;
        while !self.nl(k) && self.punct(k, "[") {
            if self.punct(k + 1, "]") {
                k += 2;
            } else {
                k = self.ty(k + 1, depth + 1)?;
                if !self.punct(k, "]") {
                    return None;
                }
                k += 1;
            }
        }
        Some(k)
    }

    fn ty_primary(&self, k: usize, depth: usize) -> Option<usize> {
        match self.kind(k)? {
            Kind::Str | Kind::Num => Some(k + 1),
            Kind::TplClose if self.text(k).starts_with('`') => Some(k + 1),
            Kind::Punct => match self.text(k) {
                "{" | "[" => Some(self.pair(k)? + 1),
                "(" => {
                    let close = self.pair(k)?;
                    if self.punct(close + 1, "=>") {
                        self.ty(close + 2, depth + 1)
                    } else {
                        (self.ty(k + 1, depth + 1)? == close).then_some(close + 1)
                    }
                }
                "-" => (self.kind(k + 1) == Some(Kind::Num)).then_some(k + 2),
                "<" => {
                    let open = self.ty_params(k, depth + 1)?;
                    let close = self.pair(open)?;
                    (self.punct(open, "(") && self.punct(close + 1, "=>"))
                        .then(|| self.ty(close + 2, depth + 1))
                        .flatten()
                }
                _ => None,
            },
            Kind::Ident => {
                if self.is_word(k, "new") && self.punct(k + 1, "(") {
                    let close = self.pair(k + 1)?;
                    return if self.punct(close + 1, "=>") {
                        self.ty(close + 2, depth + 1)
                    } else {
                        None
                    };
                }
                // `void` is a keyword in an expression and a type in an annotation.
                if !self.name(k) && !self.is_word(k, "void") {
                    return None;
                }
                let mut k = k + 1;
                while !self.nl(k) && self.punct(k, ".") && self.word(k + 1).is_some() {
                    k += 2;
                }
                if !self.nl(k)
                    && self.punct(k, "<")
                    && let Some(end) = self.ty_args(k, depth + 1)
                {
                    k = end;
                }
                Some(k)
            }
            _ => None,
        }
    }

    /// `<Type, ...>` at `k`: the token after its `>`.
    pub(super) fn ty_args(&self, k: usize, depth: usize) -> Option<usize> {
        if depth > MAX_TYPE_DEPTH || !self.punct(k, "<") {
            return None;
        }
        let mut k = k + 1;
        loop {
            k = self.ty(k, depth + 1)?;
            if self.punct(k, ",") {
                k += 1;
                continue;
            }
            return self.punct(k, ">").then_some(k + 1);
        }
    }

    /// `<T extends U = V, ...>` at `k`: the token after its `>`.
    pub(super) fn ty_params(&self, k: usize, depth: usize) -> Option<usize> {
        if depth > MAX_TYPE_DEPTH || !self.punct(k, "<") {
            return None;
        }
        let mut k = k + 1;
        loop {
            while matches!(self.word(k), Some("const" | "in" | "out")) && self.name(k + 1) {
                k += 1;
            }
            if !self.name(k) {
                return None;
            }
            k += 1;
            if self.is_word(k, "extends") {
                k = self.ty(k + 1, depth + 1)?;
            }
            if self.punct(k, "=") {
                k = self.ty(k + 1, depth + 1)?;
            }
            if self.punct(k, ",") {
                k += 1;
                if self.punct(k, ">") {
                    return Some(k + 1);
                }
                continue;
            }
            return self.punct(k, ">").then_some(k + 1);
        }
    }

    /// A return type at `k`, type predicates (`x is T`, `asserts x`) included.
    fn return_type(&self, k: usize) -> Option<usize> {
        let mut k = k;
        if self.is_word(k, "asserts") && self.name(k + 1) {
            k += 1;
            if !self.is_word(k + 1, "is") {
                return Some(k + 1);
            }
        }
        if self.word(k).is_some() && self.is_word(k + 1, "is") {
            return self.ty(k + 2, 0);
        }
        self.ty(k, 0)
    }

    // ---- constructs -----------------------------------------------------------------------------------------

    /// A declarator's binding at `k` and its annotation: `x: T`, `[a, b]: T`, `{ a }: T`, `x!: T`.
    fn binding(&mut self, k: usize) {
        let mut b = if self.name(k) {
            k + 1
        } else if self.punct(k, "[") || self.punct(k, "{") {
            match self.pair(k) {
                Some(close) => close + 1,
                None => return,
            }
        } else {
            return;
        };
        let definite = self.punct(b, "!") && self.punct(b + 1, ":");
        if definite {
            b += 1;
        }
        if !self.punct(b, ":") {
            return;
        }
        let Some(end) = self.ty(b + 1, 0) else {
            return;
        };
        let ends = self.end(end)
            || self.nl(end)
            || matches!(self.word(end), Some("in" | "of"))
            || (self.kind(end) == Some(Kind::Punct)
                && matches!(self.text(end), "=" | "," | ";" | ")" | "}"));
        if ends {
            self.erase(if definite { b - 1 } else { b }, end - 1);
        }
    }

    /// `type Name<...> = Type;`
    fn type_alias(&mut self, k: usize) {
        let mut e = k + 2;
        if self.punct(e, "<") {
            match self.ty_params(e, 0) {
                Some(end) => e = end,
                None => return,
            }
        }
        if !self.punct(e, "=") {
            return;
        }
        let Some(mut end) = self.ty(e + 1, 0) else {
            return;
        };
        if self.punct(end, ";") {
            end += 1;
        } else if !(self.end(end) || self.nl(end) || self.punct(end, "}")) {
            return;
        }
        self.erase(k, end - 1);
    }

    /// `interface Name<...> extends A, B { ... }`
    fn interface(&mut self, k: usize) {
        let mut e = k + 2;
        if self.punct(e, "<") {
            match self.ty_params(e, 0) {
                Some(end) => e = end,
                None => return,
            }
        }
        if self.is_word(e, "extends") {
            loop {
                match self.ty(e + 1, 0) {
                    Some(end) => e = end,
                    None => return,
                }
                if !self.punct(e, ",") {
                    break;
                }
            }
        }
        if !self.punct(e, "{") {
            return;
        }
        if let Some(close) = self.pair(e) {
            self.erase(k, close);
        }
    }

    /// `declare const x: T;`, `declare function f(): T;`, `declare namespace N { ... }`, ...
    fn declare(&mut self, k: usize) {
        let Some(what) = self.word(k + 1) else {
            return;
        };
        let block = match what {
            "namespace" | "module" | "global" | "class" | "enum" | "abstract" => true,
            "const" | "let" | "var" | "function" | "type" | "interface" | "async" => false,
            _ => return,
        };
        let mut depth = 0usize;
        let mut j = k + 1;
        while !self.end(j) {
            if self.kind(j) == Some(Kind::Punct) {
                match self.text(j) {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" => depth = depth.saturating_sub(1),
                    "}" => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 && block {
                            self.erase(k, j);
                            return;
                        }
                    }
                    ";" if depth == 0 => {
                        self.erase(k, j);
                        return;
                    }
                    _ => {}
                }
            }
            let next = j + 1;
            if depth == 0 && !block && self.nl(next) && !self.continues(j, next) {
                self.erase(k, j);
                return;
            }
            j += 1;
        }
        self.erase(k, self.toks.len() - 1);
    }

    /// A type statement runs on across the line break between `j` and `next`.
    fn continues(&self, j: usize, next: usize) -> bool {
        let open_end = self.kind(j) == Some(Kind::Punct)
            && matches!(
                self.text(j),
                "," | ":" | "|" | "&" | "=>" | "=" | "." | "<" | "?"
            );
        let open_start = (self.kind(next) == Some(Kind::Punct)
            && matches!(
                self.text(next),
                "|" | "&" | "." | "=>" | "{" | ">" | "?" | ":"
            ))
            || matches!(self.word(next), Some("extends" | "implements"));
        open_end || open_start
    }

    /// `expr as T`, `expr as const`, `expr satisfies T`
    fn assertion(&mut self, k: usize) {
        if self.is_word(k, "as") && self.is_word(k + 1, "const") {
            self.erase(k, k + 1);
            return;
        }
        if let Some(end) = self.ty(k + 1, 0) {
            self.erase(k, end - 1);
        }
    }

    /// A `(` at `k`: a parameter list when an arrow, a return type or a function body follows its `)`.
    fn paren(
        &mut self,
        k: usize,
        last: Option<usize>,
        in_ternary: bool,
        splices: &mut Vec<(usize, usize, String)>,
    ) {
        let Some(close) = self.pair(k) else {
            return;
        };
        let is_constructor = last.is_some_and(|l| self.is_word(l, "constructor"));
        let head = last.is_some_and(|l| {
            self.word(l)
                .is_some_and(|word| !NOT_FUNCTION_HEAD.contains(&word))
        });
        let after = close + 1;
        if self.punct(after, "=>") && !self.nl(after) {
            self.params(k, close, false);
        } else if self.punct(after, ":") {
            // `cond ? (a) : b` is a conditional, not a return type.
            if in_ternary {
                return;
            }
            let Some(end) = self.return_type(after + 1) else {
                return;
            };
            let arrow = self.punct(end, "=>") && !self.nl(end);
            let body = head && self.punct(end, "{");
            if (arrow || body)
                && let Some(props) = self.params(k, close, is_constructor && body)
            {
                self.erase(after, end - 1);
                if body && !props.is_empty() {
                    self.emit_param_prop_inits(end, &props, splices);
                }
            }
        } else if head
            && self.punct(after, "{")
            && (!self.nl(after) || is_constructor)
            && let Some(props) = self.params(k, close, is_constructor)
            && !props.is_empty()
        {
            self.emit_param_prop_inits(after, &props, splices);
        }
    }

    /// Erases the annotations of the parameter list `open..=close`, returning any constructor parameter
    /// property names whose modifiers were stripped (`None`, erasing nothing, when it isn't a param list).
    fn params(&mut self, open: usize, close: usize, is_constructor: bool) -> Option<Vec<&'a str>> {
        let mut erase: Vec<(usize, usize)> = Vec::new();
        let mut props: Vec<&'a str> = Vec::new();
        let mut j = open + 1;
        while j < close {
            let mut had_prop_mod = false;
            while matches!(
                self.word(j),
                Some("public" | "private" | "protected" | "readonly" | "override")
            ) && (self.name(j + 1) || self.punct(j + 1, "{") || self.punct(j + 1, "["))
            {
                had_prop_mod = true;
                erase.push((j, j));
                j += 1;
            }
            if self.punct(j, "...") {
                j += 1;
            }
            if self.name(j) || self.is_word(j, "this") {
                if is_constructor && had_prop_mod && self.name(j) {
                    props.push(self.text(j));
                }
                j += 1;
            } else if self.punct(j, "{") || self.punct(j, "[") {
                match self.pair(j) {
                    Some(end) if end < close => j = end + 1,
                    _ => return None,
                }
            } else {
                return None;
            }
            if self.punct(j, "?")
                && (self.punct(j + 1, ":")
                    || self.punct(j + 1, ",")
                    || self.punct(j + 1, ")")
                    || self.punct(j + 1, "="))
            {
                erase.push((j, j));
                j += 1;
            }
            if self.punct(j, ":") {
                match self.ty(j + 1, 0) {
                    Some(end) if end <= close => {
                        erase.push((j, end - 1));
                        j = end;
                    }
                    _ => return None,
                }
            }
            if self.punct(j, "=") {
                j += 1;
                while j < close && !self.punct(j, ",") {
                    j = match self.kind(j) {
                        Some(Kind::Punct) if matches!(self.text(j), "(" | "[" | "{") => {
                            match self.pair(j) {
                                Some(end) if end < close => end + 1,
                                _ => return None,
                            }
                        }
                        _ => j + 1,
                    };
                }
            }
            if j == close {
                break;
            }
            if !self.punct(j, ",") {
                return None;
            }
            j += 1;
        }
        for (first, last) in erase {
            self.erase(first, last);
        }
        Some(props)
    }

    /// A `<` at `k`: type arguments or parameters right before a call's or a function's `(`.
    fn angle(&mut self, k: usize, last: Option<usize>) {
        let callee = last.is_some_and(|l| self.name(l));
        if callee {
            let end = self.ty_args(k, 0).or_else(|| self.ty_params(k, 0));
            if let Some(end) = end
                && self.punct(end, "(")
                && !self.nl(end)
            {
                self.erase(k, end - 1);
            }
        } else if !last.is_some_and(|l| self.expr_end(l))
            && let Some(end) = self.ty_params(k, 0)
            && self.punct(end, "(")
            && let Some(close) = self.pair(end)
            && (self.punct(close + 1, "=>") || self.punct(close + 1, ":"))
        {
            // A generic arrow function: `<T>(x: T) => x`.
            self.erase(k, end - 1);
        }
    }

    /// A postfix non-null `!` at `k`: `x!.y`, `f()!`, `a[0]!`.
    fn non_null(&mut self, k: usize, last: Option<usize>) {
        let Some(l) = last else {
            return;
        };
        if self.nl(k) {
            return;
        }
        let operand = match self.kind(l) {
            Some(Kind::Ident) => self.name(l) || self.is_word(l, "this"),
            Some(Kind::Punct) if self.text(l) == "]" => true,
            // `if (a) !b` negates: the `)` closes a statement's head, not an expression.
            Some(Kind::Punct) if self.text(l) == ")" => !self.pair(l).is_some_and(|open| {
                open > 0
                    && matches!(
                        self.word(open - 1),
                        Some("if" | "while" | "for" | "with" | "switch")
                    )
            }),
            _ => false,
        };
        if !operand {
            return;
        }
        let next = k + 1;
        let follows = self.end(next)
            || self.nl(next)
            || self.is_word(next, "as")
            || (self.kind(next) == Some(Kind::Punct)
                && matches!(
                    self.text(next),
                    "." | "?." | "[" | "(" | ";" | "," | ")" | "]" | "}" | ":"
                ));
        if follows {
            self.erase(k, k);
        }
    }
}
