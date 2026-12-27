# toshicloud/ts-strip

Zero-dependency, line-preserving TypeScript type stripper in Rust.

`toshi-ts-strip` removes TypeScript type syntax from source text so it can run on a JavaScript-only
engine. Every erased byte becomes an ASCII space and every line break stays exactly where it was, so
line numbers—and, for pure type erasure, byte lengths and columns—in the output match the input.
Plain JavaScript comes out byte for byte unchanged.

## Design goals

- **Zero dependencies.** `std` only; no external crates in `[dependencies]` or `[dev-dependencies]`.
- **Line-preserving erasure.** Line numbers are stable end to end, so error locations reported against
  the stripped output point at the original source.
- **JavaScript-aware lexing.** Strings, template literals (including expressions inside `${ ... }`),
  comments, and regular expressions (told apart from division by the preceding token) are understood,
  and type syntax inside them is never touched.
- **Conservative.** Only recognized TypeScript type syntax is erased; anything ambiguous is left as
  written.
- **Unsafe-free.** The crate is `#![forbid(unsafe_code)]`.

## Supported TypeScript syntax

- `type Name<...> = Type;`, `interface Name<...> extends ... { ... }` and `declare ...` statements
- Binding annotations: `const x: T = ...`, `let x!: T;`, `const [a, b]: [A, B] = ...`, `const { a }: { a: A } = ...`
- Parameter annotations and optional marks: `(a: T, b?: U = 1)`, plus return types (`): R {`, `): R =>`)
  on functions, methods, and arrow functions, and `catch (e: unknown)` bindings
- Type-only imports and exports (`import type ...`, `export type ...`) and `export` / `abstract` modifiers
- Class type parameters, `extends`/`implements` type arguments, and generic call type arguments
  (`new Map<K, V>()`, `f<T>(x)`)
- `as Type`, `as const`, `satisfies Type`, and postfix non-null `!` (`x!.y`, `f()!`)
- `enum` declarations (string and numeric, with auto-increment) and constructor parameter properties,
  desugared into equivalent JavaScript while keeping line numbers intact

## Usage

```rust
use toshi_ts_strip::strip_types;

let source = "const n: number = 1;\nfunction id<T>(x: T): T { return x; }";
let js = strip_types(source);

assert_eq!(js.len(), source.len());
assert_eq!(js.lines().count(), source.lines().count());
assert_eq!(js, "const n         = 1;\nfunction id   (x   )    { return x; }");
```

## Development

```sh
cargo test --workspace --all-targets
cargo test --workspace --doc
cargo clippy --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo fmt --all -- --check
cargo tree -p toshi-ts-strip --depth 1
```

## License

Licensed under either of Apache License, Version 2.0 or MIT license at your option.
