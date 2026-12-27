# Web Assembly support

As of 0.9.2, it is possible to compile proptest on `wasm` targets. Please note
that this is **highly experimental** and has not been subject to any
substantial amount of testing.

Enable `std` explicitly and leave the default features disabled. WebAssembly targets lack the process forking support selected by the defaults.

```sh
cargo add --dev --registry cargo-strict proptest --no-default-features --features std
```

A few APIs are unavailable on `wasm` targets (beyond those which are removed by
deselecting certain default features):

- The `Arbitrary` implementation for `std::env::VarError`.
