# proptest-derive-internal

The [`proptest-derive` macro](https://github.com/strict-rs/strict-proptest/blob/strict/book/src/proptest-derive/getting-started.md) selects this library by exact version on `cargo-strict`. It implements parsing, attribute interpretation, bound inference, and code generation for `#[derive(Arbitrary)]` so the pipeline can be tested as ordinary library code.

This crate has no stable API and is not meant to be depended on directly. Use
`proptest-derive` instead.
