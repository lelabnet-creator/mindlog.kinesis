//! The `purity` command: verifies the pure-Rust rule of the Kinesis project (tool shared with frost) —
//! nothing in the build graph may compile or link C, C++ or assembly.
//!
//! The check is evidence-based — presence is not proof. A violation is
//! reported only for actual native linkage:
//! 1. build script outputs (dynamic evidence): every `cargo:rustc-link…`
//!    directive cargo recorded for the package in the target directory
//!    (`<target>/<profile>/build/<name>/<hash>/run/stdout`), rule
//!    `link_directive`;
//! 2. binary linkage (exact, dynamic evidence): the `DT_NEEDED` entries of
//!    every built workspace binary — anything outside the `[platform_runtime]`
//!    allow-list of `purity.toml` is native linkage, rule `binary_linkage`;
//! 3. known native crates present in the graph, rule `known_native`.
//!
//! Everything else is informational `info:` lines, printed sorted before the
//! verdict: forbidden native build tools present in the graph, `package.links`
//! keys, and native source files that nothing compiles — real linkage always
//! leaves one of the three kinds of evidence above. A package that declares a
//! build script, or a workspace binary, that cargo never built is an error
//! telling the user to run `cargo build --workspace` first. Exceptions must
//! stay justified: a stale exception whose crate left the graph is an error.
//! Isolation rules are checked against dependency closures.
//!
//! Exit code 0 means the graph is pure; exit code 1 means at least one
//! violation was found. Configuration and cargo failures are errors reported
//! on stderr by the binary.

mod binaries;
mod build_outputs;
mod config;
mod elf;
mod graph;
mod isolation;
mod manifest;
mod scan;

#[cfg(test)]
pub(crate) mod testutil {
    //! Unique temporary directories for test fixtures, cleaned up on drop.

    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    /// A unique temporary directory, removed with all its contents on drop.
    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        /// Creates a uniquely named directory under the system temp directory.
        pub(crate) fn new(label: &str) -> std::io::Result<Self> {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|since_epoch| since_epoch.as_nanos())
                .unwrap_or_default();
            let pid = std::process::id();
            let directory = std::env::temp_dir()
                .join(format!("kinesis-xtask-purity-{label}-{pid}-{nanos}-{id}"));
            std::fs::create_dir_all(&directory)?;
            Ok(Self(directory))
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;

/// One purity violation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The offending subject, formatted `name vX.Y.Z` for a package.
    pub subject: String,
    /// The short rule name, e.g. `link_directive`, `binary_linkage`,
    /// `known_native`.
    pub rule: String,
    /// Human-readable proof of the violation.
    pub evidence: String,
}

impl std::fmt::Display for Violation {
    /// Formats the report line: `subject: rule — evidence`.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{}: {} — {}",
            self.subject, self.rule, self.evidence
        )
    }
}

/// The complete outcome of a purity run.
#[derive(Debug, Clone)]
pub struct PurityReport {
    /// Number of deduplicated packages found in the host build graph.
    pub package_count: usize,
    /// Number of exceptions declared in `purity.toml`.
    pub exception_count: usize,
    /// Number of isolation rules declared in `purity.toml`.
    pub isolation_rule_count: usize,
    /// Informational lines, sorted: forbidden build tools present in the
    /// graph, `package.links` keys, and native source files that nothing
    /// compiles. They never fail the check.
    pub informational: Vec<String>,
    /// Every violation found, in report order.
    pub violations: Vec<Violation>,
}

impl PurityReport {
    /// True when no violation was found: the graph is pure.
    pub fn is_pure(&self) -> bool {
        self.violations.is_empty()
    }

    /// The success summary line:
    /// `purity: <N> packages in the build graph, <K> exception(s), isolation rules: <M> ok`.
    pub fn summary_line(&self) -> String {
        format!(
            "purity: {} packages in the build graph, {} exception(s), isolation rules: {} ok",
            self.package_count, self.exception_count, self.isolation_rule_count
        )
    }

    /// The full report text: all `info:` lines sorted first, then one line
    /// per violation followed by `purity: FAILED`, or the summary line when
    /// pure.
    pub fn render(&self) -> String {
        let mut lines = self.informational.clone();
        if self.is_pure() {
            lines.push(self.summary_line());
        } else {
            lines.extend(self.violations.iter().map(Violation::to_string));
            lines.push("purity: FAILED".to_owned());
        }
        lines.join("\n")
    }
}

/// Locates the workspace root from the directory the xtask crate was compiled
/// in: the xtask manifest directory is `<root>/crates/xtask`, so the root is
/// two parents up — independent of the current working directory.
pub fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir
        .parent()
        .and_then(|crates_dir| crates_dir.parent())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "cannot locate the workspace root from the xtask manifest directory `{}`",
                manifest_dir.display()
            )
        })?;
    if !root.join("Cargo.toml").is_file() {
        anyhow::bail!(
            "cannot locate the workspace root: no `Cargo.toml` at `{}` \
             (xtask manifest directory is `{}`)",
            root.display(),
            manifest_dir.display()
        );
    }
    Ok(root.to_path_buf())
}

/// Runs the purity check on the workspace the xtask crate belongs to.
pub fn run() -> Result<PurityReport> {
    run_with_root(&workspace_root()?)
}

/// Runs the full purity check against the workspace rooted at `root`.
pub fn run_with_root(root: &Path) -> Result<PurityReport> {
    let policy = config::Policy::load(root)?;
    let graph = graph::build_graph(root)?;
    let packages = &graph.packages;
    let mut violations = Vec::new();
    let mut informational = Vec::new();
    // Crates for which rules 1 or 2 produced a violation: their `links` key
    // and native files need no informational line.
    let mut violating_crates: BTreeSet<&str> = BTreeSet::new();

    // Read every manifest once: the `links` value and the build-script
    // presence feed rules 1, 5 and the missing-output error.
    let native_keys: Vec<(&graph::GraphPackage, manifest::ManifestNativeInfo)> = packages
        .iter()
        .map(|package| Ok((package, manifest::read_native_keys(&package.manifest_path)?)))
        .collect::<Result<Vec<_>>>()?;

    // Rule 1: recorded build script outputs — a `cargo:rustc-link…` directive
    // is proof of native linkage, whoever printed it.
    let script_entries: Vec<(&str, &str)> = native_keys
        .iter()
        .filter(|(_, info)| info.has_build_script)
        .map(|(package, _)| (package.name.as_str(), package.version.as_str()))
        .collect();
    for (name, directives) in
        build_outputs::link_directives(&graph.target_directory, &script_entries)?
    {
        if has_exception(&policy, name, config::ExceptionRule::LinkDirective) {
            continue;
        }
        let subject = subject_for(packages, name);
        for directive in directives {
            violations.push(Violation {
                subject: subject.clone(),
                rule: "link_directive".to_owned(),
                evidence: format!("build script emitted {directive}"),
            });
            violating_crates.insert(name);
        }
    }

    // Rule 2: binary linkage — the exact, dynamic evidence of what the built
    // executables link: their `DT_NEEDED` entries.
    for binary in &graph.binaries {
        for (artifact, sonames) in binaries::needed_libraries(&graph.target_directory, binary)? {
            if has_exception(
                &policy,
                &binary.package,
                config::ExceptionRule::BinaryLinkage,
            ) {
                continue;
            }
            for soname in sonames {
                if policy.platform_runtime.contains(&soname) {
                    continue;
                }
                violations.push(Violation {
                    subject: format!("{} v{}", binary.package, binary.version),
                    rule: "binary_linkage".to_owned(),
                    evidence: format!("{} needs {soname}", artifact.display()),
                });
                violating_crates.insert(binary.package.as_str());
            }
        }
    }

    // Rule 3: a known native crate is present in the graph, unless an
    // exception with rule `known_native` exists for it.
    for package in packages {
        if policy.known_native_crates.contains(&package.name)
            && !has_exception(&policy, &package.name, config::ExceptionRule::KnownNative)
        {
            violations.push(Violation {
                subject: subject_for(packages, &package.name),
                rule: "known_native".to_owned(),
                evidence: format!(
                    "`{}` ships compiled C, C++ or assembly and is listed in \
                     `[known_native_crates] forbidden` of purity.toml",
                    package.name
                ),
            });
        }
    }

    // Rule 4: a forbidden native build tool present in the graph is
    // informational — a tool that is really used produces a link directive
    // (rule 1) or an unallowed binary dependency (rule 2).
    for package in packages {
        if policy.native_build_tools.contains(&package.name) {
            informational.push(format!(
                "info: {} v{} is in the graph but no build script links native code",
                package.name, package.version
            ));
        }
    }

    // Rule 5: a `package.links` key is informational unless native linkage
    // evidence was found for that package (rules 1 and 2).
    for (package, info) in &native_keys {
        let Some(links) = &info.links else {
            continue;
        };
        if violating_crates.contains(package.name.as_str()) {
            continue;
        }
        informational.push(format!(
            "info: {} v{} declares links \"{links}\" and links nothing natively",
            package.name, package.version
        ));
    }

    // Rule 6: native source files that nothing compiles are informational
    // only — real linkage leaves one of the three kinds of evidence above.
    let entries: Vec<(&str, &Path)> = packages
        .iter()
        .filter_map(|package| {
            let directory = package.manifest_path.parent()?;
            Some((package.name.as_str(), directory))
        })
        .collect();
    for (name, files) in scan::scan_all(&entries, &policy.native_source_extensions)? {
        if violating_crates.contains(name) || files.is_empty() {
            continue;
        }
        informational.push(native_files_info(&subject_for(packages, name), &files));
    }

    // Exceptions must stay justified: an exception whose crate is no longer
    // in the graph is stale and is itself an error.
    violations.extend(stale_exception_violations(&policy, packages));

    // Isolation rules.
    violations.extend(isolation::check(root, &policy.isolation, packages)?);

    // All info lines first, sorted, then the verdict.
    informational.sort();
    Ok(PurityReport {
        package_count: packages.len(),
        exception_count: policy.exceptions.len(),
        isolation_rule_count: policy.isolation.len(),
        informational,
        violations,
    })
}

/// True when an exception with exactly this rule exists for `crate_name`.
fn has_exception(policy: &config::Policy, crate_name: &str, rule: config::ExceptionRule) -> bool {
    policy
        .exceptions
        .iter()
        .any(|exception| exception.crate_name == crate_name && exception.rule == rule)
}

/// Builds violations for exceptions whose crate left the build graph: an
/// exception that no longer justifies anything is stale and rejected.
fn stale_exception_violations(
    policy: &config::Policy,
    packages: &[graph::GraphPackage],
) -> Vec<Violation> {
    let graph_names: BTreeSet<&str> = packages
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    policy
        .exceptions
        .iter()
        .filter(|exception| !graph_names.contains(exception.crate_name.as_str()))
        .map(|exception| Violation {
            subject: exception.crate_name.clone(),
            rule: "stale_exception".to_owned(),
            evidence: format!(
                "exception (rule `{}`, accepted {}) names a crate that is not in the build graph",
                exception.rule.as_str(),
                exception.accepted
            ),
        })
        .collect()
}

/// Formats the report subject `name vX.Y.Z` of a package of the graph.
fn subject_for(packages: &[graph::GraphPackage], name: &str) -> String {
    match packages.iter().find(|package| package.name == name) {
        Some(package) => format!("{} v{}", package.name, package.version),
        None => name.to_owned(),
    }
}

/// Formats the informational line for native source files that nothing
/// compiles: at most five paths are listed.
fn native_files_info(subject: &str, files: &[PathBuf]) -> String {
    const MAX_SHOWN: usize = 5;
    let shown: Vec<String> = files
        .iter()
        .take(MAX_SHOWN)
        .map(|path| path.display().to_string())
        .collect();
    format!(
        "info: {subject} ships {} native source file(s) that nothing compiles: {}",
        files.len(),
        shown.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_root_contains_the_workspace_manifest() {
        let root = workspace_root().unwrap();
        assert!(root.join("Cargo.toml").is_file());
    }

    #[test]
    fn violation_renders_as_report_line() {
        let violation = Violation {
            subject: "frost-app v0.1.0".to_owned(),
            rule: "binary_linkage".to_owned(),
            evidence: "debug/frost needs libnotc.so.1".to_owned(),
        };
        assert_eq!(
            violation.to_string(),
            "frost-app v0.1.0: binary_linkage — debug/frost needs libnotc.so.1"
        );
    }

    #[test]
    fn pure_report_renders_the_summary_line() {
        let report = PurityReport {
            package_count: 300,
            exception_count: 0,
            isolation_rule_count: 2,
            informational: Vec::new(),
            violations: Vec::new(),
        };
        assert_eq!(
            report.render(),
            "purity: 300 packages in the build graph, 0 exception(s), isolation rules: 2 ok"
        );
    }

    #[test]
    fn informational_lines_precede_the_summary_line() {
        let report = PurityReport {
            package_count: 300,
            exception_count: 0,
            isolation_rule_count: 2,
            informational: vec![
                "info: rayon-core v1.13.0 declares links \"rayon-core\" and links nothing natively"
                    .to_owned(),
            ],
            violations: Vec::new(),
        };
        assert_eq!(
            report.render(),
            "info: rayon-core v1.13.0 declares links \"rayon-core\" and links nothing natively\n\
             purity: 300 packages in the build graph, 0 exception(s), isolation rules: 2 ok"
        );
    }

    #[test]
    fn failed_report_lists_infos_then_violations_then_failed() {
        let report = PurityReport {
            package_count: 2,
            exception_count: 0,
            isolation_rule_count: 1,
            informational: vec!["info: cc v1.2.3 is in the graph".to_owned()],
            violations: vec![Violation {
                subject: "frost-app v0.1.0".to_owned(),
                rule: "binary_linkage".to_owned(),
                evidence: "debug/frost needs libnotc.so.1".to_owned(),
            }],
        };
        assert_eq!(
            report.render(),
            "info: cc v1.2.3 is in the graph\n\
             frost-app v0.1.0: binary_linkage — debug/frost needs libnotc.so.1\n\
             purity: FAILED"
        );
    }

    #[test]
    fn stale_exception_is_reported() {
        let policy = config::Policy {
            native_build_tools: Vec::new(),
            known_native_crates: Vec::new(),
            native_source_extensions: Vec::new(),
            platform_runtime: Vec::new(),
            isolation: Default::default(),
            exceptions: vec![config::Exception {
                crate_name: "departed".to_owned(),
                rule: config::ExceptionRule::LinkDirective,
                reason: "was needed once".to_owned(),
                accepted: "2026-01-01".to_owned(),
            }],
        };
        let packages = vec![graph::GraphPackage {
            name: "frost".to_owned(),
            version: "0.1.0".to_owned(),
            manifest_path: PathBuf::from("/tmp/frost/crates/frost/Cargo.toml"),
        }];
        let violations = stale_exception_violations(&policy, &packages);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].rule, "stale_exception");
        assert_eq!(violations[0].subject, "departed");
    }

    #[test]
    fn exception_for_a_present_crate_is_not_stale() {
        let policy = config::Policy {
            native_build_tools: Vec::new(),
            known_native_crates: Vec::new(),
            native_source_extensions: Vec::new(),
            platform_runtime: Vec::new(),
            isolation: Default::default(),
            exceptions: vec![config::Exception {
                crate_name: "frost".to_owned(),
                rule: config::ExceptionRule::LinkDirective,
                reason: "was needed once".to_owned(),
                accepted: "2026-01-01".to_owned(),
            }],
        };
        let packages = vec![graph::GraphPackage {
            name: "frost".to_owned(),
            version: "0.1.0".to_owned(),
            manifest_path: PathBuf::from("/tmp/frost/crates/frost/Cargo.toml"),
        }];
        assert!(stale_exception_violations(&policy, &packages).is_empty());
    }

    #[test]
    fn has_exception_matches_crate_and_rule_exactly() {
        let policy = config::Policy {
            native_build_tools: Vec::new(),
            known_native_crates: Vec::new(),
            native_source_extensions: Vec::new(),
            platform_runtime: Vec::new(),
            isolation: Default::default(),
            exceptions: vec![config::Exception {
                crate_name: "frost-app".to_owned(),
                rule: config::ExceptionRule::BinaryLinkage,
                reason: "why not".to_owned(),
                accepted: "2026-12-01".to_owned(),
            }],
        };
        assert!(has_exception(
            &policy,
            "frost-app",
            config::ExceptionRule::BinaryLinkage
        ));
        assert!(!has_exception(
            &policy,
            "frost-app",
            config::ExceptionRule::LinkDirective
        ));
        assert!(!has_exception(
            &policy,
            "other",
            config::ExceptionRule::BinaryLinkage
        ));
    }

    #[test]
    fn native_files_info_lists_at_most_five_paths() {
        let files: Vec<PathBuf> = (0..7)
            .map(|index| PathBuf::from(format!("src/{index}.c")))
            .collect();
        let line = native_files_info("qoi v0.1.0", &files);
        assert!(
            line.starts_with(
                "info: qoi v0.1.0 ships 7 native source file(s) that nothing compiles: "
            ),
            "unexpected: {line}"
        );
        assert!(line.contains("src/4.c"), "unexpected: {line}");
        assert!(!line.contains("src/5.c"), "unexpected: {line}");
        assert_eq!(
            native_files_info("qoi v0.1.0", &files[..1]),
            "info: qoi v0.1.0 ships 1 native source file(s) that nothing compiles: src/0.c"
        );
    }
}
