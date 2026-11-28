//! Source-neutral `[provenance]` & license compliance gate (`dendri provenance-check`, Gate 5).
//!
//! Enforces `03-asset-and-profile-contract.md` §4.1:
//! - `source = "original"` is the default norm; third-party fields are forbidden on original assets.
//! - `source = "third-party"` requires `origin`, SPDX `license`, `attribution`, `modified`,
//!   AND a matching notice in `THIRD_PARTY_NOTICES`.
//! - Any asset with `ml_restricted = true` is strictly excluded from AI/ML datasets and corpora.

use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Provenance origin of an asset (`03-asset-and-profile-contract.md` §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProvenanceSource {
    /// Original drawing/profile authored for `dendriForge` (normative default).
    Original,
    /// Asset derived from a third-party work (requires license + `THIRD_PARTY_NOTICES`).
    ThirdParty,
}

/// Strict `[provenance]` metadata table (`#[serde(deny_unknown_fields)]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub source: ProvenanceSource,
    /// Required on schematic SVGs: closest IEC 60617 / ISO 1219 symbol ID for identification only.
    pub symbol_ref: Option<String>,
    pub reviewed_by: String,
    pub reviewed_on: String,
    /// `true` if any license term restricts machine-learning / AI corpus use.
    pub ml_restricted: bool,
    // Required ONLY when `source = "third-party"`:
    pub origin: Option<String>,
    pub license: Option<String>,
    pub attribution: Option<String>,
    pub modified: Option<bool>,
}

impl Provenance {
    /// Returns `true` iff this asset may be included in AI/ML datasets, indexes, or embeddings.
    #[must_use]
    pub const fn is_ml_corpus_allowed(&self) -> bool {
        !self.ml_restricted
    }
}

#[derive(Debug, Deserialize)]
struct ProfileProvenanceEnvelope {
    provenance: Provenance,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IconProvenanceFile {
    files: Vec<String>,
    provenance: Provenance,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IconReviewFile {
    size_px: u32,
    renders: BTreeMap<String, String>,
}

/// Single provenance or notice-file violation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceViolation {
    pub location: String,
    pub message: String,
}

impl fmt::Display for ProvenanceViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.location, self.message)
    }
}

/// Report produced by [`run_provenance_check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceReport {
    pub checked_profiles: usize,
    pub third_party_profiles: usize,
    pub ml_restricted_profiles: usize,
}

/// Error returned by provenance parsing or validation.
#[derive(Debug, Error)]
pub enum ProvenanceError {
    #[error("failed to read `{path}`: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse `[provenance]` TOML: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("provenance check failed with {} violation(s)", .0.len())]
    Violations(Vec<ProvenanceViolation>),
}

/// Parses a standalone `[provenance]` TOML snippet strictly (used by unit tests and fuzzers).
pub fn parse_provenance_str(input: &str) -> Result<Provenance, ProvenanceError> {
    let wrapped: ProfileProvenanceEnvelope = toml::from_str(input)?;
    Ok(wrapped.provenance)
}

/// Validates a single [`Provenance`] block against `03-asset-and-profile-contract.md` §4.1.
pub fn validate_provenance(
    location: &str,
    prov: &Provenance,
    require_symbol_ref: bool,
    third_party_notices: &str,
    violations: &mut Vec<ProvenanceViolation>,
) {
    if prov.reviewed_by.trim().is_empty() {
        violations.push(ProvenanceViolation {
            location: location.to_owned(),
            message: "`provenance.reviewed_by` must be non-empty".to_owned(),
        });
    }
    if !is_iso_date(&prov.reviewed_on) {
        violations.push(ProvenanceViolation {
            location: location.to_owned(),
            message: format!(
                "`provenance.reviewed_on` (`{}`) must use ISO YYYY-MM-DD format",
                prov.reviewed_on
            ),
        });
    }
    if require_symbol_ref
        && prov
            .symbol_ref
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
    {
        violations.push(ProvenanceViolation {
            location: location.to_owned(),
            message: "schematic asset MUST declare non-empty `provenance.symbol_ref`".to_owned(),
        });
    }

    match prov.source {
        ProvenanceSource::Original => {
            if prov.origin.is_some()
                || prov.license.is_some()
                || prov.attribution.is_some()
                || prov.modified.is_some()
            {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: "original asset must not set third-party fields (`origin`, `license`, `attribution`, `modified`)".to_owned(),
                });
            }
        }
        ProvenanceSource::ThirdParty => {
            let origin = prov.origin.as_deref().unwrap_or("").trim();
            if origin.is_empty() {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: "third-party asset requires non-empty `provenance.origin`".to_owned(),
                });
            } else if !third_party_notices.contains(origin) {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: format!(
                        "third-party origin `{origin}` is missing a matching entry in THIRD_PARTY_NOTICES"
                    ),
                });
            }
            if prov.license.as_deref().is_none_or(|s| s.trim().is_empty()) {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: "third-party asset requires a non-empty SPDX `provenance.license`"
                        .to_owned(),
                });
            }
            if prov
                .attribution
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: "third-party asset requires non-empty `provenance.attribution`"
                        .to_owned(),
                });
            }
            if prov.modified.is_none() {
                violations.push(ProvenanceViolation {
                    location: location.to_owned(),
                    message: "third-party asset requires explicit boolean `provenance.modified`"
                        .to_owned(),
                });
            }
        }
    }
}

/// Runs repository-wide provenance and `THIRD_PARTY_NOTICES` verification.
pub fn run_provenance_check(
    workspace_root: &Path,
    assets_dir: &Path,
) -> Result<ProvenanceReport, ProvenanceError> {
    let notices_path = workspace_root.join("THIRD_PARTY_NOTICES");
    let notices_text =
        std::fs::read_to_string(&notices_path).map_err(|source| ProvenanceError::Io {
            path: notices_path.display().to_string(),
            source,
        })?;

    let mut violations = Vec::new();
    let mut checked_profiles = 0usize;
    let mut third_party_profiles = 0usize;
    let mut ml_restricted_profiles = 0usize;

    for (subdir, require_symbol_ref) in
        [("components", true), ("boards", false), ("screens", false)]
    {
        let dir = assets_dir.join(subdir);
        if !dir.is_dir() {
            continue;
        }
        let mut profiles = Vec::new();
        collect_profile_tomls(&dir, &mut profiles)?;
        profiles.sort();

        for profile_path in profiles {
            checked_profiles = checked_profiles.saturating_add(1);
            let text =
                std::fs::read_to_string(&profile_path).map_err(|source| ProvenanceError::Io {
                    path: profile_path.display().to_string(),
                    source,
                })?;
            let rel = profile_path
                .strip_prefix(workspace_root)
                .unwrap_or(&profile_path)
                .display()
                .to_string();
            match parse_provenance_str(&text) {
                Ok(prov) => {
                    if prov.source == ProvenanceSource::ThirdParty {
                        third_party_profiles = third_party_profiles.saturating_add(1);
                    }
                    if !prov.is_ml_corpus_allowed() {
                        ml_restricted_profiles = ml_restricted_profiles.saturating_add(1);
                    }
                    validate_provenance(
                        &rel,
                        &prov,
                        require_symbol_ref,
                        &notices_text,
                        &mut violations,
                    );
                }
                Err(err) => {
                    violations.push(ProvenanceViolation {
                        location: rel,
                        message: err.to_string(),
                    });
                }
            }
        }
    }

    // Slice 7b (`DESIGN.md` §5.1): validate runtime fonts (`assets/fonts/`) and
    // original UI icons (`assets/icons/` + `review.toml` render hashes).
    let mut counts = (
        checked_profiles,
        third_party_profiles,
        ml_restricted_profiles,
    );
    check_fonts_dir(
        workspace_root,
        assets_dir,
        &notices_text,
        &mut counts,
        &mut violations,
    )?;
    check_icons_dir(
        workspace_root,
        assets_dir,
        &notices_text,
        &mut counts,
        &mut violations,
    )?;
    let (checked_profiles, third_party_profiles, ml_restricted_profiles) = counts;

    if !violations.is_empty() {
        return Err(ProvenanceError::Violations(violations));
    }

    Ok(ProvenanceReport {
        checked_profiles,
        third_party_profiles,
        ml_restricted_profiles,
    })
}

fn check_fonts_dir(
    workspace_root: &Path,
    assets_dir: &Path,
    notices_text: &str,
    counts: &mut (usize, usize, usize),
    violations: &mut Vec<ProvenanceViolation>,
) -> Result<(), ProvenanceError> {
    let fonts_dir = assets_dir.join("fonts");
    if !fonts_dir.is_dir() {
        return Ok(());
    }
    let manifest_path = fonts_dir.join("provenance.toml");
    let rel = manifest_path
        .strip_prefix(workspace_root)
        .unwrap_or(&manifest_path)
        .display()
        .to_string();
    if !manifest_path.is_file() {
        violations.push(ProvenanceViolation {
            location: rel,
            message: "assets/fonts/ directory is missing required `provenance.toml`".to_owned(),
        });
        return Ok(());
    }
    counts.0 = counts.0.saturating_add(1);
    let text = std::fs::read_to_string(&manifest_path).map_err(|source| ProvenanceError::Io {
        path: manifest_path.display().to_string(),
        source,
    })?;
    let prov = match parse_provenance_str(&text) {
        Ok(prov) => prov,
        Err(err) => {
            violations.push(ProvenanceViolation {
                location: rel,
                message: err.to_string(),
            });
            return Ok(());
        }
    };
    if prov.source == ProvenanceSource::ThirdParty {
        counts.1 = counts.1.saturating_add(1);
    }
    if !prov.is_ml_corpus_allowed() {
        counts.2 = counts.2.saturating_add(1);
    }
    validate_provenance(&rel, &prov, false, notices_text, violations);

    let mut has_font = false;
    let mut has_license_file = false;
    let entries = std::fs::read_dir(&fonts_dir).map_err(|source| ProvenanceError::Io {
        path: fonts_dir.display().to_string(),
        source,
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|source| ProvenanceError::Io {
            path: fonts_dir.display().to_string(),
            source,
        })?;
        let path = entry.path();
        if let Some(ext) = path.extension().and_then(|s| s.to_str())
            && (ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf"))
        {
            has_font = true;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str())
            && (name == "OFL.txt" || name.starts_with("LICENSE"))
        {
            has_license_file = true;
        }
    }
    if !has_font {
        violations.push(ProvenanceViolation {
            location: rel.clone(),
            message: "assets/fonts/ contains no `.ttf` or `.otf` font files".to_owned(),
        });
    }
    if prov.source == ProvenanceSource::ThirdParty && !has_license_file {
        violations.push(ProvenanceViolation {
            location: rel,
            message: "third-party assets/fonts/ requires a bundled license text (e.g. `OFL.txt`)"
                .to_owned(),
        });
    }
    Ok(())
}

fn check_icons_dir(
    workspace_root: &Path,
    assets_dir: &Path,
    notices_text: &str,
    counts: &mut (usize, usize, usize),
    violations: &mut Vec<ProvenanceViolation>,
) -> Result<(), ProvenanceError> {
    let icons_dir = assets_dir.join("icons");
    if !icons_dir.is_dir() {
        return Ok(());
    }
    let manifest_path = icons_dir.join("provenance.toml");
    let rel_manifest = manifest_path
        .strip_prefix(workspace_root)
        .unwrap_or(&manifest_path)
        .display()
        .to_string();
    if !manifest_path.is_file() {
        violations.push(ProvenanceViolation {
            location: rel_manifest,
            message: "assets/icons/ directory is missing required `provenance.toml`".to_owned(),
        });
        return Ok(());
    }
    counts.0 = counts.0.saturating_add(1);
    let manifest_text =
        std::fs::read_to_string(&manifest_path).map_err(|source| ProvenanceError::Io {
            path: manifest_path.display().to_string(),
            source,
        })?;
    let icon_prov: IconProvenanceFile = match toml::from_str(&manifest_text) {
        Ok(parsed) => parsed,
        Err(err) => {
            violations.push(ProvenanceViolation {
                location: rel_manifest,
                message: format!("failed to parse UI icon provenance.toml: {err}"),
            });
            return Ok(());
        }
    };
    if icon_prov.provenance.source == ProvenanceSource::ThirdParty {
        counts.1 = counts.1.saturating_add(1);
    }
    if !icon_prov.provenance.is_ml_corpus_allowed() {
        counts.2 = counts.2.saturating_add(1);
    }
    validate_provenance(
        &rel_manifest,
        &icon_prov.provenance,
        false,
        notices_text,
        violations,
    );

    let mut declared = BTreeSet::new();
    for file in &icon_prov.files {
        if file.contains('/')
            || file.contains('\\')
            || file.contains("..")
            || !file.ends_with(".svg")
        {
            violations.push(ProvenanceViolation {
                location: rel_manifest.clone(),
                message: format!("invalid UI icon filename `{file}` in `files`"),
            });
            continue;
        }
        if !declared.insert(file.clone()) {
            violations.push(ProvenanceViolation {
                location: rel_manifest.clone(),
                message: format!("duplicate UI icon filename `{file}` in `files`"),
            });
        }
    }

    let mut on_disk = BTreeSet::new();
    let entries = std::fs::read_dir(&icons_dir).map_err(|source| ProvenanceError::Io {
        path: icons_dir.display().to_string(),
        source,
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|source| ProvenanceError::Io {
            path: icons_dir.display().to_string(),
            source,
        })?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("svg")
            && let Some(name) = path.file_name().and_then(|s| s.to_str())
        {
            on_disk.insert(name.to_owned());
        }
    }
    for missing in declared.difference(&on_disk) {
        violations.push(ProvenanceViolation {
            location: rel_manifest.clone(),
            message: format!("declared UI icon `{missing}` is missing from assets/icons/"),
        });
    }
    for unlisted in on_disk.difference(&declared) {
        violations.push(ProvenanceViolation {
            location: rel_manifest.clone(),
            message: format!(
                "unlisted UI icon `{unlisted}` in assets/icons/ is missing from `files`"
            ),
        });
    }

    let review_path = icons_dir.join("review.toml");
    let rel_review = review_path
        .strip_prefix(workspace_root)
        .unwrap_or(&review_path)
        .display()
        .to_string();
    let review: Option<IconReviewFile> = if review_path.is_file() {
        let review_text =
            std::fs::read_to_string(&review_path).map_err(|source| ProvenanceError::Io {
                path: review_path.display().to_string(),
                source,
            })?;
        match toml::from_str::<IconReviewFile>(&review_text) {
            Ok(parsed) => {
                if parsed.size_px == 0 {
                    violations.push(ProvenanceViolation {
                        location: rel_review.clone(),
                        message: "`size_px` in assets/icons/review.toml must be > 0".to_owned(),
                    });
                    None
                } else {
                    Some(parsed)
                }
            }
            Err(err) => {
                violations.push(ProvenanceViolation {
                    location: rel_review.clone(),
                    message: format!("failed to parse assets/icons/review.toml: {err}"),
                });
                None
            }
        }
    } else {
        violations.push(ProvenanceViolation {
            location: rel_review.clone(),
            message: "assets/icons/ is missing required `review.toml` render-hash file".to_owned(),
        });
        None
    };

    if let Some(rev) = &review {
        let reviewed_keys: BTreeSet<String> = rev.renders.keys().cloned().collect();
        for missing in declared.difference(&reviewed_keys) {
            violations.push(ProvenanceViolation {
                location: rel_review.clone(),
                message: format!("UI icon `{missing}` is missing a render hash in review.toml"),
            });
        }
        for extra in reviewed_keys.difference(&declared) {
            violations.push(ProvenanceViolation {
                location: rel_review.clone(),
                message: format!("review.toml lists unknown UI icon `{extra}`"),
            });
        }
    }

    for name in &on_disk {
        let svg_path = icons_dir.join(name);
        let rel_svg = svg_path
            .strip_prefix(workspace_root)
            .unwrap_or(&svg_path)
            .display()
            .to_string();
        let svg = std::fs::read_to_string(&svg_path).map_err(|source| ProvenanceError::Io {
            path: svg_path.display().to_string(),
            source,
        })?;
        check_icon_svg_sanitized(&rel_svg, &svg, violations);
        if let Some(rev) = &review
            && let Some(expected_hash) = rev.renders.get(name)
        {
            match raster_icon_sha256(&svg, rev.size_px) {
                Some(actual) => {
                    if !actual.eq_ignore_ascii_case(expected_hash) {
                        violations.push(ProvenanceViolation {
                            location: rel_svg,
                            message: format!(
                                "UI icon render hash mismatch (expected {expected_hash}, got {actual})"
                            ),
                        });
                    }
                }
                None => {
                    violations.push(ProvenanceViolation {
                        location: rel_svg,
                        message: "failed to rasterize UI icon SVG via usvg/resvg".to_owned(),
                    });
                }
            }
        }
    }
    Ok(())
}

fn check_icon_svg_sanitized(location: &str, svg: &str, violations: &mut Vec<ProvenanceViolation>) {
    let lower = svg.to_ascii_lowercase();
    for forbidden in [
        "<script",
        "<foreignobject",
        "javascript:",
        "href=\"http",
        "href='http",
        "url(http",
        "onload=",
        "onclick=",
        "onerror=",
    ] {
        if lower.contains(forbidden) {
            violations.push(ProvenanceViolation {
                location: location.to_owned(),
                message: format!("UI icon SVG contains forbidden unsanitized token `{forbidden}`"),
            });
        }
    }
}

fn raster_icon_sha256(svg: &str, px: u32) -> Option<String> {
    let colored = svg.replace("currentColor", "white");
    let tree = usvg::Tree::from_str(&colored, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let width = size.width();
    let height = size.height();
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let side = px.max(1);
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let scale = f32::from(u16::try_from(side).unwrap_or(u16::MAX));
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale / width, scale / height),
        &mut pixmap.as_mut(),
    );
    let mut hasher = sha2::Sha256::new();
    hasher.update(pixmap.data());
    Some(hex::encode(hasher.finalize()))
}

fn collect_profile_tomls(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ProvenanceError> {
    let entries = std::fs::read_dir(dir).map_err(|source| ProvenanceError::Io {
        path: dir.display().to_string(),
        source,
    })?;
    for entry_res in entries {
        let entry = entry_res.map_err(|source| ProvenanceError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_profile_tomls(&path, out)?;
        } else if path.file_name().and_then(|s| s.to_str()) == Some("profile.toml") {
            out.push(path);
        }
    }
    Ok(())
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 {
        return false;
    }
    let digits_ok = b
        .get(0..4)
        .is_some_and(|y| y.iter().all(u8::is_ascii_digit))
        && b.get(4) == Some(&b'-')
        && b.get(5..7)
            .is_some_and(|m| m.iter().all(u8::is_ascii_digit))
        && b.get(7) == Some(&b'-')
        && b.get(8..10)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    if !digits_ok {
        return false;
    }
    let month: u32 = s.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
    let day: u32 = s.get(8..10).and_then(|d| d.parse().ok()).unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn accepts_original_component_provenance() {
        let prov = parse_provenance_str(
            r#"
[provenance]
source = "original"
symbol_ref = "IEC 60617-S00669"
reviewed_by = "caio"
reviewed_on = "2026-11-23"
ml_restricted = false
"#,
        )
        .unwrap();
        assert!(prov.is_ml_corpus_allowed());
        let mut violations = Vec::new();
        validate_provenance(
            "assets/components/led/profile.toml",
            &prov,
            true,
            "",
            &mut violations,
        );
        assert!(violations.is_empty(), "{violations:?}");
    }

    #[test]
    fn rejects_original_with_third_party_fields_or_missing_symbol_ref() {
        let prov = parse_provenance_str(
            r#"
[provenance]
source = "original"
reviewed_by = "caio"
reviewed_on = "2026-11-23"
ml_restricted = false
license = "MIT"
"#,
        )
        .unwrap();
        let mut violations = Vec::new();
        validate_provenance("comp", &prov, true, "", &mut violations);
        assert_eq!(violations.len(), 2);
    }

    #[test]
    fn enforces_third_party_fields_notices_and_ml_exclusion() {
        let prov = parse_provenance_str(
            r#"
[provenance]
source = "third-party"
symbol_ref = "IEC 60617-S00213"
reviewed_by = "caio"
reviewed_on = "2026-11-23"
ml_restricted = true
origin = "Example Open Symbols v1.2"
license = "CC-BY-4.0"
attribution = "Copyright Example Contributors"
modified = true
"#,
        )
        .unwrap();
        assert!(!prov.is_ml_corpus_allowed());

        // Missing notice fails
        let mut v_missing = Vec::new();
        validate_provenance("comp", &prov, true, "no notices", &mut v_missing);
        assert_eq!(v_missing.len(), 1);
        assert!(v_missing[0].message.contains("THIRD_PARTY_NOTICES"));

        // Present notice passes
        let mut v_ok = Vec::new();
        validate_provenance(
            "comp",
            &prov,
            true,
            "Example Open Symbols v1.2 — CC-BY-4.0",
            &mut v_ok,
        );
        assert!(v_ok.is_empty());
    }

    #[test]
    fn rejects_unknown_provenance_field() {
        let err = parse_provenance_str(
            r#"
[provenance]
source = "original"
reviewed_by = "caio"
reviewed_on = "2026-11-23"
ml_restricted = false
rogue_field = 123
"#,
        )
        .unwrap_err();
        assert!(matches!(err, ProvenanceError::Toml(_)));
    }

    #[test]
    fn repo_scan_verifies_third_party_notices_and_component_profiles() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("THIRD_PARTY_NOTICES"), "# Notices\n").unwrap();
        std::fs::create_dir_all(dir.path().join("assets/components/led")).unwrap();
        std::fs::write(
            dir.path().join("assets/components/led/profile.toml"),
            r#"
[provenance]
source = "original"
symbol_ref = "IEC 60617-S00669"
reviewed_by = "caio"
reviewed_on = "2026-11-23"
ml_restricted = false
"#,
        )
        .unwrap();

        let report = run_provenance_check(dir.path(), &dir.path().join("assets")).unwrap();
        assert_eq!(report.checked_profiles, 1);
        assert_eq!(report.third_party_profiles, 0);
        assert_eq!(report.ml_restricted_profiles, 0);
    }

    #[test]
    fn repo_scan_verifies_third_party_fonts_and_catches_missing_notice() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("assets/fonts")).unwrap();
        std::fs::write(dir.path().join("assets/fonts/OFL.txt"), "SIL OFL 1.1\n").unwrap();
        std::fs::write(
            dir.path().join("assets/fonts/Demo.ttf"),
            b"\x00\x01\x00\x00",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("assets/fonts/provenance.toml"),
            r#"
[provenance]
source = "third-party"
reviewed_by = "caio"
reviewed_on = "2026-11-27"
ml_restricted = false
origin = "https://example.invalid/demo-font"
license = "SIL Open Font License 1.1"
attribution = "Demo Font Authors"
modified = false
"#,
        )
        .unwrap();

        std::fs::write(dir.path().join("THIRD_PARTY_NOTICES"), "# Empty\n").unwrap();
        let err = run_provenance_check(dir.path(), &dir.path().join("assets")).unwrap_err();
        assert!(matches!(err, ProvenanceError::Violations(_)));

        std::fs::write(
            dir.path().join("THIRD_PARTY_NOTICES"),
            "Origin: https://example.invalid/demo-font\n",
        )
        .unwrap();
        let ok = run_provenance_check(dir.path(), &dir.path().join("assets")).unwrap();
        assert_eq!(ok.checked_profiles, 1);
        assert_eq!(ok.third_party_profiles, 1);
    }

    #[test]
    fn repo_scan_verifies_icon_provenance_sanitization_and_review_hashes() {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("THIRD_PARTY_NOTICES"), "# Notices\n").unwrap();
        std::fs::create_dir_all(dir.path().join("assets/icons")).unwrap();
        let svg = r#"<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" fill="currentColor"/></svg>"#;
        std::fs::write(dir.path().join("assets/icons/demo.svg"), svg).unwrap();
        let digest = raster_icon_sha256(svg, 24).unwrap();
        std::fs::write(
            dir.path().join("assets/icons/provenance.toml"),
            r#"
files = ["demo.svg"]

[provenance]
source = "original"
reviewed_by = "caio"
reviewed_on = "2026-11-27"
ml_restricted = false
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("assets/icons/review.toml"),
            format!("size_px = 24\n\n[renders]\n\"demo.svg\" = \"{digest}\"\n"),
        )
        .unwrap();

        let ok = run_provenance_check(dir.path(), &dir.path().join("assets")).unwrap();
        assert_eq!(ok.checked_profiles, 1);

        // Tampering with the SVG breaks the review render hash.
        std::fs::write(
            dir.path().join("assets/icons/demo.svg"),
            r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8" fill="currentColor"/></svg>"#,
        )
        .unwrap();
        let err = run_provenance_check(dir.path(), &dir.path().join("assets")).unwrap_err();
        assert!(matches!(err, ProvenanceError::Violations(_)));
    }

    #[test]
    fn live_repo_assets_pass_extended_provenance_check() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let report = run_provenance_check(&root, &root.join("assets")).unwrap();
        assert!(report.checked_profiles >= 18);
        assert_eq!(report.third_party_profiles, 1);
        assert_eq!(report.ml_restricted_profiles, 0);
    }
}
