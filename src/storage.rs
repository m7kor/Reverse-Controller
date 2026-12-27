//! Replace persistent files only after their complete contents reach disk.
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStrExt;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Win32 file APIs do not reliably accept long, unprefixed DOS paths. Rust's
/// canonicalize returns a native extended-length absolute parent path, and
/// appending the filename also works when the destination does not exist yet.
/// Using the same conversion for source and destination avoids failing in
/// deeply nested profile, test and installation folders.
pub(crate) fn read_to_string_bounded(path: &Path, max_bytes: u64) -> io::Result<String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file {} exceeds maximum size ({len} > {max_bytes} bytes)",
                path.display()
            ),
        ));
    }
    let mut buf = String::with_capacity((len as usize).min(max_bytes as usize));
    let mut limited = file.take(max_bytes.saturating_add(1));
    limited.read_to_string(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file {} exceeds maximum size ({max_bytes} bytes)",
                path.display()
            ),
        ));
    }
    Ok(buf)
}

pub(crate) fn wide_absolute_path(path: &Path) -> io::Result<Vec<u16>> {
    let filename = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing filename"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canonical_parent = std::fs::canonicalize(parent)?;
    Ok(canonical_parent
        .join(filename)
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect())
}

#[derive(Serialize, Deserialize)]
struct InstallJournalEntry {
    path: PathBuf,
    backup: String,
    existed: bool,
}

/// An interrupted recursive delete must never turn a completed recovery
/// transaction into an incomplete one. First atomically rename the journal
/// out of the recovery namespace; a partially deleted retired directory is
/// then garbage only, never a recovery instruction on the next startup.
fn retire_install_recovery(recovery: &Path) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = recovery
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing recovery parent"))?;
    let retired = loop {
        let candidate = parent.join(format!(
            ".install-cleanup-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        if candidate.exists() {
            continue;
        }
        // Same parent and filesystem: rename is atomic on Windows.
        std::fs::rename(recovery, &candidate)?;
        break candidate;
    };
    // Harmless if another process temporarily holds a file open: the next
    // transaction can finish cleanup without ever trying to roll it back.
    let _ = std::fs::remove_dir_all(retired);
    Ok(())
}

/// Restore an interrupted multi-file install before attempting another one.
/// A journal is published only after every backup was durably staged.
/// A committed marker distinguishes a completed install from one that
/// crashed after copying its last file.
#[cfg(test)]
pub fn recover_pending_install_files(parent: &Path) -> io::Result<()> {
    recover_pending_install_files_with(parent, |_| {
        Err(io::Error::other(
            "interrupted installation has registration metadata that must be restored",
        ))
    })
}

/// Restore file backups and their associated registration/shortcut snapshot.
/// The recovery directory remains intact until both parts have succeeded.
pub fn recover_pending_install_files_with(
    parent: &Path,
    restore_metadata: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    if !parent.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(parent)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(".install-cleanup-") {
            // Garbage left behind by an interrupted deletion cannot contain
            // any recoverable user state; never interpret its journal.
            let _ = std::fs::remove_dir_all(entry.path());
            continue;
        }
        if !name.starts_with(".install-recovery-") {
            continue;
        }
        let recovery = entry.path();
        if recovery.join("committed").exists() {
            retire_install_recovery(&recovery)?;
            continue;
        }
        let journal_path = recovery.join("journal.json");
        if !journal_path.exists() {
            // Preparation never publishes payload files before the journal.
            retire_install_recovery(&recovery)?;
            continue;
        }
        let entries: Vec<InstallJournalEntry> =
            serde_json::from_slice(&std::fs::read(&journal_path)?)?;
        // A recovery journal lives alongside an installed program. Keep all
        // mutations confined to the install directory, even if a malformed
        // journal is encountered.
        for (i, item) in entries.iter().enumerate() {
            if item.path.parent() != Some(parent)
                || item.backup != format!("{i}.before")
                || item.path.file_name().is_none()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid install recovery entry: {}", item.path.display()),
                ));
            }
        }
        // All original bytes were saved before the journal was created.
        // Replaying in reverse works even if the process died mid-copy.
        for item in entries.iter().rev() {
            if item.existed {
                let original = std::fs::read(recovery.join(&item.backup))?;
                // Recovery is deliberately idempotent. Replacing an already
                // restored executable can fail while another process has it
                // open, and needlessly modifies an otherwise clean install.
                let already_restored = std::fs::read(&item.path)
                    .map(|current| current == original)
                    .unwrap_or(false);
                if !already_restored {
                    write_atomic(&item.path, &original)?;
                }
            } else {
                match std::fs::remove_file(&item.path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let metadata = recovery.join("metadata.json");
        if metadata.exists() {
            restore_metadata(&std::fs::read(metadata)?)?;
        }
        retire_install_recovery(&recovery)?;
    }
    Ok(())
}

pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    // Keep the full destination filename, and skip abandoned files left by a
    // crashed process whose PID has since been reused.
    let (temporary, mut file) = loop {
        let mut name = path.as_os_str().to_os_string();
        name.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let candidate = std::path::PathBuf::from(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        let from = wide_absolute_path(&temporary)?;
        let to = wide_absolute_path(path)?;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
        // Indexers/AV can briefly hold a just-written file without delete
        // sharing. Bound retries; an actual permission failure still returns.
        for attempt in 0..=10 {
            match unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) } {
                Ok(()) => return Ok(()),
                Err(err) => {
                    let code = err.code().0 as u32;
                    let raw = if code & 0xFFFF_0000 == 0x8007_0000 {
                        (code & 0xFFFF) as i32
                    } else {
                        code as i32
                    };
                    let error = io::Error::from_raw_os_error(raw);
                    if attempt == 10 || !matches!(error.raw_os_error(), Some(5 | 32 | 33)) {
                        return Err(error);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
        unreachable!()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

/// Preserve damaged bytes before replacing the original. Never overwrites an
/// earlier recovery file, and never reports success for a partial copy.
pub fn preserve_damaged_file(path: &Path) -> io::Result<std::path::PathBuf> {
    static NEXT_COPY: AtomicU64 = AtomicU64::new(0);
    let data = std::fs::read(path)?;
    loop {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let copy = path.with_extension(format!(
            "broken-{stamp}-{}-{}.json",
            std::process::id(),
            NEXT_COPY.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = file.write_all(&data).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = result {
            let _ = std::fs::remove_file(&copy);
            return Err(error);
        }
        return Ok(copy);
    }
}

/// Stage every install payload and its previous bytes before publishing any
/// file. On a reported failure, restore the files already published. Backups
/// and a journal remain available if rollback fails or the process crashes.
/// This is recovery across multiple files, not a filesystem-wide transaction.
#[cfg(test)]
pub fn replace_file_set(
    files: &[(std::path::PathBuf, Vec<u8>)],
    finish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    replace_file_set_with_metadata(files, None, finish)
}

/// Same transaction, but with a durable snapshot for the caller's secondary
/// state (installer registry registration and Start-menu shortcut).
pub fn replace_file_set_with_metadata(
    files: &[(std::path::PathBuf, Vec<u8>)],
    recovery_metadata: Option<&[u8]>,
    finish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let Some((first, _)) = files.first() else {
        return finish();
    };
    let parent = first
        .parent()
        .ok_or_else(|| io::Error::other("missing install directory"))?;
    static NEXT_INSTALL: AtomicU64 = AtomicU64::new(0);
    let recovery = loop {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let candidate = parent.join(format!(
            ".install-recovery-{stamp}-{}-{}",
            std::process::id(),
            NEXT_INSTALL.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let prepared = (|| -> io::Result<Vec<bool>> {
        let mut existing = Vec::new();
        for (i, (target, data)) in files.iter().enumerate() {
            match std::fs::read(target) {
                Ok(bytes) => {
                    write_atomic(&recovery.join(format!("{i}.before")), &bytes)?;
                    existing.push(true);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => existing.push(false),
                Err(e) => return Err(e),
            }
            write_atomic(&recovery.join(format!("{i}.new")), data)?;
        }
        if let Some(metadata) = recovery_metadata {
            write_atomic(&recovery.join("metadata.json"), metadata)?;
        }
        let journal: Vec<_> = files
            .iter()
            .zip(&existing)
            .enumerate()
            .map(|(i, ((path, _), had_file))| InstallJournalEntry {
                path: path.clone(),
                backup: format!("{i}.before"),
                existed: *had_file,
            })
            .collect();
        write_atomic(
            &recovery.join("journal.json"),
            &serde_json::to_vec_pretty(&journal).map_err(io::Error::other)?,
        )?;
        Ok(existing)
    })();
    let existing = match prepared {
        Ok(existing) => existing,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&recovery);
            return Err(e);
        }
    };
    let mut applied = 0;
    let result = (|| {
        for (i, (target, _)) in files.iter().enumerate() {
            let from = wide_absolute_path(&recovery.join(format!("{i}.new")))?;
            let to = wide_absolute_path(target)?;
            use windows::core::PCWSTR;
            use windows::Win32::Storage::FileSystem::{
                MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
            };
            let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
            if let Err(err) =
                unsafe { MoveFileExW(PCWSTR(from.as_ptr()), PCWSTR(to.as_ptr()), flags) }
            {
                let code = err.code().0 as u32;
                let raw = if code & 0xFFFF_0000 == 0x8007_0000 {
                    (code & 0xFFFF) as i32
                } else {
                    code as i32
                };
                return Err(io::Error::from_raw_os_error(raw));
            }
            applied += 1;
        }
        finish()?;
        // Do not roll back a completed install if the process crashes while
        // removing its recovery directory.
        write_atomic(&recovery.join("committed"), b"1")
    })();
    if let Err(error) = result {
        let mut failed = Vec::new();
        for i in (0..applied).rev() {
            let target = &files[i].0;
            let restored = if existing[i] {
                std::fs::read(recovery.join(format!("{i}.before")))
                    .and_then(|bytes| write_atomic(target, &bytes))
            } else {
                std::fs::remove_file(target)
            };
            if let Err(e) = restored {
                failed.push(format!("{}: {e}", target.display()));
            }
        }
        if !failed.is_empty() {
            return Err(io::Error::other(format!(
                "Install failed: {error}; rollback failed: {}. Recovery directory: {}",
                failed.join("; "),
                recovery.display()
            )));
        }
        // The caller may still need to restore its shortcut and uninstall
        // registration. Keep their snapshot and this journal until that
        // secondary recovery succeeds; a crash here must not lose it.
        if recovery_metadata.is_none() {
            let _ = retire_install_recovery(&recovery);
        }
        return Err(error);
    }
    let _ = retire_install_recovery(&recovery);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn replacement_is_complete_and_failure_preserves_original() {
        let dir = std::env::temp_dir().join(format!("cc-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        write_atomic(&path, b"old").unwrap();
        write_atomic(&path, b"new complete data").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new complete data");
        // A handle denying delete sharing makes replacement fail on Windows.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(write_atomic(&path, b"must not replace").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"new complete data");
        drop(held);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

/// Update an existing file and restore its exact bytes if the second save
/// fails. The caller holds its cross-process profile lock throughout.
#[cfg(feature = "gui")]
pub fn replace_with_rollback(
    path: &Path,
    data: &[u8],
    finish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    static RECOVERY_ID: AtomicU64 = AtomicU64::new(0);
    let before = std::fs::read(path)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing recovery filename"))?
        .to_string_lossy();
    let backup = path.with_file_name(format!(
        ".{name}.recovery-{}-{}",
        std::process::id(),
        RECOVERY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    write_atomic(&backup, &before)?;
    if let Err(error) = write_atomic(path, data) {
        let _ = std::fs::remove_file(&backup);
        return Err(error);
    }
    if let Err(error) = finish() {
        if let Err(rollback) = write_atomic(path, &before) {
            return Err(io::Error::other(format!(
                "Save failed: {error}; restore failed: {rollback}. Original recovery copy: {}",
                backup.display()
            )));
        }
        let _ = std::fs::remove_file(&backup);
        return Err(error);
    }
    // Cleanup failure is harmless: the recovery file is hidden and not a profile.
    let _ = std::fs::remove_file(&backup);
    Ok(())
}

#[cfg(all(test, feature = "gui"))]
mod rollback_regressions {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    #[test]
    fn failed_second_save_restores_exact_bytes_and_success_keeps_new_data() {
        let dir = std::env::temp_dir().join(format!("cc-rollback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.json");
        write_atomic(&path, b"original bytes").unwrap();
        assert!(
            replace_with_rollback(&path, b"updated", || Err(io::Error::other(
                "blocked config"
            )))
            .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original bytes");
        replace_with_rollback(&path, b"updated", || Ok(())).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"updated");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rollback_failure_retains_a_recovery_copy_and_reports_it() {
        let dir = std::env::temp_dir().join(format!("cc-recovery-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.json");
        write_atomic(&path, b"original").unwrap();
        let mut held = None;
        let error = replace_with_rollback(&path, b"updated", || {
            held = Some(
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&path)?,
            );
            Err(io::Error::other("blocked config"))
        })
        .unwrap_err();
        drop(held);
        assert!(error.to_string().contains("Original recovery copy:"));
        let recovery = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with('.'))
            .unwrap()
            .path();
        assert_eq!(std::fs::read(recovery).unwrap(), b"original");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod install_transaction_regressions {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    fn setup(label: &str) -> (std::path::PathBuf, Vec<(std::path::PathBuf, Vec<u8>)>) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("rc-install-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let files = vec![
            (dir.join("program.exe"), b"new program".to_vec()),
            (dir.join("notice.txt"), b"new notice".to_vec()),
        ];
        write_atomic(&files[0].0, b"old program").unwrap();
        (dir, files)
    }

    #[test]
    fn interrupted_install_recovers_original_files_and_removes_new_files() {
        let (dir, files) = setup("interrupted-recovery");
        let recovery = dir.join(".install-recovery-simulated");
        std::fs::create_dir(&recovery).unwrap();
        write_atomic(&recovery.join("0.before"), b"old program").unwrap();
        let entries = vec![
            InstallJournalEntry {
                path: files[0].0.clone(),
                backup: "0.before".into(),
                existed: true,
            },
            InstallJournalEntry {
                path: files[1].0.clone(),
                backup: "1.before".into(),
                existed: false,
            },
        ];
        write_atomic(
            &recovery.join("journal.json"),
            &serde_json::to_vec(&entries).unwrap(),
        )
        .unwrap();
        write_atomic(&files[0].0, b"partly updated program").unwrap();
        write_atomic(&files[1].0, b"partly updated notice").unwrap();
        recover_pending_install_files(&dir).unwrap();
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        assert!(!files[1].0.exists());
        assert!(!recovery.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_does_not_replace_an_already_restored_locked_executable() {
        let (dir, files) = setup("locked-already-restored");
        let recovery = dir.join(".install-recovery-locked");
        std::fs::create_dir(&recovery).unwrap();
        write_atomic(&recovery.join("0.before"), b"old program").unwrap();
        let journal = vec![InstallJournalEntry {
            path: files[0].0.clone(),
            backup: "0.before".into(),
            existed: true,
        }];
        write_atomic(
            &recovery.join("journal.json"),
            &serde_json::to_vec(&journal).unwrap(),
        )
        .unwrap();
        // Reading is permitted, but replacing the file requires DELETE
        // sharing and fails while this handle is alive.
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&files[0].0)
            .unwrap();
        recover_pending_install_files(&dir).unwrap();
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        assert!(!recovery.exists());
        drop(locked);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn committed_install_is_preserved_and_only_its_recovery_files_removed() {
        let (dir, files) = setup("committed-recovery");
        let recovery = dir.join(".install-recovery-committed");
        std::fs::create_dir(&recovery).unwrap();
        write_atomic(&recovery.join("committed"), b"1").unwrap();
        write_atomic(&files[0].0, b"installed version").unwrap();
        recover_pending_install_files(&dir).unwrap();
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"installed version");
        assert!(!recovery.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_journal_deletion_cannot_undo_a_committed_install() {
        let (dir, files) = setup("retired-journal");
        write_atomic(&files[0].0, b"successfully upgraded").unwrap();
        let retired = dir.join(".install-cleanup-interrupted");
        std::fs::create_dir(&retired).unwrap();
        let fake_journal = vec![InstallJournalEntry {
            path: files[0].0.clone(),
            backup: "0.before".into(),
            existed: true,
        }];
        // Simulate a crash after the atomic rename and after partial cleanup:
        // the old journal still exists, but its backup was already deleted.
        write_atomic(
            &retired.join("journal.json"),
            &serde_json::to_vec(&fake_journal).unwrap(),
        )
        .unwrap();
        recover_pending_install_files(&dir).unwrap();
        assert_eq!(
            std::fs::read(&files[0].0).unwrap(),
            b"successfully upgraded",
            "a retired journal must never replay a rollback"
        );
        assert!(!retired.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_rejects_paths_outside_install_directory() {
        let (dir, _) = setup("invalid-recovery");
        let recovery = dir.join(".install-recovery-invalid");
        std::fs::create_dir(&recovery).unwrap();
        let entries = vec![InstallJournalEntry {
            path: dir.join("..").join("unrelated.txt"),
            backup: "0.before".into(),
            existed: false,
        }];
        write_atomic(
            &recovery.join("journal.json"),
            &serde_json::to_vec(&entries).unwrap(),
        )
        .unwrap();
        assert!(recover_pending_install_files(&dir).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn metadata_recovery_must_succeed_before_discarding_the_journal() {
        let (dir, files) = setup("metadata-recovery");
        let recovery = dir.join(".install-recovery-metadata");
        std::fs::create_dir(&recovery).unwrap();
        write_atomic(&recovery.join("0.before"), b"old program").unwrap();
        write_atomic(&recovery.join("metadata.json"), b"previous registration").unwrap();
        let entries = vec![InstallJournalEntry {
            path: files[0].0.clone(),
            backup: "0.before".into(),
            existed: true,
        }];
        write_atomic(
            &recovery.join("journal.json"),
            &serde_json::to_vec(&entries).unwrap(),
        )
        .unwrap();
        write_atomic(&files[0].0, b"interrupted new program").unwrap();
        assert!(
            recover_pending_install_files_with(&dir, |_| Err(io::Error::other("locked shortcut")))
                .is_err()
        );
        assert!(recovery.exists(), "retry information must remain");
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        recover_pending_install_files_with(&dir, |bytes| {
            assert_eq!(bytes, b"previous registration");
            Ok(())
        })
        .unwrap();
        assert!(!recovery.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_transaction_keeps_metadata_until_rollback_is_confirmed() {
        let (dir, files) = setup("rollback-keeps-metadata");
        assert!(replace_file_set_with_metadata(
            &files,
            Some(b"saved shortcut and registry"),
            || { Err(io::Error::other("cannot register uninstall metadata")) }
        )
        .is_err());
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        assert!(!files[1].0.exists());
        let recovery = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".install-recovery-")
            })
            .expect("metadata recovery must remain after a failed transaction");
        assert!(recovery.join("journal.json").exists());
        assert!(
            recover_pending_install_files_with(&dir, |_| Err(io::Error::other("shortcut locked")))
                .is_err()
        );
        assert!(
            recovery.exists(),
            "failed metadata restore must leave recovery data"
        );
        recover_pending_install_files_with(&dir, |bytes| {
            assert_eq!(bytes, b"saved shortcut and registry");
            Ok(())
        })
        .unwrap();
        assert!(!recovery.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replacement_and_recovery_work_beyond_legacy_windows_path_limit() {
        let (root, _) = setup("deep-windows-path");
        let deep = root
            .join("a".repeat(90))
            .join("b".repeat(90))
            .join("c".repeat(90));
        std::fs::create_dir_all(&deep).unwrap();
        let target = deep.join("ReverseController.exe");
        write_atomic(&target, b"original").unwrap();
        let payloads = vec![(target.clone(), b"updated".to_vec())];
        assert!(
            wide_absolute_path(&target).unwrap().len() > 260,
            "regression must exercise an extended-length Windows path"
        );
        assert!(
            replace_file_set_with_metadata(&payloads, Some(b"metadata"), || {
                Err(io::Error::other("registration blocked"))
            })
            .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        recover_pending_install_files_with(&deep, |data| {
            assert_eq!(data, b"metadata");
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"original");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failed_registration_restores_old_files_and_removes_new_files() {
        let (dir, files) = setup("finish");
        assert!(
            replace_file_set(&files, || Err(io::Error::other("registration refused"))).is_err()
        );
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        assert!(!files[1].0.exists());
        replace_file_set(&files, || Ok(())).unwrap();
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"new program");
        assert_eq!(std::fs::read(&files[1].0).unwrap(), b"new notice");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_later_publish_restores_already_replaced_program() {
        let (dir, files) = setup("publish");
        write_atomic(&files[1].0, b"old notice").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&files[1].0)
            .unwrap();
        assert!(replace_file_set(&files, || Ok(())).is_err());
        drop(held);
        assert_eq!(std::fs::read(&files[0].0).unwrap(), b"old program");
        assert_eq!(std::fs::read(&files[1].0).unwrap(), b"old notice");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_rollback_retains_recovery_journal_and_original_program() {
        let (dir, files) = setup("recovery");
        let mut held = None;
        let error = replace_file_set(&files, || {
            held = Some(
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&files[0].0)?,
            );
            Err(io::Error::other("registration failure"))
        })
        .unwrap_err();
        drop(held);
        assert!(error.to_string().contains("Recovery directory:"));
        let recovery = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .find(|e| e.path().is_dir())
            .unwrap()
            .path();
        assert_eq!(
            std::fs::read(recovery.join("0.before")).unwrap(),
            b"old program"
        );
        assert!(recovery.join("journal.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod transient_share_regressions {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    #[test]
    fn brief_read_handle_does_not_fail_an_atomic_replace() {
        let dir = std::env::temp_dir().join(format!("cc-sharing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        write_atomic(&path, b"before").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let worker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(held);
        });
        write_atomic(&path, b"after complete replace").unwrap();
        worker.join().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"after complete replace");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn read_to_string_bounded_rejects_oversized_files() {
        let dir = std::env::temp_dir().join(format!("cc-bounded-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.txt");
        std::fs::write(&path, "abcdefghij").unwrap();
        assert_eq!(read_to_string_bounded(&path, 10).unwrap(), "abcdefghij");
        assert!(read_to_string_bounded(&path, 9).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
