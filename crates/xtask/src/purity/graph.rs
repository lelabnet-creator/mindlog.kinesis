//! Discovery of the build graph.
//!
//! Rule: the purity check must look at exactly the packages cargo builds for
//! the HOST target — no more (not the whole registry cache) and no less (not
//! a hand-written list). The package set comes from
//! `cargo tree -e normal,build,dev` without any `--target` flag, and each
//! package's manifest path and the target directory come from
//! `cargo metadata`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;

/// The host build graph: the packages cargo builds, and where it records
/// their build script outputs and binaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// Deduplicated, sorted packages of the host build graph.
    pub packages: Vec<GraphPackage>,
    /// Cargo target directory, as reported by `cargo metadata`: recorded
    /// build script outputs live under `<target_directory>/<profile>/build/`,
    /// built binaries under `<target_directory>/<profile>/`.
    pub target_directory: PathBuf,
    /// Binary targets of the workspace packages, sorted.
    pub binaries: Vec<BinaryTarget>,
}

/// A binary target of a workspace package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BinaryTarget {
    /// Name of the package owning the binary.
    pub package: String,
    /// Version of the owning package.
    pub version: String,
    /// Name of the binary target: the artifact file name under
    /// `<target_directory>/debug` or `/release`.
    pub name: String,
}

/// A package of the host build graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GraphPackage {
    /// Crate name as declared in its manifest.
    pub name: String,
    /// Resolved version.
    pub version: String,
    /// Path of the package `Cargo.toml`, as reported by `cargo metadata`.
    pub manifest_path: PathBuf,
}

/// Builds the deduplicated, sorted host build graph.
///
/// The package set is the join of `cargo tree` lines (the authoritative host
/// graph) with `cargo metadata` (the manifest paths). Fails if a package seen
/// by `cargo tree` is missing from `cargo metadata`: the two cargo commands
/// must agree on what the graph contains.
pub fn build_graph(root: &Path) -> Result<Graph> {
    let mut tree_command = cargo_command();
    tree_command
        .arg("tree")
        .arg("--workspace")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("-e")
        .arg("normal,build,dev")
        .arg("--prefix")
        .arg("none")
        .arg("--format")
        .arg("{p}");
    let tree_output = run_cargo_capture(tree_command, "cargo tree (host build graph)")?;
    let tree_packages = parse_tree_packages(&tree_output)?;
    let MetadataOutput {
        target_directory,
        workspace_members,
        packages: metadata_packages,
    } = read_metadata(root)?;
    let members: BTreeSet<&str> = workspace_members.iter().map(String::as_str).collect();
    let manifests: BTreeMap<(String, String), PathBuf> = metadata_packages
        .iter()
        .map(|package| {
            (
                (package.name.clone(), package.version.clone()),
                package.manifest_path.clone(),
            )
        })
        .collect();

    let packages = tree_packages
        .into_iter()
        .map(|(name, version)| {
            let manifest_path = manifests
                .get(&(name.clone(), version.clone()))
                .ok_or_else(|| {
                    anyhow!(
                        "package `{name} {version}` from `cargo tree` was not found in \
                         `cargo metadata` output"
                    )
                })?
                .clone();
            Ok(GraphPackage {
                name,
                version,
                manifest_path,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let binaries: Vec<BinaryTarget> = metadata_packages
        .iter()
        .filter(|package| members.contains(package.id.as_str()))
        .flat_map(|package| {
            package
                .targets
                .iter()
                .filter(|target| target.kind.iter().any(|kind| kind == "bin"))
                .map(move |target| BinaryTarget {
                    package: package.name.clone(),
                    version: package.version.clone(),
                    name: target.name.clone(),
                })
        })
        .collect();
    let mut binaries = binaries;
    binaries.sort();

    Ok(Graph {
        packages,
        target_directory,
        binaries,
    })
}

/// Runs `cargo tree -p <package> -e normal,build` on the workspace and
/// returns the deduplicated, sorted `(name, version)` dependency closure.
/// Used by the isolation rules.
pub(crate) fn dependency_closure(root: &Path, package: &str) -> Result<Vec<(String, String)>> {
    let mut command = cargo_command();
    command
        .arg("tree")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .arg("-p")
        .arg(package)
        .arg("-e")
        .arg("normal,build")
        .arg("--prefix")
        .arg("none")
        .arg("--format")
        .arg("{p}");
    let output = run_cargo_capture(command, &format!("cargo tree -p {package} -e normal,build"))?;
    parse_tree_packages(&output)
}

/// Reads `cargo metadata --format-version 1` for the workspace.
fn read_metadata(root: &Path) -> Result<MetadataOutput> {
    let mut command = cargo_command();
    command
        .arg("metadata")
        .arg("--format-version")
        .arg("1")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"));
    let output = run_cargo_capture(command, "cargo metadata --format-version 1")?;
    serde_json::from_str(&output).context("failed to parse `cargo metadata` output as JSON")
}

/// Minimal `cargo metadata` JSON shape used here; unknown fields are ignored.
#[derive(Debug, Deserialize)]
struct MetadataOutput {
    /// Directory where cargo records build script outputs and binaries.
    target_directory: PathBuf,
    /// Package ids of the workspace members.
    workspace_members: Vec<String>,
    packages: Vec<MetadataPackage>,
}

/// One package of the `cargo metadata` output.
#[derive(Debug, Deserialize)]
struct MetadataPackage {
    id: String,
    name: String,
    version: String,
    manifest_path: PathBuf,
    targets: Vec<MetadataTarget>,
}

/// One target (lib, bin, …) of a `cargo metadata` package.
#[derive(Debug, Deserialize)]
struct MetadataTarget {
    name: String,
    kind: Vec<String>,
}

/// A cargo command builder honoring the `CARGO` environment variable when set.
fn cargo_command() -> Command {
    Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()))
}

/// Runs a cargo command and returns its UTF-8 stdout; a non-zero exit status
/// is an error carrying the stderr of the command.
fn run_cargo_capture(mut command: Command, what: &str) -> Result<String> {
    let output = command
        .output()
        .with_context(|| format!("failed to run `{what}`"))?;
    let status = output.status;
    if !status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`{what}` failed ({status}): {}", stderr.trim());
    }
    String::from_utf8(output.stdout).with_context(|| format!("`{what}` produced non-UTF-8 output"))
}

/// Parses `cargo tree --prefix none --format {p}` output into the
/// deduplicated, sorted package list. An unexpected line is an error: the
/// graph must be understood completely, never partially.
pub(crate) fn parse_tree_packages(output: &str) -> Result<Vec<(String, String)>> {
    let mut seen = BTreeSet::new();
    for line in output.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Some(package) = parse_tree_line(line) else {
            bail!("unexpected `cargo tree` line: `{line}`");
        };
        seen.insert(package);
    }
    Ok(seen.into_iter().collect())
}

/// Parses one `cargo tree --prefix none --format {p}` line into
/// `(name, version)`.
///
/// The format is `name vX.Y.Z`, optionally followed by a suffix: the package
/// source (` (registry+…)` for registry crates, ` (/path)` for path
/// dependencies) or a cargo marker (` (*)`, ` (proc-macro)`). A crate name
/// never contains a space, so the name is everything before the first space
/// and the version is the `v`-prefixed token right after it.
pub(crate) fn parse_tree_line(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    let line = trimmed.strip_suffix(" (*)").unwrap_or(trimmed);
    let (name, rest) = line.split_once(' ')?;
    let version = rest.trim().strip_prefix('v')?.split(' ').next()?;
    if name.is_empty() || version.is_empty() {
        return None;
    }
    Some((name.to_owned(), version.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_registry_line_parses() {
        assert_eq!(
            parse_tree_line("anyhow v1.0.105"),
            Some(("anyhow".to_owned(), "1.0.105".to_owned()))
        );
    }

    #[test]
    fn line_with_source_suffix_parses() {
        assert_eq!(
            parse_tree_line(
                "serde v1.0.229 (registry+https://github.com/rust-lang/crates.io-index)"
            ),
            Some(("serde".to_owned(), "1.0.229".to_owned()))
        );
    }

    #[test]
    fn line_with_path_suffix_parses() {
        assert_eq!(
            parse_tree_line("frost v0.1.0 (/home/dev/frost/crates/frost)"),
            Some(("frost".to_owned(), "0.1.0".to_owned()))
        );
    }

    #[test]
    fn lines_with_marker_suffixes_parse() {
        assert_eq!(
            parse_tree_line("proc-macro2 v1.0.107 (*)"),
            Some(("proc-macro2".to_owned(), "1.0.107".to_owned()))
        );
        assert_eq!(
            parse_tree_line("serde_derive v1.0.229 (proc-macro)"),
            Some(("serde_derive".to_owned(), "1.0.229".to_owned()))
        );
    }

    #[test]
    fn unparsable_lines_do_not_parse() {
        assert_eq!(parse_tree_line(""), None);
        assert_eq!(parse_tree_line("noversion"), None);
        assert_eq!(parse_tree_line("name notversioned"), None);
    }

    #[test]
    fn duplicate_lines_are_deduplicated_and_sorted() {
        let packages = parse_tree_packages(
            "anyhow v1.0.105\nanyhow v1.0.105 (*)\nrayon v1.12.0 (proc-macro)\n",
        )
        .unwrap();
        assert_eq!(
            packages,
            vec![
                ("anyhow".to_owned(), "1.0.105".to_owned()),
                ("rayon".to_owned(), "1.12.0".to_owned()),
            ]
        );
    }

    #[test]
    fn unexpected_lines_are_errors() {
        assert!(parse_tree_packages("not a version line").is_err());
    }
}
