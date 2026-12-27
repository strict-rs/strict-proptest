# Reference documentation

From the strict checkout, generate the reference for the runtime, macros, and state-machine library.

```sh
cargo doc --workspace --all-features --no-deps
```

Open `target/doc/proptest/index.html` for the runtime or `target/doc/proptest/strict/index.html` for the [typed property runner](strict.md). The all-features build selects `alt-stable` for APIs with both stable and nightly implementations.
