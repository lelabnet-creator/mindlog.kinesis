//! Recorded build script outputs (dynamic evidence).
//!
//! Rule: cargo records what a build script prints under
//! `<target_directory>/<profile>/build/<package-name>/<hash>/run/stdout`,
//! for the `debug` and `release` profiles, one directory per fingerprint
//! hash. Every recorded line starting with `cargo:rustc-link` —
//! `rustc-link-lib`, `rustc-link-search`, `rustc-link-arg`, … — is proof that
//! the package links native code into the build, even when the directive is
//! emitted by a helper crate such as `pkg-config` rather than by the build
//! script's own source. A package that declares a build script but has no
//! recorded output in either profile means the graph was never built: the
//! check must tell the user to run `cargo build --workspace` first instead of
//! silently passing. Directories of packages no longer in the graph are
//! ignored: the check only reads the packages it is given.

use std::path::Path;

use anyhow::{Context, Result, bail};

/// Profiles whose recorded build outputs are inspected.
const PROFILES: [&str; 2] = ["debug", "release"];

/// Reads the recorded build outputs of every given package —
/// `(name, version)` pairs with a declared build script — and returns, in
/// input order, the deduplicated, sorted `cargo:rustc-link…` directives each
/// one emitted.
pub fn link_directives<'a>(
    target_directory: &Path,
    packages: &[(&'a str, &'a str)],
) -> Result<Vec<(&'a str, Vec<String>)>> {
    let mut results = Vec::new();
    for (name, version) in packages {
        results.push((*name, package_directives(target_directory, name, version)?));
    }
    Ok(results)
}

/// Collects the `cargo:rustc-link…` directives recorded for one package,
/// over every profile and every fingerprint hash. Fails when no recorded
/// output exists at all.
fn package_directives(target_directory: &Path, name: &str, version: &str) -> Result<Vec<String>> {
    let mut directives = Vec::new();
    let mut found_output = false;
    for profile in PROFILES {
        let package_build_dir = target_directory.join(profile).join("build").join(name);
        let entries = match std::fs::read_dir(&package_build_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // The profile was never built: try the next one.
                continue;
            }
            Err(error) => {
                return Err(error).with_context(|| {
                    format!(
                        "failed to list the recorded build outputs of {name} v{version} in `{}`",
                        package_build_dir.display()
                    )
                });
            }
        };
        for hash_dir in entries {
            let hash_dir = hash_dir?;
            let stdout = hash_dir.path().join("run").join("stdout");
            if !stdout.is_file() {
                continue;
            }
            found_output = true;
            let content = std::fs::read_to_string(&stdout).with_context(|| {
                format!(
                    "failed to read the recorded build output `{}` of {name} v{version}",
                    stdout.display()
                )
            })?;
            directives.extend(
                content
                    .lines()
                    .map(str::trim)
                    .filter(|line| line.starts_with("cargo:rustc-link"))
                    .map(str::to_owned),
            );
        }
    }
    if !found_output {
        bail!(
            "no recorded build output for {name} v{version}: nothing found under \
             `{target}/<profile>/build/{name}/<hash>/run/stdout` \
             (profiles: debug, release); run `cargo build --workspace` first",
            target = target_directory.display(),
        );
    }
    directives.sort();
    directives.dedup();
    Ok(directives)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purity::testutil::TempDir;

    /// Creates `<target>/<profile>/build/<package>/<hash>/run/stdout` with
    /// `content`.
    fn fake_output(target: &Path, profile: &str, package: &str, hash: &str, content: &str) {
        let run_dir = target
            .join(profile)
            .join("build")
            .join(package)
            .join(hash)
            .join("run");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(run_dir.join("stdout"), content).unwrap();
    }

    #[test]
    fn link_directive_is_evidence() {
        let temp = TempDir::new("directive").unwrap();
        fake_output(
            &temp.0,
            "debug",
            "mycrate",
            "0123456789abcdef",
            "cargo:rerun-if-changed=build.rs\ncargo:rustc-link-lib=static=z\n",
        );
        let results = link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].1,
            vec!["cargo:rustc-link-lib=static=z".to_owned()]
        );
    }

    #[test]
    fn rerun_if_changed_only_is_clean() {
        let temp = TempDir::new("inert").unwrap();
        fake_output(
            &temp.0,
            "debug",
            "mycrate",
            "0123456789abcdef",
            "cargo:rerun-if-changed=build.rs\n",
        );
        let results = link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap();
        assert!(results[0].1.is_empty());
    }

    #[test]
    fn release_outputs_are_read_too() {
        let temp = TempDir::new("release").unwrap();
        fake_output(
            &temp.0,
            "release",
            "mycrate",
            "0123456789abcdef",
            "cargo:rustc-link-search=native=/opt/lib\n",
        );
        let results = link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap();
        assert_eq!(
            results[0].1,
            vec!["cargo:rustc-link-search=native=/opt/lib".to_owned()]
        );
    }

    #[test]
    fn all_hash_directories_are_read() {
        let temp = TempDir::new("hashes").unwrap();
        fake_output(
            &temp.0,
            "debug",
            "mycrate",
            "0123456789abcdef",
            "cargo:rustc-link-lib=b\n",
        );
        fake_output(
            &temp.0,
            "debug",
            "mycrate",
            "fedcba9876543210",
            "cargo:rustc-link-lib=a\n",
        );
        let results = link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap();
        assert_eq!(
            results[0].1,
            vec![
                "cargo:rustc-link-lib=a".to_owned(),
                "cargo:rustc-link-lib=b".to_owned(),
            ]
        );
    }

    #[test]
    fn missing_output_is_an_error_telling_to_build() {
        let temp = TempDir::new("missing").unwrap();
        let error = format!(
            "{:?}",
            link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap_err()
        );
        assert!(
            error.contains("cargo build --workspace"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn directories_of_packages_not_in_the_graph_are_ignored() {
        let temp = TempDir::new("stale").unwrap();
        // A stale record (a package no longer in the graph) must not satisfy
        // the check for a graph package that has no recorded output.
        fake_output(
            &temp.0,
            "debug",
            "departed-crate",
            "0123456789abcdef",
            "cargo:rustc-link-lib=z\n",
        );
        let error = format!(
            "{:?}",
            link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap_err()
        );
        assert!(
            error.contains("no recorded build output for mycrate"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn duplicate_directives_are_deduplicated() {
        let temp = TempDir::new("dupes").unwrap();
        fake_output(
            &temp.0,
            "debug",
            "mycrate",
            "0123456789abcdef",
            "cargo:rustc-link-lib=z\n",
        );
        fake_output(
            &temp.0,
            "release",
            "mycrate",
            "0123456789abcdef",
            "cargo:rustc-link-lib=z\n",
        );
        let results = link_directives(&temp.0, &[("mycrate", "1.0.0")]).unwrap();
        assert_eq!(results[0].1, vec!["cargo:rustc-link-lib=z".to_owned()]);
    }
}
