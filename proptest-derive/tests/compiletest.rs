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
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

enum FingerprintFailure {
    Read(io::Error),
    Json(String, serde_json::Error),
    Fields(Value),
    Features(Value, serde_json::Error),
    Dependencies(Value, serde_json::Error),
}

impl fmt::Debug for FingerprintFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(source) => {
                write!(f, "cannot read fingerprint: {source}")
            }
            Self::Json(text, source) => {
                write!(f, "invalid fingerprint {text:?}: {source}")
            }
            Self::Fields(value) => {
                write!(f, "invalid fingerprint fields: {value}")
            }
            Self::Features(value, source) => {
                write!(f, "invalid features in {value}: {source}")
            }
            Self::Dependencies(value, source) => {
                write!(f, "invalid dependencies in {value}: {source}")
            }
        }
    }
}

enum SelectionFailure {
    Fingerprint(PathBuf, FingerprintFailure),
    MissingDependency(String),
    NoArtifact(String),
}

impl fmt::Debug for SelectionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fingerprint(path, source) => {
                write!(f, "{}: {source:?}", path.display())
            }
            Self::MissingDependency(name) => {
                write!(f, "no direct dependency named {name}")
            }
            Self::NoArtifact(name) => {
                write!(f, "no matching artifact for {name}")
            }
        }
    }
}

struct CargoArtifacts<'a> {
    layout: CargoLayout,
    dependency_dirs: Vec<PathBuf>,
    current_fingerprint: CargoFingerprint,
    failed_units: &'a mut Vec<SelectionFailure>,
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
    fn read(path: PathBuf) -> Result<Self, SelectionFailure> {
        read_fingerprint(&path)
            .and_then(|text| Self::parse(&text))
            .map_err(|source| SelectionFailure::Fingerprint(path, source))
    }

    fn parse(json: &str) -> Result<Self, FingerprintFailure> {
        let value: Value = serde_json::from_str(json)
            .map_err(|err| FingerprintFailure::Json(json.to_owned(), err))?;
        let (Some(rustc), Some(config), Some(features), Some(deps)) = (
            value.get("rustc").and_then(Value::as_u64),
            value.get("config").and_then(Value::as_u64),
            value.get("features").and_then(Value::as_str),
            value.get("deps"),
        ) else {
            return Err(FingerprintFailure::Fields(value));
        };
        let features = serde_json::from_str(features)
            .map_err(|err| FingerprintFailure::Features(value.clone(), err))?;
        let dependencies = serde_json::from_value(deps.clone())
            .map_err(|err| FingerprintFailure::Dependencies(value, err))?;
        Ok(Self {
            rustc,
            config,
            features,
            dependencies,
        })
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

fn read_fingerprint(path: &Path) -> Result<String, FingerprintFailure> {
    fs::read_to_string(path).map_err(FingerprintFailure::Read)
}

impl<'a> CargoArtifacts<'a> {
    fn current(
        failed_units: &'a mut Vec<SelectionFailure>,
    ) -> Result<Self, SelectionFailure> {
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
        Ok(Self {
            dependency_dirs: layout.dependency_dirs(),
            layout,
            current_fingerprint: CargoFingerprint::read(test_fingerprint)?,
            failed_units,
        })
    }

    fn extern_arg(
        &mut self,
        package: &str,
        lib_name: &str,
        file_prefix: &str,
        extension: &str,
        required_features: &[&str],
    ) -> Result<String, SelectionFailure> {
        let path = self.resolve_artifact(
            package,
            lib_name,
            file_prefix,
            extension,
            required_features,
        )?;
        let mut flags = format!("--extern {}={}", lib_name, path_to_str(&path));
        // With split metadata, the rlib contains only a metadata stub.
        let metadata = path.with_extension("rmeta");
        if extension == "rlib" && metadata.is_file() {
            flags.push_str(&format!(
                " --extern {lib_name}={}",
                path_to_str(&metadata)
            ));
        }
        Ok(flags)
    }

    fn resolve_artifact(
        &mut self,
        package: &str,
        lib_name: &str,
        file_prefix: &str,
        extension: &str,
        required_features: &[&str],
    ) -> Result<PathBuf, SelectionFailure> {
        let expected = self
            .current_fingerprint
            .dependency_fingerprint(lib_name)
            .ok_or_else(|| {
                SelectionFailure::MissingDependency(lib_name.to_owned())
            })?;
        for artifact in self.dependency_dirs.iter().flat_map(|dir| entries(dir))
        {
            let Some(hash) = artifact_hash(&artifact, file_prefix, extension)
            else {
                continue;
            };
            let unit = self.layout.fingerprint(
                package,
                hash,
                &format!("lib-{lib_name}"),
            );
            match read_fingerprint(&unit) {
                Ok(identity) if identity != expected => continue,
                Err(source) => {
                    self.failed_units
                        .push(SelectionFailure::Fingerprint(unit, source));
                    continue;
                }
                Ok(_) => {}
            }
            match CargoFingerprint::read(unit.with_extension("json")) {
                Ok(candidate)
                    if candidate.matches_current_build(
                        &self.current_fingerprint,
                        required_features,
                    ) =>
                {
                    return Ok(artifact);
                }
                Ok(_) => {}
                Err(source) => self.failed_units.push(source),
            }
        }
        Err(SelectionFailure::NoArtifact(lib_name.to_owned()))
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

fn path_to_str(path: &Path) -> &str {
    let path = path.to_str().expect("artifact path is valid UTF-8");
    assert!(
        !path.contains(char::is_whitespace),
        "compiletest cannot split paths with whitespace: {}",
        path
    );
    path
}

fn rustc_flags(
    failed_units: &mut Vec<SelectionFailure>,
) -> Result<String, SelectionFailure> {
    let mut cargo = CargoArtifacts::current(failed_units)?;
    let proptest = cargo.extern_arg(
        "proptest",
        "proptest",
        "libproptest-",
        "rlib",
        &["bit-set", "default", "fork", "std", "timeout"],
    )?;
    let proptest_derive = cargo.extern_arg(
        "proptest-derive",
        "proptest_derive",
        &format!("{}proptest_derive-", env::consts::DLL_PREFIX),
        env::consts::DLL_EXTENSION,
        &[],
    )?;

    let search = cargo
        .dependency_dirs
        .iter()
        .map(|dir| format!("-L dependency={}", path_to_str(dir)))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(format!(
        "{search} {proptest} {proptest_derive} --edition=2024"
    ))
}

fn run_mode(src: &'static str, mode: &'static str, flags: String) {
    let mut config = ct::Config {
        mode: mode.parse().expect("invalid mode"),
        rustc_path: env::var_os("RUSTC")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("rustc")),
        target_rustcflags: Some(flags),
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
fn compile_test() -> Result<(), (Vec<SelectionFailure>, SelectionFailure)> {
    let mut failed_units = Vec::new();
    let flags = match rustc_flags(&mut failed_units) {
        Ok(flags) => flags,
        Err(err) => return Err((failed_units, err)),
    };
    run_mode("compile-fail", "compile-fail", flags);
    Ok(())
}

#[test]
fn unreadable_and_invalid_fingerprints_keep_their_causes() {
    let missing = PathBuf::from("tests/compiletest.rs/no-fingerprint");
    assert!(matches!(CargoFingerprint::read(missing.clone()),
        Err(SelectionFailure::Fingerprint(path, FingerprintFailure::Read(source)))
            if path == missing && matches!(source.kind(), io::ErrorKind::NotADirectory | io::ErrorKind::NotFound)));
    assert!(matches!(CargoFingerprint::parse("{"),
        Err(FingerprintFailure::Json(text, err)) if text == "{" && err.is_eof()));
    assert!(matches!(CargoFingerprint::parse("{}"),
        Err(FingerprintFailure::Fields(value)) if value.is_object()));
    assert!(
        matches!(CargoFingerprint::parse(r#"{"rustc":1,"config":2,"features":"[","deps":[]}"#),
        Err(FingerprintFailure::Features(value, err)) if value.get("features").and_then(Value::as_str) == Some("[") && err.is_eof())
    );
    assert!(
        matches!(CargoFingerprint::parse(r#"{"rustc":1,"config":2,"features":"[]","deps":[0]}"#),
        Err(FingerprintFailure::Dependencies(value, err)) if value.get("deps").and_then(|deps| deps.get(0)).and_then(Value::as_u64) == Some(0) && err.is_data())
    );
}

#[test]
fn fingerprint_parsing_uses_typed_fields() -> Result<(), FingerprintFailure> {
    let fingerprint = CargoFingerprint::parse(
        r#"{"rustc":17,"config":23,"features":"[\"default\", \"std\"]","deps":[[7,"proptest",false,258]]}"#,
    )?;

    assert_eq!(17, fingerprint.rustc);
    assert_eq!(23, fingerprint.config);
    assert!(fingerprint.features.contains("default"));
    assert!(fingerprint.features.contains("std"));
    assert_eq!(
        fingerprint.dependency_fingerprint("proptest").as_deref(),
        Some("0201000000000000")
    );
    assert_eq!(fingerprint.dependency_fingerprint("proptest_derive"), None);
    Ok(())
}

#[test]
fn fingerprint_feature_matching_uses_exact_tokens()
-> Result<(), FingerprintFailure> {
    let current = CargoFingerprint::parse(
        r#"{"rustc":1,"config":2,"features":"[]","deps":[]}"#,
    )?;
    let candidate = CargoFingerprint::parse(
        r#"{"rustc":1,"config":2,"features":"[\"default-code-coverage\", \"std\"]","deps":[]}"#,
    )?;

    assert!(candidate.matches_current_build(&current, &["std"]));
    assert!(!candidate.matches_current_build(&current, &["default"]));
    Ok(())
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
