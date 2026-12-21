//! Isolation rules.
//!
//! Rule: some workspace packages must never depend, even transitively, on
//! listed crates. `frost` (the engine) must not know about graphics or
//! windowing; `frost-gpu` may use `wgpu` but not `iced`. Each entry of
//! `[isolation]` is checked against the normal+build dependency closure of
//! the package, computed by `cargo tree`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

use super::Violation;
use super::graph::{self, GraphPackage};

/// Checks every isolation rule and returns one violation per forbidden crate
/// found in a dependency closure.
pub fn check(
    root: &Path,
    rules: &BTreeMap<String, Vec<String>>,
    packages: &[GraphPackage],
) -> Result<Vec<Violation>> {
    let mut violations = Vec::new();
    for (package, forbidden) in rules {
        let closure = graph::dependency_closure(root, package)?;
        let subject = packages
            .iter()
            .find(|candidate| candidate.name == *package)
            .map(|found| format!("{} v{}", found.name, found.version))
            .unwrap_or_else(|| package.clone());
        for (crate_name, version) in offenders(&closure, forbidden) {
            violations.push(Violation {
                subject: subject.clone(),
                rule: "isolation".to_owned(),
                evidence: format!(
                    "`{package}` must never depend on `{crate_name}`, \
                     found `{crate_name} v{version}` in its dependency closure"
                ),
            });
        }
    }
    Ok(violations)
}

/// Returns the forbidden crates present in `closure`, with their versions,
/// in the order of the `forbidden` list.
fn offenders<'a>(closure: &[(String, String)], forbidden: &'a [String]) -> Vec<(&'a str, String)> {
    let mut found = Vec::new();
    for crate_name in forbidden {
        if let Some((_, version)) = closure.iter().find(|(name, _)| name == crate_name) {
            found.push((crate_name.as_str(), version.clone()));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_crates_in_closure_are_detected() {
        let closure = vec![
            ("frost".to_owned(), "0.1.0".to_owned()),
            ("winit".to_owned(), "0.30.0".to_owned()),
        ];
        let forbidden = vec!["wgpu".to_owned(), "winit".to_owned()];
        assert_eq!(
            offenders(&closure, &forbidden),
            vec![("winit", "0.30.0".to_owned())]
        );
    }

    #[test]
    fn clean_closure_has_no_offender() {
        let closure = vec![("frost".to_owned(), "0.1.0".to_owned())];
        let forbidden = vec!["wgpu".to_owned()];
        assert!(offenders(&closure, &forbidden).is_empty());
    }
}
