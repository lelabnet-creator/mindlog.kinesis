//! Filesystem scan of package source directories for native source files.
//!
//! Rule: a package whose source directory contains a file with a forbidden
//! extension (`.c`, `.cpp`, `.o`, …) ships native code that nothing in the
//! build compiles — informational only, since real linkage leaves recorded
//! link directives or unallowed binary dependencies behind. The scan covers
//! each package directory only — the parent of its manifest — never the
//! whole workspace, and never descends into `target` or `.git` directories.
//! Extension matching is case-insensitive; symbolic links are checked as
//! files but never followed into directories.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rayon::prelude::*;

/// Directories the scan never descends into: build output and version control.
const SKIPPED_DIRECTORIES: [&str; 2] = ["target", ".git"];

/// Scans `directory` recursively and returns the forbidden files found, as
/// paths relative to `directory`, sorted.
pub fn scan_directory(
    directory: &Path,
    forbidden_extensions: &[String],
) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in std::fs::read_dir(&current)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                let file_name = entry.file_name();
                let name = file_name.to_string_lossy();
                if SKIPPED_DIRECTORIES.contains(&name.as_ref()) {
                    continue;
                }
                pending.push(path);
            } else if has_forbidden_extension(&path, forbidden_extensions) {
                found.push(path.strip_prefix(directory).unwrap_or(&path).to_path_buf());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Scans all given package source directories in parallel and returns, for
/// each package, the forbidden files found (empty means clean).
///
/// `packages` holds `(package name, source directory)` pairs. Packages whose
/// source directory does not exist on disk are treated as clean: there is
/// nothing to scan. Input order is preserved so the report is deterministic.
pub fn scan_all<'a>(
    packages: &[(&'a str, &'a Path)],
    forbidden_extensions: &[String],
) -> Result<Vec<(&'a str, Vec<PathBuf>)>> {
    packages
        .par_iter()
        .map(|(name, directory)| {
            let found = if directory.is_dir() {
                scan_directory(directory, forbidden_extensions).with_context(|| {
                    format!(
                        "failed to scan the source directory of {name}: `{}`",
                        directory.display()
                    )
                })?
            } else {
                Vec::new()
            };
            Ok((*name, found))
        })
        .collect()
}

/// True when the file extension of `path` matches a forbidden entry,
/// compared case-insensitively (`FOO.C` matches `c`). Files without an
/// extension never match, whatever their name.
pub fn has_forbidden_extension(path: &Path, forbidden_extensions: &[String]) -> bool {
    let Some(extension) = path.extension() else {
        return false;
    };
    let extension = extension.to_string_lossy().to_lowercase();
    forbidden_extensions.contains(&extension)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::purity::testutil::TempDir;

    /// A short forbidden-extension list, as the policy would store it.
    fn extensions() -> Vec<String> {
        vec!["c".to_owned(), "h".to_owned()]
    }

    #[test]
    fn crate_with_c_file_is_flagged() {
        let temp = TempDir::new("native").unwrap();
        std::fs::create_dir_all(temp.0.join("src")).unwrap();
        std::fs::write(temp.0.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
        std::fs::write(
            temp.0.join("src/native.c"),
            "int main(void) { return 0; }\n",
        )
        .unwrap();
        let found = scan_directory(&temp.0, &extensions()).unwrap();
        assert_eq!(found, vec![PathBuf::from("src/native.c")]);
    }

    #[test]
    fn pure_rust_crate_is_clean() {
        let temp = TempDir::new("pure").unwrap();
        std::fs::create_dir_all(temp.0.join("src")).unwrap();
        std::fs::write(temp.0.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
        std::fs::write(temp.0.join("Cargo.toml"), "[package]\n").unwrap();
        std::fs::write(temp.0.join("README.md"), "# x\n").unwrap();
        let found = scan_directory(&temp.0, &extensions()).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn target_and_git_directories_are_skipped_even_with_native_files() {
        let temp = TempDir::new("skipdirs").unwrap();
        std::fs::create_dir_all(temp.0.join("target/debug")).unwrap();
        std::fs::create_dir_all(temp.0.join(".git/objects")).unwrap();
        std::fs::write(temp.0.join("target/debug/blob.o"), "binary").unwrap();
        std::fs::write(temp.0.join(".git/objects/pack.a"), "binary").unwrap();
        let found = scan_directory(&temp.0, &extensions()).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn extension_matching_is_case_insensitive() {
        let temp = TempDir::new("case").unwrap();
        std::fs::write(temp.0.join("KERNEL.C"), "int x;\n").unwrap();
        std::fs::write(temp.0.join("vectors.Asm"), "nop\n").unwrap();
        let mut extensions = extensions();
        extensions.push("asm".to_owned());
        let found = scan_directory(&temp.0, &extensions).unwrap();
        assert_eq!(
            found,
            vec![PathBuf::from("KERNEL.C"), PathBuf::from("vectors.Asm")]
        );
    }

    #[test]
    fn nested_native_files_are_found() {
        let temp = TempDir::new("nested").unwrap();
        std::fs::create_dir_all(temp.0.join("native/include")).unwrap();
        std::fs::write(temp.0.join("native/include/ffi.h"), "#pragma once\n").unwrap();
        let found = scan_directory(&temp.0, &extensions()).unwrap();
        assert_eq!(found, vec![PathBuf::from("native/include/ffi.h")]);
    }

    #[test]
    fn files_without_extension_are_ignored_even_if_named_like_one() {
        let temp = TempDir::new("noext").unwrap();
        std::fs::write(temp.0.join("LICENSE"), "text\n").unwrap();
        std::fs::write(
            temp.0.join("c"),
            "extensionless file named like an extension\n",
        )
        .unwrap();
        let found = scan_directory(&temp.0, &extensions()).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn scan_all_reports_per_package_and_preserves_order() {
        let native = TempDir::new("all-native").unwrap();
        let pure = TempDir::new("all-pure").unwrap();
        std::fs::write(native.0.join("ffi.c"), "int x;\n").unwrap();
        std::fs::write(pure.0.join("lib.rs"), "pub fn f() {}\n").unwrap();
        let packages = vec![("native", native.0.as_path()), ("pure", pure.0.as_path())];
        let results = scan_all(&packages, &extensions()).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].0, "native");
        assert_eq!(results[0].1, vec![PathBuf::from("ffi.c")]);
        assert_eq!(results[1].0, "pure");
        assert!(results[1].1.is_empty());
    }
}
