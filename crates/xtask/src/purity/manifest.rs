//! Reading of the `[package] links` key and build-script presence from a
//! package manifest.
//!
//! Rule: `package.links` and the presence of a build script are hints, not
//! proof — the purity check never treats them as violations by themselves.
//! They are read here only to decide which packages must have recorded build
//! outputs in the target directory (a declared build script must have run)
//! and which packages may carry an informational `links` line.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;
use toml::Value;

/// Minimal manifest shape used here; unknown fields are ignored.
#[derive(Debug, Deserialize)]
struct Manifest {
    package: Option<PackageSection>,
}

/// Minimal `[package]` section shape used here.
#[derive(Debug, Deserialize)]
struct PackageSection {
    links: Option<String>,
    /// `package.build`: absent, a boolean (`true`), or a path.
    build: Option<Value>,
}

/// What a manifest declares about native linkage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestNativeInfo {
    /// Declared `[package] links` value, if any.
    pub links: Option<String>,
    /// True when the manifest declares a build script (`package.build` set,
    /// as a boolean or a path): the package must have recorded build outputs.
    pub has_build_script: bool,
}

/// Reads the native-linkage keys of the manifest at `path`.
pub fn read_native_keys(path: &Path) -> Result<ManifestNativeInfo> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read the package manifest `{}`", path.display()))?;
    let manifest: Manifest = toml::from_str(&text)
        .with_context(|| format!("failed to parse the package manifest `{}`", path.display()))?;
    let Some(package) = manifest.package else {
        return Ok(ManifestNativeInfo {
            links: None,
            has_build_script: false,
        });
    };
    Ok(ManifestNativeInfo {
        links: package.links.clone(),
        has_build_script: matches!(
            package.build.as_ref(),
            Some(Value::Boolean(true)) | Some(Value::String(_))
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purity::testutil::TempDir;
    use std::path::PathBuf;

    /// Writes a manifest into `temp` and returns its path.
    fn manifest(temp: &TempDir, text: &str) -> PathBuf {
        let path = temp.0.join("Cargo.toml");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn links_is_read_from_manifest() {
        let temp = TempDir::new("links").unwrap();
        let path = manifest(
            &temp,
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\nlinks = \"zlib\"\n",
        );
        let info = read_native_keys(&path).unwrap();
        assert_eq!(info.links.as_deref(), Some("zlib"));
        assert!(!info.has_build_script);
    }

    #[test]
    fn manifest_without_links_has_none() {
        let temp = TempDir::new("no-links").unwrap();
        let path = manifest(&temp, "[package]\nname = \"x\"\nversion = \"0.1.0\"\n");
        let info = read_native_keys(&path).unwrap();
        assert_eq!(info.links, None);
    }

    #[test]
    fn declared_build_script_is_detected() {
        let temp = TempDir::new("build-set").unwrap();
        let path = manifest(
            &temp,
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\nbuild = \"custom/make.rs\"\n",
        );
        assert!(read_native_keys(&path).unwrap().has_build_script);
    }

    #[test]
    fn build_false_and_absent_mean_no_build_script() {
        let temp = TempDir::new("build-unset").unwrap();
        let absent = manifest(&temp, "[package]\nname = \"x\"\nversion = \"0.1.0\"\n");
        assert!(!read_native_keys(&absent).unwrap().has_build_script);
        let disabled = manifest(
            &temp,
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\nbuild = false\n",
        );
        assert!(!read_native_keys(&disabled).unwrap().has_build_script);
    }

    #[test]
    fn virtual_manifest_has_no_package_section() {
        let temp = TempDir::new("virtual-manifest").unwrap();
        let path = manifest(&temp, "[workspace]\nmembers = []\n");
        let info = read_native_keys(&path).unwrap();
        assert_eq!(info.links, None);
        assert!(!info.has_build_script);
    }

    #[test]
    fn unreadable_manifest_is_an_error() {
        let temp = TempDir::new("missing-manifest").unwrap();
        let path = temp.0.join("Cargo.toml");
        let error = read_native_keys(&path).unwrap_err().to_string();
        assert!(
            error.contains("failed to read"),
            "unexpected error: {error}"
        );
    }
}
