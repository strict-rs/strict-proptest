# The `proptest-derive` crate

The `proptest-derive` crate provides a procedural macro,
`#[derive(Arbitrary)]`, which can be used to automatically generate simple
`Arbitrary` implementations for user-defined types, allowing them to be used
with `any()` and embedded in other `#[derive(Arbitrary)]` types without fuss.

Read about the [`proptest` crate](../proptest/index.md) before starting the [derive tutorial](getting-started.md).

The derive API is experimental. Use the same `cargo-strict` release family for both dependencies.
