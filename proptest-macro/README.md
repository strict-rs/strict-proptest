# proptest-macro

Procedural macros for the proptest crate.

Enable `attr-macro` on `proptest` from `cargo-strict` and import `proptest::property_test`. The [`#[property_test]` attribute](https://github.com/strict-rs/strict-proptest/blob/strict/book/src/proptest/strict.md#the-property_test-attribute) accepts a property that returns `Result<A, E>` or an alias. The generated wrapper preserves both successful evidence and typed failures.
