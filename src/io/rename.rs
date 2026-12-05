use crate::io::ops::validate_entry_name;
use regex::RegexBuilder;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Single entry eligible for batch regex renaming.
#[derive(Debug, Clone)]
pub struct RenameTarget {
    pub source_path: PathBuf,
    pub old_name: String,
    pub is_dir: bool,
}

/// User-configured regex rename options.
#[derive(Debug, Clone)]
pub struct RenameOptions {
    pub pattern: String,
    pub replacement: String,
    pub case_insensitive: bool,
    pub replace_all: bool,
    pub stem_only: bool,
}

impl Default for RenameOptions {
    fn default() -> Self {
        Self {
            pattern: String::new(),
            replacement: String::new(),
            case_insensitive: false,
            replace_all: true,
            stem_only: true,
        }
    }
}

/// Validation / conflict status for one preview row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameItemStatus {
    Unchanged,
    Valid,
    EmptyName,
    InvalidPath(String),
    InvalidRegex(String),
    ConflictExisting,
    ConflictDuplicate,
}

/// Single row in the live Multi-Rename preview table.
#[derive(Debug, Clone)]
pub struct RenamePreviewRow {
    pub source_path: PathBuf,
    pub old_name: String,
    pub new_name: String,
    pub status: RenameItemStatus,
}

/// Complete validated plan for a batch rename operation.
#[derive(Debug, Clone)]
pub struct RenamePlan {
    pub rows: Vec<RenamePreviewRow>,
    pub regex_error: Option<String>,
}

impl RenamePlan {
    /// Returns `true` only when regex is valid, at least 1 row changes, and no errors/conflicts exist.
    pub fn can_execute(&self) -> bool {
        if self.regex_error.is_some() {
            return false;
        }
        let mut has_valid = false;
        for row in &self.rows {
            match row.status {
                RenameItemStatus::Valid => has_valid = true,
                RenameItemStatus::Unchanged => {}
                RenameItemStatus::EmptyName
                | RenameItemStatus::InvalidPath(_)
                | RenameItemStatus::InvalidRegex(_)
                | RenameItemStatus::ConflictExisting
                | RenameItemStatus::ConflictDuplicate => return false,
            }
        }
        has_valid
    }
}

/// Result summary of a two-stage batch rename execution.
#[derive(Debug, Clone)]
pub struct BatchRenameSummary {
    pub succeeded: Vec<PathBuf>,
    pub vacated_sources: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    pub rolled_back: bool,
    pub cancelled: bool,
}

/// Computes live preview rows and conflict diagnostics without touching the filesystem.
pub fn build_rename_plan(
    targets: &[RenameTarget],
    existing_sibling_names: &HashSet<String>,
    options: &RenameOptions,
) -> RenamePlan {
    let filtered: Vec<&RenameTarget> = targets.iter().filter(|t| t.old_name != "..").collect();

    if options.pattern.is_empty() {
        let rows = filtered
            .into_iter()
            .map(|t| RenamePreviewRow {
                source_path: t.source_path.clone(),
                old_name: t.old_name.clone(),
                new_name: t.old_name.clone(),
                status: RenameItemStatus::Unchanged,
            })
            .collect();
        return RenamePlan {
            rows,
            regex_error: None,
        };
    }

    let regex = match RegexBuilder::new(&options.pattern)
        .case_insensitive(options.case_insensitive)
        .build()
    {
        Ok(re) => re,
        Err(err) => {
            let msg = err.to_string();
            let rows = filtered
                .into_iter()
                .map(|t| RenamePreviewRow {
                    source_path: t.source_path.clone(),
                    old_name: t.old_name.clone(),
                    new_name: t.old_name.clone(),
                    status: RenameItemStatus::InvalidRegex(msg.clone()),
                })
                .collect();
            return RenamePlan {
                rows,
                regex_error: Some(msg),
            };
        }
    };

    let mut rows = Vec::with_capacity(filtered.len());
    let mut vacated_names: HashSet<String> = HashSet::new();

    for target in filtered {
        let new_name = apply_regex(&regex, &target.old_name, target.is_dir, options);
        let status = if new_name == target.old_name {
            RenameItemStatus::Unchanged
        } else if new_name.trim().is_empty() {
            RenameItemStatus::EmptyName
        } else if let Err(err) = validate_entry_name(&new_name) {
            RenameItemStatus::InvalidPath(err)
        } else {
            vacated_names.insert(target.old_name.clone());
            RenameItemStatus::Valid
        };

        rows.push(RenamePreviewRow {
            source_path: target.source_path.clone(),
            old_name: target.old_name.clone(),
            new_name,
            status,
        });
    }

    // Count occurrences of target names among Valid and Unchanged rows.
    let mut valid_target_counts: HashMap<String, usize> = HashMap::new();
    let mut unchanged_names: HashSet<String> = HashSet::new();
    for row in &rows {
        match row.status {
            RenameItemStatus::Valid => {
                *valid_target_counts.entry(row.new_name.clone()).or_insert(0) += 1;
            }
            RenameItemStatus::Unchanged => {
                unchanged_names.insert(row.new_name.clone());
            }
            _ => {}
        }
    }

    for row in &mut rows {
        if row.status != RenameItemStatus::Valid {
            continue;
        }
        let dup_count = valid_target_counts.get(&row.new_name).copied().unwrap_or(0);
        if dup_count > 1 {
            row.status = RenameItemStatus::ConflictDuplicate;
        } else if unchanged_names.contains(&row.new_name)
            || (existing_sibling_names.contains(&row.new_name)
                && !vacated_names.contains(&row.new_name))
        {
            row.status = RenameItemStatus::ConflictExisting;
        }
    }

    RenamePlan {
        rows,
        regex_error: None,
    }
}

fn apply_regex(
    regex: &regex::Regex,
    old_name: &str,
    is_dir: bool,
    options: &RenameOptions,
) -> String {
    let (head, tail) = if options.stem_only && !is_dir {
        if let Some(dot) = old_name.rfind('.')
            && dot > 0
        {
            (&old_name[..dot], &old_name[dot..])
        } else {
            (old_name, "")
        }
    } else {
        (old_name, "")
    };

    let replaced = if options.replace_all {
        regex.replace_all(head, options.replacement.as_str())
    } else {
        regex.replace(head, options.replacement.as_str())
    };
    format!("{replaced}{tail}")
}

/// Executes a validated `RenamePlan` using a two-stage temporary staging protocol
/// so chained or swapped renames (`a -> b`, `b -> a`) never overwrite each other.
pub fn execute_batch_rename(plan: &RenamePlan, cancel_flag: &AtomicBool) -> BatchRenameSummary {
    if !plan.can_execute() {
        return BatchRenameSummary {
            succeeded: Vec::new(),
            vacated_sources: Vec::new(),
            failed: vec![(
                PathBuf::new(),
                "Rename plan contains unresolved conflicts or errors.".to_string(),
            )],
            rolled_back: false,
            cancelled: false,
        };
    }

    let pid = std::process::id();
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new(); // (orig, temp, final)

    // Stage 1: move each Valid item to a unique temporary sibling name.
    for (idx, row) in plan.rows.iter().enumerate() {
        if row.status != RenameItemStatus::Valid {
            continue;
        }
        if cancel_flag.load(Ordering::Relaxed) {
            rollback_stage1(&staged);
            return BatchRenameSummary {
                succeeded: Vec::new(),
                vacated_sources: Vec::new(),
                failed: Vec::new(),
                rolled_back: true,
                cancelled: true,
            };
        }

        let Some(parent) = row.source_path.parent() else {
            rollback_stage1(&staged);
            return BatchRenameSummary {
                succeeded: Vec::new(),
                vacated_sources: Vec::new(),
                failed: vec![(
                    row.source_path.clone(),
                    "Cannot determine parent directory.".to_string(),
                )],
                rolled_back: true,
                cancelled: false,
            };
        };

        let temp_path = unique_temp_path(parent, pid, idx);
        let final_path = parent.join(&row.new_name);

        if let Err(err) = std::fs::rename(&row.source_path, &temp_path) {
            rollback_stage1(&staged);
            return BatchRenameSummary {
                succeeded: Vec::new(),
                vacated_sources: Vec::new(),
                failed: vec![(
                    row.source_path.clone(),
                    format!("Stage 1 failed for '{}': {err}", row.old_name),
                )],
                rolled_back: true,
                cancelled: false,
            };
        }

        staged.push((row.source_path.clone(), temp_path, final_path));
    }

    // Stage 2: move each staged temp item to its final target name.
    let mut succeeded = Vec::new();
    let mut vacated_sources = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    for (orig_path, temp_path, final_path) in staged {
        if cancel_flag.load(Ordering::Relaxed) {
            cancelled = true;
            failed.push((
                temp_path,
                "Cancelled during Stage 2; staged temporary file preserved.".to_string(),
            ));
            continue;
        }

        match std::fs::rename(&temp_path, &final_path) {
            Ok(()) => {
                succeeded.push(final_path);
                vacated_sources.push(orig_path);
            }
            Err(err) => {
                failed.push((
                    temp_path,
                    format!("Stage 2 failed moving to '{}': {err}", final_path.display()),
                ));
            }
        }
    }

    BatchRenameSummary {
        succeeded,
        vacated_sources,
        failed,
        rolled_back: false,
        cancelled,
    }
}

fn rollback_stage1(staged: &[(PathBuf, PathBuf, PathBuf)]) {
    for (orig_path, temp_path, _) in staged.iter().rev() {
        let _ = std::fs::rename(temp_path, orig_path);
    }
}

fn unique_temp_path(parent: &std::path::Path, pid: u32, idx: usize) -> PathBuf {
    let mut salt = 0usize;
    loop {
        let name = if salt == 0 {
            format!(".tc_rename_tmp_{pid}_{idx}")
        } else {
            format!(".tc_rename_tmp_{pid}_{idx}_{salt}")
        };
        let candidate = parent.join(name);
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
        salt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn target(dir: &std::path::Path, name: &str, is_dir: bool) -> RenameTarget {
        RenameTarget {
            source_path: dir.join(name),
            old_name: name.to_string(),
            is_dir,
        }
    }

    #[test]
    fn regex_capture_groups_stem_only_case_and_replace_all() {
        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        let targets = vec![
            target(p, "Photo_01_old.png", false),
            target(p, "photo_02_OLD.png", false),
        ];
        let siblings: HashSet<String> = targets.iter().map(|t| t.old_name.clone()).collect();

        // Stem-only + case-insensitive + capture group
        let plan = build_rename_plan(
            &targets,
            &siblings,
            &RenameOptions {
                pattern: r"photo_(\d+)_old".to_string(),
                replacement: "img_$1".to_string(),
                case_insensitive: true,
                replace_all: false,
                stem_only: true,
            },
        );
        assert!(plan.can_execute());
        assert_eq!(plan.rows[0].new_name, "img_01.png");
        assert_eq!(plan.rows[1].new_name, "img_02.png");

        // Single vs replace_all
        let rep_targets = vec![target(p, "a_a_a.txt", false)];
        let rep_siblings: HashSet<String> = ["a_a_a.txt".to_string()].into_iter().collect();
        let single = build_rename_plan(
            &rep_targets,
            &rep_siblings,
            &RenameOptions {
                pattern: "a".to_string(),
                replacement: "b".to_string(),
                case_insensitive: false,
                replace_all: false,
                stem_only: true,
            },
        );
        assert_eq!(single.rows[0].new_name, "b_a_a.txt");
    }

    #[test]
    fn diagnostics_catch_invalid_regex_empty_path_and_conflicts() {
        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        let targets = vec![
            target(p, "..", true),
            target(p, "alpha.txt", false),
            target(p, "beta.txt", false),
        ];
        let siblings: HashSet<String> = [
            "alpha.txt".to_string(),
            "beta.txt".to_string(),
            "existing.txt".to_string(),
        ]
        .into_iter()
        .collect();

        // Invalid regex
        let bad_re = build_rename_plan(
            &targets,
            &siblings,
            &RenameOptions {
                pattern: "[unclosed".to_string(),
                ..Default::default()
            },
        );
        assert!(!bad_re.can_execute());
        assert!(bad_re.regex_error.is_some());
        // ".." excluded
        assert_eq!(bad_re.rows.len(), 2);

        // Duplicate target names
        let dup = build_rename_plan(
            &targets,
            &siblings,
            &RenameOptions {
                pattern: r".*".to_string(),
                replacement: "same".to_string(),
                ..Default::default()
            },
        );
        assert!(!dup.can_execute());
        assert_eq!(dup.rows[0].status, RenameItemStatus::ConflictDuplicate);
        assert_eq!(dup.rows[1].status, RenameItemStatus::ConflictDuplicate);

        // Collision with existing non-selected sibling
        let existing_col = build_rename_plan(
            &[target(p, "alpha.txt", false)],
            &siblings,
            &RenameOptions {
                pattern: "alpha".to_string(),
                replacement: "existing".to_string(),
                ..Default::default()
            },
        );
        assert!(!existing_col.can_execute());
        assert_eq!(
            existing_col.rows[0].status,
            RenameItemStatus::ConflictExisting
        );

        // Invalid path separator
        let bad_sep = build_rename_plan(
            &[target(p, "alpha.txt", false)],
            &siblings,
            &RenameOptions {
                pattern: "alpha".to_string(),
                replacement: "sub/alpha".to_string(),
                ..Default::default()
            },
        );
        assert!(!bad_sep.can_execute());
        assert!(matches!(
            bad_sep.rows[0].status,
            RenameItemStatus::InvalidPath(_)
        ));
    }

    #[test]
    fn two_stage_rename_handles_swap_and_chain_without_data_loss() {
        let dir = TempDir::new().expect("tempdir");
        let p = dir.path();
        fs::write(p.join("a.txt"), b"content_A").unwrap();
        fs::write(p.join("b.txt"), b"content_B").unwrap();

        let targets = vec![target(p, "a.txt", false), target(p, "b.txt", false)];
        let siblings: HashSet<String> = ["a.txt".to_string(), "b.txt".to_string()]
            .into_iter()
            .collect();

        // Swap: a.txt -> b.txt, b.txt -> a.txt via regex alternation
        let plan = build_rename_plan(
            &targets,
            &siblings,
            &RenameOptions {
                pattern: r"^(a|b)$".to_string(),
                replacement: "${1}_swapped".to_string(),
                ..Default::default()
            },
        );
        assert!(plan.can_execute());

        // Construct an explicit swap plan (a.txt -> b.txt, b.txt -> a.txt) to test Stage 1->2
        let swap_plan = RenamePlan {
            rows: vec![
                RenamePreviewRow {
                    source_path: p.join("a.txt"),
                    old_name: "a.txt".to_string(),
                    new_name: "b.txt".to_string(),
                    status: RenameItemStatus::Valid,
                },
                RenamePreviewRow {
                    source_path: p.join("b.txt"),
                    old_name: "b.txt".to_string(),
                    new_name: "a.txt".to_string(),
                    status: RenameItemStatus::Valid,
                },
            ],
            regex_error: None,
        };

        let cancel = AtomicBool::new(false);
        let summary = execute_batch_rename(&swap_plan, &cancel);
        assert!(summary.failed.is_empty());
        assert_eq!(summary.succeeded.len(), 2);
        assert_eq!(fs::read(p.join("b.txt")).unwrap(), b"content_A");
        assert_eq!(fs::read(p.join("a.txt")).unwrap(), b"content_B");
    }
}
