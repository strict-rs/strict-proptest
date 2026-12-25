// Copyright 2018 The proptest developers
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

extern crate compiletest_rs as ct;

use serde_json::Value;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

struct CargoArtifacts {
    layout: CargoLayout,
    dependency_dirs: Vec<PathBuf>,
    current_fingerprint: CargoFingerprint,
}

#[derive(Debug, PartialEq, Eq)]
enum CargoLayout {
    Shared(PathBuf),
    Isolated(PathBuf),
}

impl CargoLayout {
    fn from_executable(exe: &Path) -> Option<Self> {
        let output = exe.parent()?;
        if output.file_name()? == "deps" {
            return Some(Self::Shared(output.parent()?.to_owned()));
        }
        let unit = output.parent()?;
        let package = unit.parent()?;
        let build = package.parent()?;
        let hash =
            artifact_hash(exe, "compiletest-", env::consts::EXE_EXTENSION)?;
        (output.file_name()? == "out"
            && unit.file_name()? == hash
            && package.file_name()? == env!("CARGO_PKG_NAME")
            && build.file_name()? == "build")
            .then(|| Self::Isolated(build.to_owned()))
    }

    fn fingerprint(&self, package: &str, hash: &str, target: &str) -> PathBuf {
        match self {
            Self::Shared(profile) => profile
                .join(".fingerprint")
                .join(format!("{package}-{hash}")),
            Self::Isolated(build) => {
                build.join(package).join(hash).join("fingerprint")
            }
        }
        .join(target)
    }

    fn dependency_dirs(&self) -> Vec<PathBuf> {
        let build = match self {
            Self::Shared(profile) => return vec![profile.join("deps")],
            Self::Isolated(build) => build,
        };
        let mut dirs = Vec::new();
        for package in entries(build).filter(|path| path.is_dir()) {
            dirs.extend(
                entries(&package)
                    .map(|unit| unit.join("out"))
                    .filter(|out| out.is_dir()),
            );
        }
        dirs.sort();
        dirs
    }
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()))
        .map(|entry| entry.expect("Cargo build artifact").path())
}

#[derive(Debug, PartialEq, Eq)]
struct CargoFingerprint {
    rustc: u64,
    config: u64,
    features: BTreeSet<String>,
    dependencies: Vec<(u64, String, bool, u64)>,
}

impl CargoFingerprint {
    fn parse(json: &str) -> Self {
        let json = serde_json::from_str(json).expect("Cargo fingerprint JSON");
        Self {
            rustc: json_u64(&json, "rustc"),
            config: json_u64(&json, "config"),
            features: parse_feature_set(json_str(&json, "features")),
            dependencies: serde_json::from_value(json["deps"].clone())
                .expect("Cargo fingerprint dependencies"),
        }
    }

    fn dependency_fingerprint(&self, library: &str) -> Option<String> {
        self.dependencies
            .iter()
            .find_map(|(_, name, _, fingerprint)| {
                // Cargo writes the dependency fingerprint as little-endian hex.
                (name == library)
                    .then(|| format!("{:016x}", fingerprint.swap_bytes()))
            })
    }

    fn matches_current_build(
        &self,
        current: &Self,
        required_features: &[&str],
    ) -> bool {
        self.rustc == current.rustc
            && self.config == current.config
            && required_features
                .iter()
                .all(|feature| self.features.contains(*feature))
    }
}

impl CargoArtifacts {
    fn current() -> Self {
        let current_exe = env::current_exe().expect("current test binary path");
        let layout = CargoLayout::from_executable(&current_exe)
            .expect("shared or isolated Cargo test output");

        let exe_hash = artifact_hash(
            &current_exe,
            "compiletest-",
            env::consts::EXE_EXTENSION,
        )
        .expect("compiletest artifact hash");
        let test_fingerprint = layout.fingerprint(
            env!("CARGO_PKG_NAME"),
            exe_hash,
            "test-integration-test-compiletest.json",
        );
        let test_fingerprint = fs::read_to_string(&test_fingerprint)
            .expect("compiletest fingerprint");

        Self {
            dependency_dirs: layout.dependency_dirs(),
            layout,
            current_fingerprint: CargoFingerprint::parse(&test_fingerprint),
        }
    }

    fn extern_arg(
        &self,
        package: &str,
        lib_name: &str,
        file_prefix: &str,
        extension: &str,
        required_features: &[&str],
    ) -> String {
        let path = self.resolve_artifact(
            package,
            lib_name,
            file_prefix,
            extension,
            required_features,
        );
        let mut flags = format!("--extern {}={}", lib_name, path_to_str(&path));
        // With split metadata, the rlib contains only a metadata stub.
        let metadata = path.with_extension("rmeta");
        if extension == "rlib" && metadata.is_file() {
            flags.push_str(&format!(
                " --extern {lib_name}={}",
                path_to_str(&metadata)
            ));
        }
        flags
    }

    fn resolve_artifact(
        &self,
        package: &str,
        lib_name: &str,
        file_prefix: &str,
        extension: &str,
        required_features: &[&str],
    ) -> PathBuf {
        let expected = self
            .current_fingerprint
            .dependency_fingerprint(lib_name)
            .unwrap_or_else(|| panic!("no direct dependency named {lib_name}"));
        self.dependency_dirs
            .iter()
            .flat_map(|dir| entries(dir))
            .find_map(|artifact| {
                let hash = artifact_hash(&artifact, file_prefix, extension)?;
                let unit = self.layout.fingerprint(
                    package,
                    hash,
                    &format!("lib-{lib_name}"),
                );
                if fs::read_to_string(&unit).ok()? != expected {
                    return None;
                }
                let fingerprint =
                    fs::read_to_string(unit.with_extension("json")).ok()?;
                self.matches_current_build(&fingerprint, required_features)
                    .then_some(artifact)
            })
            .unwrap_or_else(|| panic!("no artifact found for {}", lib_name))
    }

    fn matches_current_build(
        &self,
        fingerprint: &str,
        required_features: &[&str],
    ) -> bool {
        CargoFingerprint::parse(fingerprint)
            .matches_current_build(&self.current_fingerprint, required_features)
    }
}

fn artifact_hash<'a>(
    artifact: &'a Path,
    prefix: &str,
    extension: &str,
) -> Option<&'a str> {
    let file_name = artifact.file_name()?.to_str()?;
    let file_name = file_name.strip_prefix(prefix)?;
    if extension.is_empty() {
        return Some(file_name);
    }
    file_name.strip_suffix(&format!(".{}", extension))
}

fn json_u64(json: &Value, field: &str) -> u64 {
    json.get(field).and_then(Value::as_u64).unwrap_or_else(|| {
        panic!("missing numeric `{}` in Cargo fingerprint", field)
    })
}

fn json_str<'a>(json: &'a Value, field: &str) -> &'a str {
    json.get(field).and_then(Value::as_str).unwrap_or_else(|| {
        panic!("missing string `{}` in Cargo fingerprint", field)
    })
}

fn parse_feature_set(features: &str) -> BTreeSet<String> {
    serde_json::from_str::<Vec<String>>(features)
        .expect("Cargo fingerprint feature list")
        .into_iter()
        .collect()
}

fn path_to_str(path: &Path) -> &str {
    let path = path.to_str().expect("artifact path is valid UTF-8");
    assert!(
        !path.contains(char::is_whitespace),
        "compiletest cannot split paths with whitespace: {}",
        path
    );
    path
}

fn rustc_flags() -> String {
    let cargo = CargoArtifacts::current();
    let proptest = cargo.extern_arg(
        "proptest",
        "proptest",
        "libproptest-",
        "rlib",
        &["bit-set", "default", "fork", "std", "timeout"],
    );
    let proptest_derive = cargo.extern_arg(
        "proptest-derive",
        "proptest_derive",
        &format!("{}proptest_derive-", env::consts::DLL_PREFIX),
        env::consts::DLL_EXTENSION,
        &[],
    );

    let search = cargo
        .dependency_dirs
        .iter()
        .map(|dir| format!("-L dependency={}", path_to_str(dir)))
        .collect::<Vec<_>>()
        .join(" ");
    format!("{search} {proptest} {proptest_derive} --edition=2024")
}

fn run_mode(src: &'static str, mode: &'static str) {
    let mut config = ct::Config {
        mode: mode.parse().expect("invalid mode"),
        rustc_path: env::var_os("RUSTC")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("rustc")),
        target_rustcflags: Some(rustc_flags()),
        src_base: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join(src),
        ..ct::Config::default()
    };
    if let Ok(name) = env::var("TESTNAME") {
        config.filters = vec![name];
    }

    ct::run_tests(&config);
}

#[test]
fn compile_test() {
    run_mode("compile-fail", "compile-fail");
}

#[test]
fn fingerprint_parsing_uses_typed_fields() {
    let fingerprint = CargoFingerprint::parse(
        r#"{"rustc":17,"config":23,"features":"[\"default\", \"std\"]","deps":[[7,"proptest",false,258]]}"#,
    );

    assert_eq!(17, fingerprint.rustc);
    assert_eq!(23, fingerprint.config);
    assert!(fingerprint.features.contains("default"));
    assert!(fingerprint.features.contains("std"));
    assert_eq!(
        fingerprint.dependency_fingerprint("proptest").as_deref(),
        Some("0201000000000000")
    );
    assert_eq!(fingerprint.dependency_fingerprint("proptest_derive"), None);
}

#[test]
fn fingerprint_feature_matching_uses_exact_tokens() {
    let current = CargoFingerprint::parse(
        r#"{"rustc":1,"config":2,"features":"[]","deps":[]}"#,
    );
    let candidate = CargoFingerprint::parse(
        r#"{"rustc":1,"config":2,"features":"[\"default-code-coverage\", \"std\"]","deps":[]}"#,
    );

    assert!(candidate.matches_current_build(&current, &["std"]));
    assert!(!candidate.matches_current_build(&current, &["default"]));
}

#[test]
fn executable_selects_its_own_cargo_layout() {
    let binary = format!("compiletest-123{}", env::consts::EXE_SUFFIX);
    let profile = Path::new("target/custom");
    let build = profile.join("build");
    let unit = build.join(env!("CARGO_PKG_NAME")).join("123");
    for (dir, expected) in [
        (
            profile.join("deps"),
            profile.join(".fingerprint/proptest-abc/lib-proptest"),
        ),
        (
            unit.join("out"),
            build.join("proptest/abc/fingerprint/lib-proptest"),
        ),
    ] {
        let layout = CargoLayout::from_executable(&dir.join(&binary)).unwrap();
        assert_eq!(
            layout.fingerprint("proptest", "abc", "lib-proptest"),
            expected
        );
    }
    let stale = unit
        .join("out")
        .join(format!("compiletest-456{}", env::consts::EXE_SUFFIX));
    assert_eq!(CargoLayout::from_executable(&stale), None);
}
