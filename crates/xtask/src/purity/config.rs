//! Parsing and validation of the purity policy (`purity.toml` at the
//! workspace root).
//!
//! The policy is the single source of truth of the purity rule: which build
//! tools and crates are forbidden, which file extensions mark native code,
//! which packages must stay isolated from which crates, and which exceptions
//! the project owner accepted — each naming its rule, its reason and the date
//! it was accepted. A policy that cannot be fully validated is a hard error:
//! it must never silently weaken the check.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// The kind of purity rule an exception applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExceptionRule {
    /// Exception to the recorded build-output check: a build script that
    /// emits `cargo:rustc-link…` directives is accepted for this crate.
    LinkDirective,
    /// Exception to the binary-linkage check: the built binaries of this
    /// package may need native libraries outside the platform runtime.
    BinaryLinkage,
    /// Exception to the known-native-crate check.
    KnownNative,
}

impl ExceptionRule {
    /// Parses the `rule` field of an `[[exceptions]]` entry. An unknown rule
    /// is an error: a typoed rule must never silently disable a check.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "link_directive" => Ok(Self::LinkDirective),
            "binary_linkage" => Ok(Self::BinaryLinkage),
            "known_native" => Ok(Self::KnownNative),
            other => bail!(
                "unknown rule `{other}` (expected `link_directive`, `binary_linkage` \
                 or `known_native`)"
            ),
        }
    }

    /// Returns the canonical rule name, as written in `purity.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LinkDirective => "link_directive",
            Self::BinaryLinkage => "binary_linkage",
            Self::KnownNative => "known_native",
        }
    }
}

/// One exception accepted by the project owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    /// The crate the exception applies to.
    pub crate_name: String,
    /// The rule being excepted.
    pub rule: ExceptionRule,
    /// Why the exception was accepted; never empty.
    pub reason: String,
    /// The date the exception was accepted, `YYYY-MM-DD`.
    pub accepted: String,
}

/// The parsed and validated `purity.toml` policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Crates whose purpose is to compile or link native code.
    pub native_build_tools: Vec<String>,
    /// Crates known to ship compiled C, C++ or assembly.
    pub known_native_crates: Vec<String>,
    /// File extensions that mark native code, stored lowercase.
    pub native_source_extensions: Vec<String>,
    /// The native runtime libraries the built binaries may link on this
    /// platform (sonames).
    pub platform_runtime: Vec<String>,
    /// Workspace package to the crates it must never depend on, even
    /// transitively.
    pub isolation: BTreeMap<String, Vec<String>>,
    /// Exceptions accepted by the project owner.
    pub exceptions: Vec<Exception>,
}

/// Raw policy shape as serialized in `purity.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    native_build_tools: ForbiddenList,
    known_native_crates: ForbiddenList,
    native_sources: ExtensionList,
    platform_runtime: AllowedList,
    #[serde(default)]
    isolation: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    exceptions: Vec<RawException>,
}

/// Raw `forbidden` list of a policy section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ForbiddenList {
    forbidden: Vec<String>,
}

/// Raw `extensions` list of the `[native_sources]` section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtensionList {
    extensions: Vec<String>,
}

/// Raw `allowed` list of the `[platform_runtime]` section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowedList {
    allowed: Vec<String>,
}

/// Raw `[[exceptions]]` entry, validated before use.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawException {
    #[serde(rename = "crate")]
    crate_name: String,
    rule: String,
    reason: Option<String>,
    accepted: Option<String>,
}

impl Policy {
    /// Loads the policy from `<root>/purity.toml`.
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("purity.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read the purity policy `{}`", path.display()))?;
        Self::parse(&text)
            .with_context(|| format!("failed to validate the purity policy `{}`", path.display()))
    }

    /// Parses and validates policy text. Every list entry is trimmed, every
    /// extension is lowercased, and every exception must be complete: known
    /// rule, non-empty reason, `accepted` a `YYYY-MM-DD` date.
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let raw: RawPolicy = toml::from_str(text).context("invalid policy syntax")?;
        Ok(Self {
            native_build_tools: normalize_names(
                raw.native_build_tools.forbidden,
                "[native_build_tools] forbidden",
            )?,
            known_native_crates: normalize_names(
                raw.known_native_crates.forbidden,
                "[known_native_crates] forbidden",
            )?,
            native_source_extensions: normalize_extensions(raw.native_sources.extensions)?,
            platform_runtime: normalize_names(
                raw.platform_runtime.allowed,
                "[platform_runtime] allowed",
            )?,
            isolation: raw.isolation,
            exceptions: raw
                .exceptions
                .into_iter()
                .map(validate_exception)
                .collect::<Result<Vec<_>>>()?,
        })
    }
}

/// Trims a list of names and rejects empty entries: an empty name would
/// either match nothing (harmless) or everything (dangerous), so a typo must
/// be fixed in the policy instead.
fn normalize_names(raw: Vec<String>, list: &str) -> Result<Vec<String>> {
    raw.into_iter()
        .map(|name| {
            let name = name.trim().to_owned();
            if name.is_empty() {
                bail!("`{list}` contains an empty name");
            }
            Ok(name)
        })
        .collect()
}

/// Trims a list of file extensions, lowercases it (extension matching is
/// case-insensitive) and rejects empty entries.
fn normalize_extensions(raw: Vec<String>) -> Result<Vec<String>> {
    raw.into_iter()
        .map(|extension| {
            let extension = extension.trim().to_lowercase();
            if extension.is_empty() {
                bail!("`[native_sources] extensions` contains an empty extension");
            }
            Ok(extension)
        })
        .collect()
}

/// Validates one raw `[[exceptions]]` entry. An exception that cannot be
/// justified — unknown rule, missing or empty reason, missing or malformed
/// date — is an error, never a silent pass.
fn validate_exception(raw: RawException) -> Result<Exception> {
    if raw.crate_name.trim().is_empty() {
        bail!("an exception has an empty `crate` name");
    }
    let rule = ExceptionRule::parse(&raw.rule)
        .with_context(|| format!("exception for crate `{}`", raw.crate_name))?;
    let reason = match raw.reason {
        Some(reason) if !reason.trim().is_empty() => reason,
        Some(_) => bail!(
            "exception for crate `{}` has an empty `reason`",
            raw.crate_name
        ),
        None => bail!(
            "exception for crate `{}` is missing `reason`",
            raw.crate_name
        ),
    };
    let accepted = match raw.accepted {
        Some(date) if is_date_string(&date) => date,
        Some(date) => bail!(
            "exception for crate `{}` has `accepted = \"{date}\"` which is not a `YYYY-MM-DD` date",
            raw.crate_name
        ),
        None => bail!(
            "exception for crate `{}` is missing `accepted`",
            raw.crate_name
        ),
    };
    Ok(Exception {
        crate_name: raw.crate_name,
        rule,
        reason,
        accepted,
    })
}

/// True when `value` looks like a `YYYY-MM-DD` date.
fn is_date_string(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    year.len() == 4
        && month.len() == 2
        && day.len() == 2
        && value
            .chars()
            .all(|character| character.is_ascii_digit() || character == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal valid policy text.
    const MINIMAL: &str = "[native_build_tools]\n\
                           forbidden = []\n\
                           [known_native_crates]\n\
                           forbidden = []\n\
                           [native_sources]\n\
                           extensions = []\n\
                           [platform_runtime]\n\
                           allowed = []\n";

    #[test]
    fn shipped_policy_file_parses() {
        let policy = Policy::parse(include_str!("../../../../purity.toml")).unwrap();
        assert!(policy.native_build_tools.contains(&"cc".to_owned()));
        assert!(policy.known_native_crates.contains(&"ring".to_owned()));
        assert_eq!(policy.isolation.get("kinesis-core").map(Vec::len), Some(5));
        assert_eq!(
            policy.isolation.get("kinesis-motion").map(Vec::len),
            Some(5)
        );
        assert!(policy.exceptions.is_empty());
        assert!(policy.platform_runtime.contains(&"libc.so.6".to_owned()));
        assert!(
            policy
                .platform_runtime
                .contains(&"ld-linux-x86-64.so.2".to_owned())
        );
        assert!(
            policy
                .native_source_extensions
                .iter()
                .all(|extension| extension.chars().all(|c| c.is_ascii_lowercase()))
        );
        assert!(policy.native_source_extensions.contains(&"c".to_owned()));
    }

    #[test]
    fn extensions_are_lowercased_and_trimmed() {
        let text = MINIMAL.replace("extensions = []\n", "extensions = [\" C \", \"ASM\"]\n");
        let policy = Policy::parse(&text).unwrap();
        assert_eq!(
            policy.native_source_extensions,
            vec!["c".to_owned(), "asm".to_owned()]
        );
    }

    #[test]
    fn missing_section_is_an_error() {
        let text = "[known_native_crates]\nforbidden = []\n[native_sources]\nextensions = []\n";
        let error = format!("{:?}", Policy::parse(text).unwrap_err());
        assert!(
            error.contains("native_build_tools"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn missing_platform_runtime_section_is_an_error() {
        let text = MINIMAL.replace("[platform_runtime]\nallowed = []\n", "");
        let error = format!("{:?}", Policy::parse(&text).unwrap_err());
        assert!(
            error.contains("platform_runtime"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn empty_forbidden_name_is_an_error() {
        let text = MINIMAL.replace(
            "[native_build_tools]\nforbidden = []",
            "[native_build_tools]\nforbidden = [\"  \"]",
        );
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(error.contains("empty name"), "unexpected error: {error}");
    }

    #[test]
    fn valid_exception_parses() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"link_directive\"\n\
               reason = \"accepted by the owner\"\naccepted = \"2026-12-01\"\n";
        let policy = Policy::parse(&text).unwrap();
        assert_eq!(policy.exceptions.len(), 1);
        assert_eq!(policy.exceptions[0].crate_name, "example");
        assert_eq!(policy.exceptions[0].rule, ExceptionRule::LinkDirective);
        assert_eq!(policy.exceptions[0].accepted, "2026-12-01");
    }

    #[test]
    fn unknown_rule_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"linkz\"\n\
               reason = \"accepted by the owner\"\naccepted = \"2026-12-01\"\n";
        let error = format!("{:?}", Policy::parse(&text).unwrap_err());
        assert!(error.contains("unknown rule"), "unexpected error: {error}");
    }

    #[test]
    fn missing_reason_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"link_directive\"\naccepted = \"2026-12-01\"\n";
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(
            error.contains("missing `reason`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn empty_reason_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"link_directive\"\n\
               reason = \"   \"\naccepted = \"2026-12-01\"\n";
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(
            error.contains("empty `reason`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn missing_accepted_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"link_directive\"\nreason = \"why\"\n";
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(
            error.contains("missing `accepted`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn malformed_accepted_date_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \"example\"\nrule = \"link_directive\"\n\
               reason = \"why\"\naccepted = \"01/01/2026\"\n";
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(error.contains("YYYY-MM-DD"), "unexpected error: {error}");
    }

    #[test]
    fn empty_crate_name_in_exception_is_rejected() {
        let text = MINIMAL.to_owned()
            + "\n[[exceptions]]\ncrate = \" \"\nrule = \"link_directive\"\n\
               reason = \"why\"\naccepted = \"2026-12-01\"\n";
        let error = Policy::parse(&text).unwrap_err().to_string();
        assert!(
            error.contains("empty `crate` name"),
            "unexpected error: {error}"
        );
    }
}
