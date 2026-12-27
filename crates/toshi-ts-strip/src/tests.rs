use super::*;

/// Byte offsets of every line break in `text`.
fn line_breaks(text: &str) -> Vec<usize> {
    text.bytes()
        .enumerate()
        .filter(|(_, byte)| *byte == b'\n')
        .map(|(at, _)| at)
        .collect()
}

/// Strips `src`, checks the output keeps its length and every line break, and returns it.
fn strip(src: &str) -> String {
    let out = strip_types(src);
    assert_eq!(out.len(), src.len(), "length changed: {src:?} -> {out:?}");
    assert_eq!(
        line_breaks(&out),
        line_breaks(src),
        "line breaks moved: {src:?} -> {out:?}"
    );
    assert_eq!(out.lines().count(), src.lines().count());
    out
}

/// Strips `src` where desugaring may change byte length, and checks the line count is unchanged.
fn strip_lines(src: &str) -> String {
    let out = strip_types(src);
    assert_eq!(
        out.matches('\n').count(),
        src.matches('\n').count(),
        "line break count changed: {src:?} -> {out:?}"
    );
    assert_eq!(out.lines().count(), src.lines().count());
    out
}

/// `text` with each run of whitespace made one space.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn stripped(src: &str) -> String {
    squash(&strip(src))
}

fn unchanged(src: &str) {
    assert_eq!(strip(src), src, "plain JavaScript changed");
}

#[test]
fn keeps_strings_comments_and_regexes() {
    assert_eq!(
        stripped(r#"const x: string = "a: number";"#),
        r#"const x = "a: number";"#
    );
    assert_eq!(
        stripped("const y: number = 'b as c' + 1;"),
        "const y = 'b as c' + 1;"
    );
    unchanged("const re = /foo: string/g; const m = 'x'.match(/a<b>(c)/);");
    unchanged("let q = a / b / c; // x: string as any\n/* y!: T */ q = q as_if;");
    unchanged(r#"const s = "it's \"quoted\": yes" + 'and \'this\'';"#);
    unchanged("if (ok) /[/]x: y/.test(s);");
}

#[test]
fn strips_inside_template_substitutions_only() {
    assert_eq!(
        stripped("const t = `val=${(x as string)}`;"),
        "const t = `val=${(x )}`;"
    );
    unchanged("const t = `a: ${b ? c : d} as ${e} x!.y <T>(z)`;");
    assert_eq!(
        stripped("const t = `outer ${`inner ${y!.z} done`} as text`;"),
        "const t = `outer ${`inner ${y .z} done`} as text`;"
    );
}

#[test]
fn strips_variable_annotations() {
    assert_eq!(stripped("let xs: Array<ReadResult> = [];"), "let xs = [];");
    assert_eq!(
        stripped("const [a, b]: [string, number] = pair;"),
        "const [a, b] = pair;"
    );
    assert_eq!(
        stripped("const { path }: { path: string } = obj;"),
        "const { path } = obj;"
    );
    assert_eq!(
        stripped("let a: number = 1, b: string[] = [], c;"),
        "let a = 1, b = [], c;"
    );
    assert_eq!(stripped("let n!: number;"), "let n ;");
    assert_eq!(
        stripped("for (const x: string of xs) {}"),
        "for (const x of xs) {}"
    );
    assert_eq!(
        stripped("const m: Map<string, Array<Array<number>>> = new Map();"),
        "const m = new Map();"
    );
}

#[test]
fn strips_function_and_arrow_signatures() {
    assert_eq!(
        stripped("function f(a: string, b?: number = 1): Promise<string> { return g(a, b); }"),
        "function f(a , b = 1) { return g(a, b); }"
    );
    assert_eq!(
        stripped("const go = async (f: string): Promise<void> => { await f; };"),
        "const go = async (f ) => { await f; };"
    );
    assert_eq!(
        stripped("const h = (x: { a: number }, y: string[]) => x.a + y.length;"),
        "const h = (x , y ) => x.a + y.length;"
    );
    assert_eq!(
        stripped("const k = ({ path }: { path: string }, ...rest: unknown[]): number => 1;"),
        "const k = ({ path } , ...rest ) => 1;"
    );
    assert_eq!(
        stripped("function id<T extends object = {}>(x: T): T { return x; }"),
        "function id (x ) { return x; }"
    );
    assert_eq!(
        stripped("try { run(); } catch (e: unknown) { log(e); }"),
        "try { run(); } catch (e ) { log(e); }"
    );
    assert_eq!(
        stripped("const o = { get n(): number { return 1; }, f(a: string): void {} };"),
        "const o = { get n() { return 1; }, f(a ) {} };"
    );
    assert_eq!(
        stripped("const isS = (v: unknown): v is string => typeof v === 'string';"),
        "const isS = (v ) => typeof v === 'string';"
    );
}

#[test]
fn strips_the_compound_example() {
    let src = "const res: Array<{ path: string; ok: boolean }> = await Promise.all(files.map(async (f: string): Promise<string> => (await tools.read({ path: f }) as any).text));";
    assert_eq!(
        stripped(src),
        "const res = await Promise.all(files.map(async (f ) => (await tools.read({ path: f }) ).text));"
    );
}

#[test]
fn strips_type_and_interface_statements() {
    let src = "interface Item { id: string; count?: number; }\ntype MapT = Record<string, Item>;\nconst m = {};";
    assert_eq!(strip(src).trim_start(), "\nconst m = {};".trim_start());
    let multi = "type U =\n  | { kind: 'a'; n: number }\n  | { kind: 'b' };\nconst u = 1;\ninterface Big<T> extends Base<T>, Other {\n  a: T;\n  b: {\n    c: string;\n  };\n}\nlog(u);";
    let out = strip(multi);
    assert_eq!(squash(&out), "const u = 1; log(u);");
    assert_eq!(out.lines().count(), multi.lines().count());
    assert_eq!(
        stripped(
            "declare function f(a: string): Promise<string>;\ndeclare const g: number\nf(\"x\");"
        ),
        "f(\"x\");"
    );
    assert_eq!(
        stripped("type Pair<A, B = A> = [A, B]\nlet p = 1;"),
        "let p = 1;"
    );
}

#[test]
fn strips_generic_call_arguments() {
    assert_eq!(
        stripped("const m = new Map<string, number>();"),
        "const m = new Map ();"
    );
    assert_eq!(
        stripped("const all = await Promise.all<string>(items);"),
        "const all = await Promise.all (items);"
    );
    assert_eq!(stripped("foo<Bar>(1);"), "foo (1);");
    assert_eq!(
        stripped("const id = <T,>(x: T): T => x;"),
        "const id = (x ) => x;"
    );
}

#[test]
fn strips_assertions_and_non_null() {
    assert_eq!(stripped("const c = [1, 2] as const;"), "const c = [1, 2] ;");
    assert_eq!(stripped("const v = x as unknown as Foo;"), "const v = x ;");
    assert_eq!(
        stripped("const r = x satisfies Record<string, number>;"),
        "const r = x ;"
    );
    assert_eq!(
        stripped("const n = (y as number) + 1;"),
        "const n = (y ) + 1;"
    );
    assert_eq!(stripped("f(a as string, b as T[]);"), "f(a , b );");
    assert_eq!(stripped("const b = foo!.bar;"), "const b = foo .bar;");
    assert_eq!(
        stripped("g()!.h; arr[0]!; m.get(k)!(1);"),
        "g() .h; arr[0] ; m.get(k) (1);"
    );
    assert_eq!(stripped("const z = a!\nlog(z);"), "const z = a log(z);");
}

#[test]
fn leaves_plain_javascript_alone() {
    unchanged(
        "const v = cond ? a : b; const obj = { x: 1, y: \"k: v\" }; const cmp = a < b && c > d; const neq = a !== b;",
    );
    unchanged("const t = c ? (a) : b; const u = c ? f(a) : g(b); const w = c ? (x) : (y) => y;");
    unchanged("switch (k) { case 1: x = 2; break; case (y): { z(); } default: w(); }");
    unchanged("if (!flag) { x = !y; } if (a != b && !(c)) {} while (n) !done && step();");
    unchanged("for (let i = 0; i < n; i++) { if (i > (m)) {} } const sh = a >> 2 >= b >>> 1;");
    unchanged(
        "const type = 1; obj.type = 2; const o = { type: 'x', as: 3, interface: 4 }; const as = o.as;",
    );
    unchanged(
        "label: for (const k of ks) { continue label; } const f = function (a, b = 2) { return a; };",
    );
    unchanged("const big = 1e+5 - 0x1E + .5; const opt = a?.b ?? c?.[0]; const q = a ?.5 : 1;");
    unchanged("x = y\n!z && go();\nconst arrow = async x => x * 2;");
}

#[test]
fn keeps_keywords_used_as_keys_and_members() {
    unchanged(r#"const s = { const: "a", title: "b" };"#);
    unchanged(r#"const s = { let: 1, b: 2, c: "z" };"#);
    unchanged("const s = { const: [1], b: 2 };");
    unchanged("const s = { var: {}, b: 2 };");
    unchanged("const s = { const, let: 2 };");
    unchanged("const s = { const() { return 1; }, b: 2 };");
    unchanged(r#"const s = { type: "string", enum: ["a", "b"], interface: "x", declare: false };"#);
    unchanged(
        r#"const s = { abstract: 1, namespace: "n", implements: [], as: "bar", satisfies: true };"#,
    );
    unchanged(
        "const s = { set as(v) {}, get satisfies() { return 1; } }; class C { static as(x) {} }",
    );
    unchanged(
        r#"const s = { a: o?.var, b: "z", c: o.type, d: o.as, e: o.satisfies, f: o.declare };"#,
    );
    assert_eq!(
        strip("obj.const = 1; const x: string = obj.let;"),
        "obj.const = 1; const x         = obj.let;"
    );
    assert_eq!(
        strip("{ const x: number = 1; }"),
        "{ const x         = 1; }"
    );
    assert_eq!(
        stripped("const s = { set as(v: string): void {} };"),
        "const s = { set as(v ) {} };"
    );
}

#[test]
fn keeps_line_numbers_across_multi_line_types() {
    let src = "const cfg: {\n  a: number;\n  b: string;\n} = { a: 1, b: 'x' };\nfunction f(\n  a: string,\n  b: Array<\n    number\n  >,\n): void {\n  throw new Error('line 11');\n}\n";
    let out = strip(src);
    assert_eq!(
        out.lines().nth(10).map(str::trim),
        Some("throw new Error('line 11');")
    );
    assert_eq!(
        squash(&out),
        "const cfg = { a: 1, b: 'x' }; function f( a , b , ) { throw new Error('line 11'); }"
    );
}

#[test]
fn survives_unbalanced_and_deep_input() {
    unchanged("const a = (;");
    unchanged("const s = 'unterminated\nconst t = `also");
    let deep = format!(
        "let d: {}number{} = 1;",
        "Array<".repeat(200),
        ">".repeat(200)
    );
    assert_eq!(strip(&deep), deep);
    let ok = format!("let d: {}number{} = 1;", "Array<".repeat(8), ">".repeat(8));
    assert_eq!(stripped(&ok), "let d = 1;");
    assert_eq!(stripped("const é: string = 'ü';"), "const é = 'ü';");
}

#[test]
fn strips_import_type_and_export_modifiers() {
    assert_eq!(
        stripped("import type { Foo, Bar } from './types';\nconst x = 1;"),
        "const x = 1;"
    );
    assert_eq!(
        stripped("import type Foo from './foo'\nimport type * as Ns from './ns';\nreturn 2;"),
        "return 2;"
    );
    assert_eq!(
        stripped(
            "export interface Item { id: string; }\nexport type Id = string;\nexport const n: number = 1;"
        ),
        "const n = 1;"
    );
    assert_eq!(
        stripped(
            "export function helper(a: string): number { return a.length; }\nexport async function run(): Promise<void> {}"
        ),
        "function helper(a ) { return a.length; } async function run() {}"
    );
    assert_eq!(
        stripped("export default function main(x: number): number { return x; }"),
        "function main(x ) { return x; }"
    );
    assert_eq!(
        stripped(
            "export type { Foo, Bar } from './types';\nexport type * from './more';\nconst ok = true;"
        ),
        "const ok = true;"
    );
    unchanged("const o = { export: 1, import: 2 }; o.export = o.import;");
}

#[test]
fn strips_generics_in_classes_functions_and_calls() {
    assert_eq!(
        stripped(
            "class E<T extends object = {}> extends Base<T> implements Iterable<T> { m<U>(a: U): U { return a; } }"
        ),
        "class E extends Base { m (a ) { return a; } }"
    );
    assert_eq!(
        stripped("function wrap<T, U extends T>(pair: [T, U]): [T, U] { return pair; }"),
        "function wrap (pair ) { return pair; }"
    );
    assert_eq!(
        stripped("const m: Map<string, Array<Record<string, number>>> = new Map();"),
        "const m = new Map();"
    );
    assert_eq!(
        stripped("const ctor = class<T> { get(x: T): T { return x; } };"),
        "const ctor = class { get(x ) { return x; } };"
    );
    assert_eq!(
        stripped("const pick = <T extends { id: number },>(xs: T[]): T => xs[0]!;"),
        "const pick = (xs ) => xs[0] ;"
    );
}

#[test]
fn strips_type_only_imports_exports_and_declarations() {
    assert_eq!(
        stripped(
            "export type * from './more';\nimport type Foo from './foo';\nexport const ok = true;"
        ),
        "const ok = true;"
    );
    assert_eq!(
        stripped("declare module 'x' { export const a: number; }\nconst after = 1;"),
        "const after = 1;"
    );
    assert_eq!(
        stripped("declare namespace N { const x: number; }\nconst after = 1;"),
        "const after = 1;"
    );
    assert_eq!(
        stripped("abstract class Shape {\n  area(): number { return 0; }\n}"),
        "class Shape { area() { return 0; } }"
    );
    assert_eq!(stripped("export default class Main {}"), "class Main {}");
    assert_eq!(stripped("export abstract class Base {}"), "class Base {}");
    assert_eq!(
        stripped("export type { Foo, Bar } from './types';\nconst ok = true;"),
        "const ok = true;"
    );
}

#[test]
fn desugars_enums_while_preserving_lines() {
    // In-place desugaring keeps the exact byte length and line breaks.
    assert_eq!(
        strip("enum Color { Red = 1, Green = 2 }"),
        "let  Color={ Red : 1, Green : 2 }"
    );
    assert_eq!(
        strip("const enum E { A = 'a', B = 'b' }"),
        "const      E={ A : 'a', B : 'b' }"
    );
    assert_eq!(
        strip("enum E {\n  A,\n  B,\n}\nconst e = E.A;"),
        "let  E={\nA:0,\nB:1,\n}\nconst e = E.A;"
    );
    // Fallback desugaring may change byte length but must keep every line break.
    let wide = "enum Color { Red, Green, Blue }\nconst c = Color.Green;";
    assert_eq!(
        strip_lines(wide),
        "let Color = { Red: 0, Green: 1, Blue: 2 };\nconst c = Color.Green;"
    );
    // Plenty of indentation lets the in-place rewrite fit without changing length.
    assert_eq!(
        strip("enum Big {\n    A,\n    B,\n}\nlog(Big.B);"),
        "let  Big={\n  A:0,\n  B:1,\n}\nlog(Big.B);"
    );
    // A tight multi-line enum still uses the fallback and keeps every line break.
    let tight = "enum Tiny {\nA,\nB\n}\nlog(Tiny.A);";
    let out = strip_lines(tight);
    assert!(out.starts_with("let Tiny = {"));
    assert!(out.contains("A: 0"));
    assert!(out.contains("B: 1"));
    assert_eq!(out.lines().last(), Some("log(Tiny.A);"));
    assert_eq!(out.lines().count(), tight.lines().count());
    unchanged("const o = { enum: 1, const: 2 }; o.enum = 3;");
}

#[test]
fn desugars_constructor_parameter_properties_while_preserving_lines() {
    assert_eq!(
        strip_lines(
            "class C { constructor(public x: number, private readonly y: string) { this.z = 1; } }"
        ),
        "class C { constructor(       x        ,                  y        ) { this.x = x; this.y = y; this.z = 1; } }"
    );
    assert_eq!(
        strip_lines("class D extends B { constructor(public x: number) { super(); } }"),
        "class D extends B { constructor(       x        ) { (super(), this.x = x, this); } }"
    );
    let multiline = "class C {\n  constructor(\n    public x: number,\n    private y: string,\n  ) {\n    this.z = 1;\n  }\n}";
    let out = strip_lines(multiline);
    assert_eq!(
        out,
        "class C {\n  constructor(\n           x        ,\n            y        ,\n  ) { this.x = x; this.y = y;\n    this.z = 1;\n  }\n}"
    );
    assert_eq!(out.lines().count(), multiline.lines().count());
    unchanged("class P { constructor(x, y) { this.x = x; this.y = y; } }");
}

#[test]
fn preserves_comments_strings_regexes_and_templates_around_types() {
    let src = "// const x: number = 1;\n/* interface I { a: string } */\nconst s: string = \"interface I {}\";\nconst t: string = `x: ${1 as number} y`;\nconst r = /type T = string;/g;\nconst d = 6 / 3;\n";
    let out = strip(src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "// const x: number = 1;");
    assert_eq!(lines[1], "/* interface I { a: string } */");
    assert_eq!(lines[2], "const s         = \"interface I {}\";");
    assert!(lines[3].starts_with("const t         = `x: ${1 "));
    assert!(!lines[3].contains("as number"));
    assert!(lines[3].ends_with("} y`;"));
    assert_eq!(lines[4], "const r = /type T = string;/g;");
    assert_eq!(lines[5], "const d = 6 / 3;");
    unchanged("const re = /as string/g; const q = (a as_if) / 2; // x!: T");
    assert_eq!(
        stripped(r#"const txt: string = "a: number as T satisfies U";"#),
        r#"const txt = "a: number as T satisfies U";"#
    );
}

#[test]
fn handles_non_ascii_utf8_source() {
    assert_eq!(
        strip("const café: Ω = 'naïve';"),
        "const café     = 'naïve';"
    );
    unchanged("const s = '日本語: string as T'; // 型: 注釈");
    let src = "const π: number = 3.14;\ntype Ω = string;\nconst emoji: string = '🚀 as const';\n";
    let out = strip(src);
    assert!(out.contains("const π"));
    assert!(out.contains("'🚀 as const'"));
    assert_eq!(
        out.lines().nth(2).map(str::trim),
        Some("const emoji         = '🚀 as const';")
    );
    assert_eq!(out.lines().nth(1).map(str::trim), Some(""));
}

#[test]
fn preserves_line_breaks_and_length_across_supported_syntax() {
    let corpus = [
        "",
        "const x = 1;",
        "const x: number = 1;\nconst y: string = 'a';",
        "interface A {\n  a: number;\n}\ntype B = A | null;\nconst b: B = { a: 1 };",
        "function f<T>(a: T, b?: number): T[] {\n  return [a];\n}",
        "const g = async (x: unknown): Promise<void> => {\n  await x;\n};",
        "import type { T } from './t';\nimport * as ns from './ns';\nconst n: ns.T = null as ns.T;",
        "class K<T> extends Base<T> implements I<T> {\n  m(a: T): void {}\n}",
        "const t = `line1 ${(a as string)}\nline2 ${b satisfies number}`;",
        "let a: number = 1,\n  b: string[] = [],\n  c: Record<string, number>;",
        "try { f(); } catch (e: unknown) {}\ndeclare const env: string;\nlog(env!);",
    ];
    for src in corpus {
        let out = strip(src);
        assert_eq!(out.len(), src.len(), "length changed for {src:?}");
        assert_eq!(out.lines().count(), src.lines().count());
    }
}

#[test]
fn preserves_crlf_line_endings() {
    let src = "const x: number = 1;\r\nconst y = 2;\r\n";
    let out = strip(src);
    assert_eq!(out.len(), src.len());
    assert_eq!(out, "const x         = 1;\r\nconst y = 2;\r\n");
    assert_eq!(out.matches("\r\n").count(), 2);
    assert_eq!(out.matches('\n').count(), 2);
}
