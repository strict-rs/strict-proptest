# Introduction

Proptest is a property testing framework (i.e., the QuickCheck family)
inspired by the [Hypothesis](https://hypothesis.works/) framework for
Python. It allows to test that certain properties of your code hold for
arbitrary inputs, and if a failure is found, automatically finds the
minimal test case to reproduce the problem. Unlike QuickCheck, generation
and shrinking is defined on a per-value basis instead of per-type, which
makes it more flexible and simplifies composition.

## Choose a package

Use `cargo-strict` for `proptest::strict`, typed property results, and the checked state-machine runner. The `cargo-upgrade` packages follow the upstream API. Keep the runner, derives, and strategies on the same source so their trait implementations apply to your types. See the [changelog](https://github.com/strict-rs/strict-proptest/blob/strict/proptest/CHANGELOG.md) for API changes.

## MSRV

The strict packages use Rust 2024 and require Rust `1.100` or newer. Native `unstable` and `f16` APIs require nightly. Enabling `alt-stable` selects the stable substitutes, including in an all-features build.

## What is property testing?

_Property testing_ is a system of testing code by checking that certain
properties of its output or behaviour are fulfilled for all inputs. These
inputs are generated automatically, and, critically, when a failing input
is found, the input is automatically reduced to a _minimal_ test case.

Property testing is best used to complement traditional unit testing (i.e.,
using specific inputs chosen by hand). Traditional tests can test specific
known edge cases, simple inputs, and inputs that were known in the past to
reveal bugs, whereas property tests will search for more complicated inputs
that cause problems.
