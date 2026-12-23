//! One-time import of the pre-v2.5 `MEMORY.md` stores.
//!
//! The old files are read without modification and left in place. Each
//! source is imported once; the run is recorded in `migrations.json` so it
//! does not repeat. Imported entries keep their `mem_` ids, tags and
//! `supersedes` links, so a repeated import can never duplicate them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::entry::{
    Entry, EntryScope, EntryStatus, EntryType, Provenance, Surface, is_valid_tag, normalize_body,
    now_utc,
};
use super::{EntryStore, MAX_SUMMARY_CHARS, ProjectId, write_private_file};
use crate::{MemoryRecord, MemoryScope, MemorySet, read_records_read_only};

const MIGRATIONS_FILE: &str = "migrations.json";
const MIGRATIONS_VERSION: u32 = 1;
const MAX_MIGRATIONS_BYTES: u64 = 256 * 1024;

/// One legacy file to import, and where its entries go.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LegacySource {
    /// The old `MEMORY.md` path.
    pub path: PathBuf,
    /// The scope the old file was written with.
    pub legacy_scope: MemoryScope,
    /// The new area its entries are imported into.
    pub target: EntryScope,
}

/// What one migration run did. Counts only; no entry text.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MigrationReport {
    /// Sources imported in this run.
    pub sources_imported: usize,
    /// Sources skipped because an earlier run already imported them.
    pub sources_already_done: usize,
    /// Sources with no file on disk (not recorded, so a later run retries).
    pub sources_missing: usize,
    /// Sources that could not be read; not recorded, so a later run retries.
    pub sources_failed: usize,
    /// Entries written to the new store.
    pub imported: usize,
    /// Entries already present with the same id.
    pub already_present: usize,
    /// Entries refused by validation, for example by the secret scanner.
    pub refused: usize,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct MigrationLog {
    version: u32,
    sources: BTreeMap<String, MigrationRecord>,
}

#[derive(Debug, Deserialize, Serialize)]
struct MigrationRecord {
    target: String,
    imported: usize,
    refused: usize,
    at: String,
}

impl EntryStore {
    /// Imports the user and project files of a pre-v2.5 [`MemorySet`]:
    /// user memory into the global area, project memory into `project`.
    ///
    /// # Errors
    ///
    /// Returns an error only when the migration record cannot be saved.
    /// Unreadable sources and refused entries are counted in the report.
    pub fn migrate_memory_set(
        &self,
        set: &MemorySet,
        project: &ProjectId,
    ) -> Result<MigrationReport> {
        self.migrate_legacy(&[
            LegacySource {
                path: set.user.path().to_path_buf(),
                legacy_scope: MemoryScope::User,
                target: EntryScope::Global,
            },
            LegacySource {
                path: set.project.path().to_path_buf(),
                legacy_scope: MemoryScope::Project,
                target: EntryScope::Project(project.clone()),
            },
        ])
    }

    /// Imports each legacy source once. Old files are never modified.
    ///
    /// User-scope records become `preference` entries and project-scope
    /// records become `fact` entries, with `writer: user`,
    /// `surface: legacy`. Records longer than a summary keep their full text
    /// as the body.
    ///
    /// # Errors
    ///
    /// Returns an error only when the migration record cannot be saved.
    pub fn migrate_legacy(&self, sources: &[LegacySource]) -> Result<MigrationReport> {
        let mut log = self.load_migration_log();
        let mut report = MigrationReport::default();
        let mut changed = false;
        for source in sources {
            let key = source_key(source);
            if log.sources.contains_key(&key) {
                report.sources_already_done += 1;
                continue;
            }
            let records = match read_records_read_only(&source.path, source.legacy_scope) {
                Ok(Some(records)) => records,
                Ok(None) => {
                    report.sources_missing += 1;
                    continue;
                }
                Err(_) => {
                    report.sources_failed += 1;
                    continue;
                }
            };
            let (imported, refused) = self.import_records(&records, &source.target, &mut report);
            log.sources.insert(
                key,
                MigrationRecord {
                    target: source.target.to_string(),
                    imported,
                    refused,
                    at: super::entry::format_time(now_utc()),
                },
            );
            report.sources_imported += 1;
            changed = true;
        }
        if changed {
            log.version = MIGRATIONS_VERSION;
            let json = serde_json::to_vec_pretty(&log)?;
            write_private_file(&self.root.join(MIGRATIONS_FILE), &json, true)
                .context("failed to record the memory migration")?;
            self.refresh_index();
        }
        Ok(report)
    }

    /// Writes each record as an entry. Returns `(imported, refused)` for
    /// this source and adds to the running report.
    fn import_records(
        &self,
        records: &[MemoryRecord],
        target: &EntryScope,
        report: &mut MigrationReport,
    ) -> (usize, usize) {
        let superseded_by = records
            .iter()
            .filter_map(|record| Some((record.supersedes.clone()?, record.id.clone())))
            .collect::<BTreeMap<_, _>>();
        let (mut imported, mut refused) = (0, 0);
        for record in records {
            let entry = convert_record(record, target, superseded_by.get(&record.id));
            let path = self.entry_path(&entry);
            if path.exists() {
                report.already_present += 1;
                continue;
            }
            match self.write_new(&path, &entry) {
                Ok(()) => imported += 1,
                Err(_) => refused += 1,
            }
        }
        report.imported += imported;
        report.refused += refused;
        (imported, refused)
    }

    fn load_migration_log(&self) -> MigrationLog {
        let path = self.root.join(MIGRATIONS_FILE);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return MigrationLog::default();
        };
        if !metadata.file_type().is_file() || metadata.len() > MAX_MIGRATIONS_BYTES {
            return MigrationLog::default();
        }
        fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
}

/// Identifies a source by a digest of its path and target, so the record
/// does not depend on the path text staying printable.
fn source_key(source: &LegacySource) -> String {
    let path = fs::canonicalize(&source.path).unwrap_or_else(|_| source.path.clone());
    let digest = Sha256::digest(
        format!(
            "legacy-memory-v1\0{}\0{}",
            path.to_string_lossy(),
            source.target
        )
        .as_bytes(),
    );
    format!("legacy-v1:{}", &format!("{digest:x}")[..24])
}

fn convert_record(
    record: &MemoryRecord,
    target: &EntryScope,
    superseded_by: Option<&String>,
) -> Entry {
    let (summary, body) = split_content(&record.content);
    let status = if record.retirement.is_some() {
        EntryStatus::Retired
    } else if superseded_by.is_some() {
        EntryStatus::Superseded
    } else {
        EntryStatus::Active
    };
    let mut tags = record
        .tags
        .iter()
        .filter(|tag| is_valid_tag(tag))
        .cloned()
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    tags.retain(|tag| seen.insert(tag.to_ascii_lowercase()));
    let created = time_from_ms(record.created_at_unix_ms);
    Entry {
        id: record.id.clone(),
        entry_type: match record.scope {
            MemoryScope::User => EntryType::Preference,
            MemoryScope::Project => EntryType::Fact,
        },
        scope: target.clone(),
        status,
        summary,
        body,
        tags,
        links: Vec::new(),
        pinned: false,
        supersedes: record.supersedes.clone(),
        superseded_by: if status == EntryStatus::Superseded {
            superseded_by.cloned()
        } else {
            None
        },
        provenance: Provenance::user(Surface::Legacy),
        created,
        updated: time_from_ms(record.updated_at_unix_ms).max(created),
    }
}

/// Short records become the summary alone; longer ones get a truncated
/// summary and keep the full text as the body.
fn split_content(content: &str) -> (String, String) {
    let content = content.trim();
    if content.chars().count() <= MAX_SUMMARY_CHARS {
        return (content.to_owned(), String::new());
    }
    let cut = content
        .char_indices()
        .nth(MAX_SUMMARY_CHARS - 1)
        .map_or(content.len(), |(index, _)| index);
    let summary = format!("{}…", content[..cut].trim_end());
    (summary, normalize_body(content))
}

fn time_from_ms(ms: u64) -> DateTime<Utc> {
    i64::try_from(ms / 1000)
        .ok()
        .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
        .unwrap_or_default()
}
