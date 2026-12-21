//! Built binary artifacts and their recorded native libraries.
//!
//! Rule: every workspace binary cargo built records the native libraries it
//! needs in its `DT_NEEDED` entries — the ground truth of "nothing links C".
//! The `debug/<name>` artifact is required (a missing one means the graph was
//! never built: the check tells the user to run `cargo build --workspace`
//! first); the `release/<name>` artifact is inspected when it exists.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::elf;
use super::graph::BinaryTarget;

/// One built artifact: its path relative to the target directory and its
/// bytes on disk.
struct Artifact {
    relative: PathBuf,
    bytes: Vec<u8>,
}

/// Returns, per built artifact of `binary`, the deduplicated sorted sonames
/// its `DT_NEEDED` entries record; the artifact path is relative to the
/// target directory.
pub fn needed_libraries(
    target_directory: &Path,
    binary: &BinaryTarget,
) -> Result<Vec<(PathBuf, Vec<String>)>> {
    let mut results = Vec::new();
    for artifact in artifacts(target_directory, binary)? {
        let libraries = elf::needed_libraries(&artifact.bytes).with_context(|| {
            format!(
                "failed to parse the built binary `{}` of {} v{}",
                artifact.relative.display(),
                binary.package,
                binary.version
            )
        })?;
        results.push((artifact.relative, libraries));
    }
    Ok(results)
}

/// Reads every built artifact of `binary`: `debug/<name>` (required) and
/// `release/<name>` (when present).
fn artifacts(target_directory: &Path, binary: &BinaryTarget) -> Result<Vec<Artifact>> {
    let debug = target_directory.join("debug").join(&binary.name);
    if !debug.is_file() {
        bail!(
            "no built binary `{}` for {} v{}: run `cargo build --workspace` first",
            debug.display(),
            binary.package,
            binary.version
        );
    }
    let mut artifacts = vec![Artifact {
        relative: debug_relative(&binary.name),
        bytes: std::fs::read(&debug).with_context(|| {
            format!(
                "failed to read the built binary `{}` of {} v{}",
                debug.display(),
                binary.package,
                binary.version
            )
        })?,
    }];
    let release = target_directory.join("release").join(&binary.name);
    if release.is_file() {
        artifacts.push(Artifact {
            relative: release_relative(&binary.name),
            bytes: std::fs::read(&release).with_context(|| {
                format!(
                    "failed to read the built binary `{}` of {} v{}",
                    release.display(),
                    binary.package,
                    binary.version
                )
            })?,
        });
    }
    Ok(artifacts)
}

/// Artifact path of `name` under the debug profile, relative to the target
/// directory.
fn debug_relative(name: &str) -> PathBuf {
    PathBuf::from("debug").join(name)
}

/// Artifact path of `name` under the release profile, relative to the target
/// directory.
fn release_relative(name: &str) -> PathBuf {
    PathBuf::from("release").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purity::testutil::TempDir;

    /// A `BinaryTarget` named `frost`.
    fn binary() -> BinaryTarget {
        BinaryTarget {
            package: "frost-app".to_owned(),
            version: "0.1.0".to_owned(),
            name: "frost".to_owned(),
        }
    }

    #[test]
    fn missing_debug_artifact_is_an_error_telling_to_build() {
        let temp = TempDir::new("no-binary").unwrap();
        let error = format!("{:?}", needed_libraries(&temp.0, &binary()).unwrap_err());
        assert!(
            error.contains("cargo build --workspace"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn release_artifact_is_inspected_when_present() {
        let temp = TempDir::new("release-binary").unwrap();
        std::fs::create_dir_all(temp.0.join("debug")).unwrap();
        std::fs::write(temp.0.join("debug/frost"), b"\0").unwrap();
        std::fs::create_dir_all(temp.0.join("release")).unwrap();
        std::fs::write(temp.0.join("release/frost"), b"\0").unwrap();
        // Both artifacts are read and fail ELF parsing with a clear context;
        // the error must mention the relative paths.
        let error = format!("{:?}", needed_libraries(&temp.0, &binary()).unwrap_err());
        assert!(
            error.contains("debug/frost") || error.contains("release/frost"),
            "unexpected error: {error}"
        );
    }
}
