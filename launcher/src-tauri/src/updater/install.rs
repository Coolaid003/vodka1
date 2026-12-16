//! Validate the whole package before moving any installed files. Keep backups
//! until the new launcher starts successfully, including a separate running exe.
use super::*;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[derive(Debug)]
pub(super) struct Package {
    entries: Vec<(PathBuf, Vec<u8>)>,
    pub(super) launcher: Option<Vec<u8>>,
    vodka: bool,
}

/// Read all release entries from a download, auto-detecting the archive
/// format by magic bytes. Entries that fail `allowed_release_entry` are
/// skipped *before* their bytes are read. Returns (path, bytes) pairs with
/// any top-level directory prefix (e.g. `vodka/` in tarballs) stripped.
fn read_archive(mut file: File) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    // Callers pass files positioned at the end (freshly finished writers).
    file.rewind().context("Rewinding archive")?;
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).context("Reading archive header")?;
    // GzDecoder must start at byte 0; ZIP scans for its own end record.
    file.rewind().context("Rewinding archive")?;

    match magic {
        [0x50, 0x4b] => {
            // ZIP (PK\x03\x04)
            let mut archive = ZipArchive::new(file).context("Opening ZIP archive")?;
            let mut entries = Vec::with_capacity(archive.len());
            for i in 0..archive.len() {
                let mut member = archive.by_index(i).context("Reading ZIP entry")?;
                if member.is_dir() {
                    continue;
                }
                let Some(rel) = allowed_release_entry(member.name()) else {
                    continue;
                };
                let mut buf = Vec::with_capacity(member.size().min(MAX_RELEASE_MEMBER) as usize);
                member
                    .by_ref()
                    .take(MAX_RELEASE_MEMBER + 1)
                    .read_to_end(&mut buf)
                    .with_context(|| format!("Extracting ZIP entry {}", rel.display()))?;
                entries.push((rel, buf));
            }
            Ok(entries)
        }
        [0x1f, 0x8b] => {
            // GZIP (tar.gz)
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
            let mut entries = Vec::new();
            for entry in archive.entries().context("Reading tar entries")? {
                let mut entry = entry.context("Reading tar entry")?;
                if !entry.header().entry_type().is_file() {
                    continue;
                }
                let path_ref = entry.path().context("Reading tar entry path")?;
                let raw_path = path_ref.to_string_lossy().to_owned();
                // Strip the top-level "vodka/" directory prefix if present.
                let path = raw_path.strip_prefix("vodka/").unwrap_or(&raw_path).to_owned();
                let Some(rel) = allowed_release_entry(&path) else {
                    continue;
                };
                let mut buf = Vec::with_capacity(entry.size().min(MAX_RELEASE_MEMBER) as usize);
                entry
                    .read_to_end(&mut buf)
                    .with_context(|| format!("Extracting tar entry {}", rel.display()))?;
                entries.push((rel, buf));
            }
            Ok(entries)
        }
        [a, b] => bail!("Unknown archive format: 0x{a:02x} 0x{b:02x}"),
    }
}

/// Validate, deduplicate, and classify archive entries into a `Package`.
/// Entries arrive from `read_archive` already filtered and normalized.
/// The launcher binary is identified by `launcher_name()` — any entry whose
/// path matches is extracted as the launcher; everything else is a payload
/// entry installed relative to the root directory.
fn build_package(
    entries: Vec<(PathBuf, Vec<u8>)>,
    rollback: Option<&str>,
) -> Result<Package> {
    let launcher = super::launcher_name();
    let mut package_entries: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut launcher_bytes: Option<Vec<u8>> = None;
    let mut installed_vodka_exe = false;

    let mut paths = std::collections::HashSet::new();
    let mut remaining = MAX_RELEASE_ZIP;

    for (rel, bytes) in entries {
        ensure!(
            paths.insert(rel.to_string_lossy().to_ascii_lowercase()),
            "Duplicate release entry {}",
            rel.display()
        );
        ensure!(
            bytes.len() as u64 <= MAX_RELEASE_MEMBER.min(remaining),
            "Archive member {} exceeds size limit",
            rel.display()
        );
        remaining -= bytes.len() as u64;

        if rel == Path::new("vodka.exe")
            || rel == Path::new("larp.exe")
            || rel == Path::new(launcher)
        {
            ensure!(
                !bytes.is_empty(),
                "Empty executable in update: {}",
                rel.display()
            );
        }

        if rel == Path::new(launcher) {
            launcher_bytes = Some(bytes);
        } else {
            if rel == Path::new("vodka.exe") {
                installed_vodka_exe = true;
            }
            package_entries.push((rel, bytes));
        }
    }

    ensure!(
        installed_vodka_exe
            || package_entries
                .iter()
                .any(|(path, _)| path == Path::new("larp.exe")),
        "Downloaded release archive is missing the core executable"
    );
    ensure!(
        !installed_vodka_exe || launcher_bytes.is_some(),
        "Downloaded VODKA release is missing {launcher}"
    );

    // Replace vodka.exe first so if an external game process holds a lock we
    // abort cleanly before touching shader-replace/ or the launcher executable.
    let core = if installed_vodka_exe {
        "vodka.exe"
    } else {
        "larp.exe"
    };
    package_entries.sort_by_key(|(rel, _)| rel != Path::new(core));

    if let Some(tag) = rollback {
        ensure!(
            installed_vodka_exe && !paths.contains("larp.exe"),
            "This release predates paired VODKA builds"
        );
        let launcher = launcher_bytes
            .as_deref()
            .context("Rollback requires a launcher")?;
        history::verify_pair(tag, &package_entries[0].1, launcher)?;
    }

    Ok(Package {
        entries: package_entries,
        launcher: launcher_bytes,
        vodka: installed_vodka_exe,
    })
}

pub(super) fn unpack(
    file: File,
    rollback: Option<&str>,
) -> Result<Package> {
    let entries = read_archive(file)?;
    build_package(entries, rollback)
}

include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/larp-gpu/src/retired_shaders.rs"
));

fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            ensure!(
                !linked(&m),
                "Refusing to replace a linked path: {}",
                path.display()
            );
            Ok(Some(m))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

struct Change<'a> {
    dest: PathBuf,
    original: Option<PathBuf>,
    // Borrow the already unpacked package. None until persist_noclobber succeeds.
    published: Option<&'a [u8]>,
}

impl Change<'_> {
    fn undo(&self) -> Result<()> {
        let restore = || -> Result<()> {
            if let Some(original) = &self.original {
                move_to_vacant(original, &self.dest)?;
            }
            Ok(())
        };
        let Some(expected) = self.published else {
            return restore();
        };
        let Some(meta) = metadata(&self.dest)? else {
            return restore();
        };
        ensure!(
            meta.is_file(),
            "Installed file was replaced with a directory"
        );

        // Move first so a replacement arriving after the comparison cannot be
        // overwritten or removed. Only discard bytes this update installed.
        let parent = self.dest.parent().context("Missing update directory")?;
        let holding = tempfile::Builder::new()
            .prefix(".vodka-undo-")
            .tempdir_in(parent)?;
        let path = holding.path().join("installed");
        move_to_vacant(&self.dest, &path)?;
        let result = (|| -> Result<()> {
            ensure!(
                metadata(&path)?.is_some_and(|m| m.is_file() && m.len() == expected.len() as u64),
                "Installed file changed during update"
            );
            let mut file = File::open(&path)?;
            let mut buf = [0; 16384];
            for part in expected.chunks(buf.len()) {
                file.read_exact(&mut buf[..part.len()])?;
                ensure!(
                    &buf[..part.len()] == part,
                    "Installed file changed during update"
                );
            }
            ensure!(
                file.read(&mut buf)? == 0,
                "Installed file grew during update"
            );
            restore()
        })();
        if let Err(error) = result {
            if let Err(back) = move_to_vacant(&path, &self.dest) {
                let _ = holding.keep();
                bail!(
                    "{error:#}. Could not put back {} ({back:#})",
                    path.display()
                );
            }
            return Err(error);
        }
        Ok(())
    }
}

// A failed install or retired shader leaves a vacant path. Never overwrite
// a file another process has put there in the meantime.
#[cfg(windows)]
fn move_to_vacant(from: &Path, to: &Path) -> Result<()> {
    use windows::{Win32::Storage::FileSystem::MoveFileW, core::HSTRING};
    // SAFETY: both paths are owned, nul-terminated strings for the entire call.
    unsafe {
        MoveFileW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
        )
    }?;
    Ok(())
}

#[cfg(not(windows))]
fn move_to_vacant(from: &Path, to: &Path) -> Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)?;
    Ok(())
}

struct Journal<'a> {
    backups: tempfile::TempDir,
    changed: Vec<Change<'a>>,
    created: Vec<PathBuf>,
}

fn stage(dest: &Path, bytes: &[u8]) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(dest.parent().context("Missing update directory")?)
        .with_context(|| format!("Staging {}", dest.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.as_file().sync_all())
        .with_context(|| format!("Writing {}", dest.display()))?;
    Ok(file)
}

// A failed self-restore must survive the next launcher's .old cleanup.
// Keep the image on its own volume, even for a separate portable launcher.
fn retain_launcher(original: &Path, backups: &Path) -> Result<PathBuf> {
    let parent = original.parent().context("Missing launcher directory")?;
    let separate = if Some(parent) == backups.parent() {
        None
    } else {
        Some(
            tempfile::Builder::new()
                .prefix(".vodka-restore-")
                .tempdir_in(parent)?,
        )
    };
    let folder = separate.as_ref().map_or(backups, |dir| dir.path());
    let recovery = folder.join("launcher.old");
    if move_to_vacant(original, &recovery).is_err() {
        // A scanner can hold the .old image open without sharing deletes.
        // Keep a complete copy outside the launcher's normal cleanup path.
        let mut copy = NamedTempFile::new_in(folder)?;
        std::io::copy(&mut File::open(original)?, &mut copy)?;
        copy.as_file().sync_all()?;
        copy.persist_noclobber(&recovery)?;
    }
    if let Some(dir) = separate {
        let _ = dir.keep();
    }
    Ok(recovery)
}

impl<'a> Journal<'a> {
    fn ensure_parent(&mut self, root: &Path, rel: &Path) -> Result<()> {
        let mut dir = root.to_owned();
        for part in rel.parent().context("Missing update path")?.components() {
            dir.push(part);
            if let Some(meta) = metadata(&dir)? {
                ensure!(meta.is_dir(), "Not a directory: {}", dir.display());
            } else {
                fs::create_dir(&dir)?;
                self.created.push(dir.clone());
            }
        }
        Ok(())
    }

    fn save(&mut self, dest: &Path, running: bool) -> Result<Option<PathBuf>> {
        let Some(meta) = metadata(dest)? else {
            ensure!(!running, "Running launcher has been moved");
            return Ok(None);
        };
        ensure!(meta.is_file(), "Not a regular file: {}", dest.display());
        // Windows can rename the running image on its own volume. The new
        // process cleans up this one backup after the old launcher exits.
        let backup = if running {
            let path = append_suffix(dest, ".old");
            ensure!(
                metadata(&path)?.is_none(),
                "A launcher backup already exists at {}. Close all VODKA windows, wait for the old launcher to exit, then reopen VODKA and retry.",
                path.display()
            );
            path
        } else {
            self.backups.path().join(self.changed.len().to_string())
        };
        move_to_vacant(dest, &backup).with_context(|| format!("Backing up {}", dest.display()))?;
        Ok(Some(backup))
    }

    fn replace(
        &mut self,
        dest: &Path,
        staging: NamedTempFile,
        bytes: &'a [u8],
        running: bool,
    ) -> Result<()> {
        let original = self.save(dest, running)?;
        let installed = staging.persist_noclobber(dest);
        self.changed.push(Change {
            dest: dest.to_owned(),
            original,
            published: installed.is_ok().then_some(bytes),
        });
        installed.map_err(|e| anyhow!("Installing {}: {}", dest.display(), e.error))?;
        Ok(())
    }

    fn retire(&mut self, dest: &Path) -> Result<()> {
        if let Some(original) = self.save(dest, false)? {
            self.changed.push(Change {
                dest: dest.to_owned(),
                original: Some(original),
                published: None,
            });
        }
        Ok(())
    }

    fn restore(self, cause: anyhow::Error) -> anyhow::Error {
        let mut failures = Vec::new();
        for change in self.changed.into_iter().rev() {
            if let Err(error) = change.undo() {
                let dest = &change.dest;
                let original = match &change.original {
                    Some(path) if *path == append_suffix(dest, ".old") => {
                        match retain_launcher(path, self.backups.path()) {
                            Ok(retained) => retained.display().to_string(),
                            Err(err) => format!(
                                "Could not protect {} from startup cleanup ({err:#}). Copy it before reopening {}",
                                path.display(),
                                dest.display()
                            ),
                        }
                    }
                    Some(path) => path.display().to_string(),
                    None => "new file".to_owned(),
                };
                failures.push(format!("{original} -> {}: {error:#}", dest.display()));
            }
        }
        for dir in self.created.into_iter().rev() {
            let _ = fs::remove_dir(dir); // never remove user content
        }
        if failures.is_empty() {
            return cause;
        }
        anyhow!(
            "{cause:#}. Could not restore all files: {}. Backups retained in {}",
            failures.join(", "),
            self.backups.keep().display()
        )
    }

    fn retire_shaders(&mut self, root: &Path, package: &Package) -> Result<()> {
        let existing = root.join("shader-replace");
        let incoming: std::collections::HashSet<_> = package
            .entries
            .iter()
            .filter(|(path, _)| path.parent() == Some(Path::new("shader-replace")))
            .filter_map(|(path, _)| path.file_name()?.to_str().map(str::to_ascii_lowercase))
            .collect();
        if incoming.is_empty() || metadata(&existing)?.is_none() {
            return Ok(());
        }
        let mut obsolete = Vec::new();
        for file in fs::read_dir(&existing)? {
            let file = file?;
            let name = file.file_name().to_string_lossy().to_ascii_lowercase();
            if !incoming.contains(&name)
                && crate::pcsetup::release_shader_name(&name)
                && (crate::pcsetup::SHIPPED_SHADERS
                    .binary_search(&name.as_str())
                    .is_ok()
                    || name
                        .rsplit_once('.')
                        .is_some_and(|(stem, _)| RETIRED.contains(&stem)))
            {
                obsolete.push(file.path());
            }
        }
        for path in obsolete {
            self.retire(&path)?;
        }
        Ok(())
    }
}

// Older packages always install vodka.exe. With a custom runner name they
// would leave the configured runtime unchanged and downgrade only the launcher.
// Read the saved path without Config::load, which may migrate and rewrite it.
pub(super) fn rollback_root(base: &Path, current: &Path, selected: &Path) -> Result<PathBuf> {
    let core = if selected.as_os_str().is_empty() {
        current.with_file_name("vodka.exe")
    } else {
        selected.to_owned()
    };
    ensure!(
        core.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("vodka.exe")),
        "Select the VODKA executable (vodka.exe)"
    );
    crate::config::validate_path("larpExe", &core)?;
    let file = base.join("launcher-config.json");
    let saved = if file.try_exists()? {
        let bytes = fs::read(&file)?;
        // Earlier launchers read the raw JSON. A BOM makes them fall back
        // to first-run paths, potentially selecting the wrong game saves.
        ensure!(
            !bytes.starts_with(b"\xef\xbb\xbf"),
            "Older launchers cannot read this configuration. Change and save a launcher setting, reopen VODKA, then retry the rollback."
        );
        let cfg: Config = serde_json::from_slice(&bytes)
            .with_context(|| format!("Reading {}", file.display()))?;
        cfg.paths.larp_exe
    } else {
        PathBuf::new()
    };
    // With no saved path only the adjacent runner is implied. In particular,
    // losing a previously verified external selection must cancel the install.
    let expected = if saved.as_os_str().is_empty() {
        current.with_file_name("vodka.exe")
    } else {
        saved
    };
    ensure!(
        expected.is_absolute() && expected.canonicalize().ok() == Some(core.canonicalize()?),
        "The VODKA path changed. Reopen the launcher before rolling back."
    );
    Ok(core.parent().context("Missing VODKA directory")?.to_owned())
}

pub(super) fn apply(
    package: Package,
    root: &Path,
    current: Option<&Path>,
    launch: impl FnOnce(&Path) -> Result<()>,
) -> Result<(Option<Vec<u8>>, bool)> {
    let mut journal = Journal {
        backups: tempfile::Builder::new()
            .prefix(".vodka-restore-")
            .tempdir_in(root)?,
        changed: Vec::new(),
        created: Vec::new(),
    };
    let result = (|| -> Result<()> {
        eprintln!("[APPLY] === apply() starting ===");
        eprintln!("[APPLY] root = {}", root.display());
        eprintln!("[APPLY] current = {:?}", current.map(|p| p.display().to_string()));
        eprintln!("[APPLY] package.entries = {} entries, package.launcher = {:?}", package.entries.len(), package.launcher.as_ref().map(|b| b.len()));

        // Finish every fallible write (including a separate launcher volume)
        // before moving any original. Only the renames need rolling back.
        let mut staged = Vec::with_capacity(package.entries.len());
        for (rel, bytes) in &package.entries {
            journal.ensure_parent(root, rel)?;
            let dest = root.join(rel);
            staged.push((stage(&dest, bytes)?, dest, bytes));
        }
        let canonical = root.join(super::launcher_name());
        eprintln!("[APPLY] canonical = {}", canonical.display());
        eprintln!("[APPLY] canonical.is_file() = {}", canonical.is_file());

        let mut launchers = Vec::new();
        let mut target = current;
        if let (Some(current), Some(bytes)) = (current, &package.launcher) {
            let canon_canon = fs::canonicalize(&canonical).ok();
            let curr_canon = fs::canonicalize(current).ok();
            let same = canon_canon == curr_canon;
            eprintln!("[APPLY] current = {} (canonical: {:?})", current.display(), curr_canon);
            eprintln!("[APPLY] canonical == current? {} (paths: {}), canonical resolved == current resolved? {}", canonical != current, canonical != current, same);
            eprintln!("[APPLY] package.launcher bytes = {} bytes", bytes.len());

            if canonical != current
                && fs::canonicalize(&canonical).ok() != Some(fs::canonicalize(current)?)
            {
                eprintln!("[APPLY] Adding canonical to launchers (different path)");
                launchers.push((stage(&canonical, bytes)?, canonical.as_path(), bytes, false));
            }
            eprintln!("[APPLY] Adding current to launchers (running=true)");
            launchers.push((stage(current, bytes)?, current, bytes, true));
            target = Some(&canonical);
        }
        eprintln!("[APPLY] target = {:?}, launchers = {} entries", target.map(|p| p.display().to_string()), launchers.len());

        for (file, dest, bytes) in staged {
            journal.replace(&dest, file, bytes, false)?;
        }
        journal.retire_shaders(root, &package)?;
        for (file, dest, bytes, running) in launchers {
            eprintln!("[APLAY] Replacing: dest={} running={}, bytes={}", dest.display(), running, bytes.len());
            journal.replace(dest, file, bytes, running)?;
        }

        // Check binary state before launch
        if let Some(target) = target {
            eprintln!("[APPLY] Pre-launch target state:");
            eprintln!("[APPLY]   target.is_file() = {}", target.is_file());
            eprintln!("[APPLY]   target.canonicalize() = {:?}", target.canonicalize());
            if let Ok(metadata) = target.metadata() {
                #[cfg(unix)]
                let mode = metadata.permissions().mode() & 0o777;
                #[cfg(windows)]
                let mode = 0u32;
                eprintln!("[APPLY]   target.permissions() = {:o}, len = {}", mode, metadata.len());
                // Ensure execute permission on the target binary. Temp files
                // created during staging use 0o600 which lacks the execute bit;
                // on Linux the kernel's execve() fails with EACCES for files
                // without it, even when the owner can read and write.
                if ensure_execute(target).context("Fixing execute permission on target")? {
                    eprintln!("[APPLY]   target.permissions fixed to {:o}", mode | 0o111);
                }
            }
        }

        if let Some(target) = target {
            eprintln!("[APPLY] Calling launch(target)...");
            launch(target)?;
            eprintln!("[APPLY] launch() returned successfully");
        } else {
            eprintln!("[APPLY] target is None, skipping launch");
        }
        Ok(())
    })();
    if let Err(error) = result {
        return Err(journal.restore(error));
    }
    Ok((package.launcher, package.vodka))
}

/// Ensure the target file has at least one execute bit set.
///
/// Temp files created during staging use mode 0o600 (rw-------) which lacks
/// the execute bit. On Linux the kernel's `execve()` fails with EACCES for
/// files without it, even when the owner can read and write.
///
/// Returns `true` if the mode was fixed (execute bits were missing and were
/// added), `false` if the file already had execute permission.
pub fn ensure_execute(target: &Path) -> Result<bool> {
    #[cfg(unix)]
    {
        let metadata = target.metadata()?;
        let mode = metadata.permissions().mode() & 0o777;
        if mode & 0o111 != 0 {
            return Ok(false);
        }
        let mut perms = metadata.permissions().clone();
        perms.set_mode(mode | 0o111);
        fs::set_permissions(target, perms)?;
        Ok(true)
    }
    #[cfg(windows)]
    {
        // PE files carry no mode bits; a .exe is always executable.
        let _ = target.metadata()?;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> Package {
        Package {
            entries: vec![
                ("vodka.exe".into(), b"new core".to_vec()),
                ("scripts/get-runtimes.ps1".into(), b"new script".to_vec()),
                (
                    "shader-replace/0123456789abcdef.pixel.dxil".into(),
                    b"new shader".to_vec(),
                ),
            ],
            launcher: Some(b"new launcher".to_vec()),
            vodka: true,
        }
    }

    #[test]
    fn rollback_targets_the_configured_core_without_migrating_settings() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let current = base.join(super::launcher_name());
        let sibling = base.join("vodka.exe");
        let chosen = base.join("separate/vodka.exe");
        let other = base.join("game.exe");
        fs::create_dir(base.join("separate")).unwrap();
        for path in [&sibling, &chosen, &other] {
            fs::write(path, b"fixture").unwrap();
        }
        assert_eq!(rollback_root(base, &current, Path::new("")).unwrap(), base);
        assert!(rollback_root(base, &current, &other).is_err());
        assert!(rollback_root(base, &current, Path::new("vodka.exe")).is_err());
        let file = base.join("launcher-config.json");
        let mut before = b"\xef\xbb\xbf".to_vec();
        serde_json::to_writer(
            &mut before,
            &serde_json::json!({
                "paths":{"larpExe": chosen}, "futureSetting": true
            }),
        )
        .unwrap();
        fs::write(&file, &before).unwrap();
        let err = rollback_root(base, &current, &chosen).unwrap_err();
        assert!(err.to_string().contains("reopen VODKA"));
        assert_eq!(fs::read(&file).unwrap(), before);
        let before = &before[3..];
        fs::write(&file, before).unwrap();
        assert_eq!(
            rollback_root(base, &current, &chosen).unwrap(),
            base.join("separate")
        );
        assert!(rollback_root(base, &current, &sibling).is_err());
        assert!(rollback_root(base, &current, Path::new("")).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
        // A second validation runs after download. A deleted config or an
        // empty selection cannot authorize writes beside the previous path.
        fs::remove_file(&file).unwrap();
        for blank in [None, Some(r#"{"paths":{"larpExe":""}}"#), Some("{}")] {
            if let Some(json) = blank {
                fs::write(&file, json).unwrap();
            }
            assert!(rollback_root(base, &current, &chosen).is_err());
            assert_eq!(rollback_root(base, &current, &sibling).unwrap(), base);
            assert_eq!(rollback_root(base, &current, Path::new("")).unwrap(), base);
        }
    }

    #[test]
    fn legacy_runner_cannot_be_a_rollback() {
        let mut writer = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        writer
            .start_file("larp.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"legacy").unwrap();
        assert!(unpack(writer.finish().unwrap(), Some("v0.5.0")).is_err());
    }

    fn tarball(entries: &[(&str, &[u8])]) -> File {
        // `entries` are the paths *inside* the tarball, i.e. with the
        // `vodka/` prefix that the real Linux release asset ships.
        let file = tempfile::tempfile().unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(enc);
        for (path, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, path, std::io::Cursor::new(*data))
                .unwrap();
        }
        let encoder = tar.into_inner().unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn tarball_releases_strip_the_vodka_prefix_and_build_a_package() {
        let launcher_path = format!("vodka/{}", super::launcher_name());
        let file = tarball(&[
            ("vodka/vodka.exe", b"new core"),
            (launcher_path.as_str(), b"new launcher"),
            ("vodka/README.md", b"updated readme"),
        ]);
        let package = unpack(file, None).unwrap();
        assert_eq!(package.launcher.as_deref(), Some(b"new launcher".as_slice()));
        assert!(package.vodka);
        let names: Vec<&Path> = package.entries.iter().map(|(p, _)| p.as_path()).collect();
        // The vodka/ prefix is gone; the launcher itself is not a payload entry.
        assert!(names.contains(&Path::new("vodka.exe")));
        assert!(names.contains(&Path::new("README.md")));
        assert!(!names.iter().any(|p| p.file_name().unwrap() == super::launcher_name()));
    }

    #[test]
    fn read_archive_detects_the_format_from_magic_bytes() {
        // ZIP magic -> ZIP reader.
        let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        zip.start_file("vodka.exe", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"core").unwrap();
        let file = zip.finish().unwrap();
        let entries = read_archive(file).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0.as_path(), Path::new("vodka.exe"));

        // GZIP magic -> tar reader.
        let file = tarball(&[("vodka/vodka.exe", b"core")]);
        let entries = read_archive(file).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0.as_path(), Path::new("vodka.exe"));
    }

    #[test]
    fn unknown_archive_magic_is_rejected() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"\x00\x01not an archive at all").unwrap();
        let err = unpack(file, None).unwrap_err();
        assert!(err.to_string().contains("Unknown archive format"), "{}", err);
    }

    #[cfg(windows)]
    fn deny_rename(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        File::options().read(true).share_mode(1).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn stage_before_replacing_and_retry_after_real_windows_sharing_violations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let current = root.join("portable.exe");
        let canonical = root.join(super::launcher_name());
        let core = root.join("vodka.exe");
        let shaders = root.join("shader-replace");
        fs::write(&current, b"portable").unwrap();
        fs::write(&canonical, b"installed").unwrap();
        fs::write(&core, b"original").unwrap();
        let locked = deny_rename(&core);
        let attempt = || apply(package(), root, Some(&current), |_| panic!("stale launch"));

        // A late staging error must be reported before even attempting to move the core.
        fs::write(&shaders, b"obstruction").unwrap();
        let error = attempt().unwrap_err();
        assert!(error.to_string().contains("Not a directory"));
        assert_eq!(fs::read(&shaders).unwrap(), b"obstruction");
        fs::remove_file(&shaders).unwrap();
        assert!(attempt().unwrap_err().to_string().contains("vodka.exe"));
        assert_eq!(fs::read(&core).unwrap(), b"original");
        drop(locked);

        let locked = deny_rename(&canonical);
        for _ in 0..2 {
            let err = attempt().unwrap_err();
            let launcher = super::launcher_name().to_owned();
            assert!(err.to_string().contains(&launcher));
            assert_eq!(fs::read(&core).unwrap(), b"original");
            assert_eq!(fs::read(&canonical).unwrap(), b"installed");
            assert_eq!(fs::read(&current).unwrap(), b"portable");
            assert_eq!(fs::read_dir(root).unwrap().count(), 3);
        }
        drop(locked);
        apply(package(), root, Some(&current), |target| {
            assert_eq!(target, canonical);
            assert_eq!(fs::read(target)?, b"new launcher");
            assert_eq!(fs::read(&current)?, b"new launcher");
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(core).unwrap(), b"new core");
    }

    #[test]
    fn missing_staged_file_after_backup_restores_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("vodka.exe");
        fs::write(&dest, b"original").unwrap();
        let mut journal = Journal {
            backups: tempfile::tempdir_in(dir.path()).unwrap(),
            changed: Vec::new(),
            created: Vec::new(),
        };
        let staged = stage(&dest, b"new").unwrap();
        fs::rename(staged.path(), dir.path().join("moved")).unwrap();
        let err = journal.replace(&dest, staged, b"new", false).unwrap_err();
        assert!(!dest.exists());
        assert!(journal.restore(err).to_string().contains("Installing"));
        assert_eq!(fs::read(dest).unwrap(), b"original");
    }

    #[test]
    fn rollback_keeps_a_recreated_retired_file_and_the_original() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("shader.dxil");
        fs::write(&dest, b"original").unwrap();
        let mut journal = Journal {
            backups: tempfile::tempdir_in(root.path()).unwrap(),
            changed: Vec::new(),
            created: Vec::new(),
        };
        let backup = journal.backups.path().join("0");
        journal.retire(&dest).unwrap();
        fs::write(&dest, b"another process").unwrap();
        let error = journal.restore(anyhow!("failed update")).to_string();
        assert_eq!(fs::read(dest).unwrap(), b"another process");
        assert_eq!(fs::read(&backup).unwrap(), b"original");
        assert!(error.contains(&backup.display().to_string()));
    }

    #[test]
    fn failed_launch_preserves_files_replaced_by_another_process() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let current = root.join(super::launcher_name());
        let script = root.join("scripts/get-runtimes.ps1");
        let shader = root.join("shader-replace/0123456789abcdef.pixel.dxil");
        fs::write(&current, b"original launcher").unwrap();
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, b"original script").unwrap();
        let error = apply(package(), root, Some(&current), |_| {
            fs::remove_file(&script)?;
            fs::write(&script, b"another script")?;
            fs::write(&shader, b"another shader")?;
            bail!("launch failed")
        })
        .unwrap_err();
        assert_eq!(fs::read(&script).unwrap(), b"another script");
        assert_eq!(fs::read(&shader).unwrap(), b"another shader");
        assert_eq!(fs::read(&current).unwrap(), b"original launcher");
        let recovery = fs::read_dir(root)
            .unwrap()
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".vodka-restore-")
            })
            .unwrap();
        assert!(
            error
                .to_string()
                .contains(&recovery.path().display().to_string())
        );
        assert!(
            fs::read_dir(recovery.path())
                .unwrap()
                .flatten()
                .any(|entry| fs::read(entry.path()).unwrap() == b"original script")
        );
    }

    #[test]
    fn rollback_accepts_an_already_removed_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let current = root.join(super::launcher_name());
        fs::write(&current, b"old").unwrap();
        let err = apply(package(), root, Some(&current), |_| {
            fs::remove_file(root.join("vodka.exe"))?;
            bail!("launch failed")
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "launch failed");
        assert_eq!(fs::read(current).unwrap(), b"old");
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn blocked_restore_keeps_originals_even_after_launcher_cleanup() {
        for separate in [false, true] {
            check_blocked_restore(separate, false);
            check_blocked_restore(separate, true);
        }
    }

    #[cfg(windows)]
    fn check_blocked_restore(separate: bool, lock_original: bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let core = root.join("vodka.exe");
        let portable = tempfile::tempdir().unwrap();
        let launcher_dir = if separate { portable.path() } else { root };
        let current = launcher_dir.join(super::launcher_name());
        let previous = b"MZ...VODKA-BUILD-ID:123456789abc-20261212000000;launcher-config.json";
        fs::write(&current, previous).unwrap();
        fs::write(&core, b"original").unwrap();
        let mut locks = None;
        let error = apply(package(), root, Some(&current), |_| {
            let locked = if lock_original {
                append_suffix(&current, ".old")
            } else {
                current.clone()
            };
            locks = Some((deny_rename(&core), deny_rename(&locked)));
            bail!("launch failed")
        })
        .unwrap_err()
        .to_string();
        drop(locks);
        cleanup_backup(&append_suffix(&current, ".old"));
        assert!(error.contains("launch failed") && error.contains("Could not restore"));
        assert!(!root.join("scripts").exists());
        assert!(!root.join("shader-replace").exists());
        let mut originals = Vec::new();
        for entry in fs::read_dir(root)
            .unwrap()
            .chain(fs::read_dir(portable.path()).unwrap())
            .flatten()
        {
            if entry.path().is_dir() {
                for backup in fs::read_dir(entry.path()).unwrap().flatten() {
                    assert!(error.contains(&backup.path().display().to_string()));
                    originals.push(fs::read(backup.path()).unwrap());
                }
            }
        }
        assert!(originals.contains(&b"original".to_vec()));
        assert!(originals.contains(&previous.to_vec()));
    }

    #[test]
    fn failed_self_replace_or_start_restores_files_and_pruned_shaders() {
        for blocked in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let current = root.join("renamed.exe");
            let old = append_suffix(&current, ".old");
            let original = [
                "vodka.exe",
                "renamed.exe",
                super::launcher_name(),
                "shader-replace/adc5c689b0552cc2.mesh.dxil",
                "mods/sample.dll",
                "cache/file",
                "data/settings.ini",
            ];
            for name in original {
                let path = root.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, name).unwrap();
            }
            if blocked {
                fs::write(&old, b"previous").unwrap();
            }
            let mut called = false;
            let error = apply(package(), root, Some(&current), |target| {
                called = true;
                assert_eq!(fs::read(target).unwrap(), b"new launcher");
                assert_eq!(fs::read(&current).unwrap(), b"new launcher");
                bail!("synthetic launch failure")
            });
            assert!(error.is_err());
            assert_eq!(called, !blocked);
            assert_eq!(old.exists(), blocked);
            if blocked {
                assert_eq!(fs::read(&old).unwrap(), b"previous");
                assert!(error.unwrap_err().to_string().contains("reopen VODKA"));
            }
            for name in original {
                assert_eq!(fs::read(root.join(name)).unwrap(), name.as_bytes());
            }
            assert!(!root.join("scripts").exists());
            assert!(
                !root
                    .join("shader-replace/0123456789abcdef.pixel.dxil")
                    .exists()
            );
        }
    }

    #[test]
    fn successful_install_preserves_unrelated_shader_and_user_state() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let current = root.join(super::launcher_name());
        fs::write(&current, b"old launcher").unwrap();
        let custom = [
            "shader-replace/1111222233334444.pixel.dxil",
            "data/settings.ini",
            "larp.exe",
            "mods/vise.dll",
            "cache/test",
            "launcher-config.json",
            "saves/slot",
        ];
        for name in custom {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
        apply(package(), root, Some(&current), |path| {
            assert_eq!(path, current);
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new launcher");
        assert_eq!(
            fs::read(append_suffix(&current, ".old")).unwrap(),
            b"old launcher"
        );
        for name in custom {
            assert_eq!(fs::read(root.join(name)).unwrap(), name.as_bytes());
        }
    }

    #[test]
    #[ignore = "Pass an official release ZIP and its tag via VODKA_TEST_RELEASE_ZIP and VODKA_TEST_RELEASE_TAG"]
    fn verify_downloaded_history_fixture() {
        let file = File::open(std::env::var_os("VODKA_TEST_RELEASE_ZIP").unwrap()).unwrap();
        let tag = std::env::var("VODKA_TEST_RELEASE_TAG").unwrap();
        let package = unpack(file, Some(&tag)).unwrap();
        assert!(package.vodka && package.launcher.is_some());
        assert!(
            package
                .entries
                .iter()
                .any(|(rel, _)| rel.starts_with("shader-replace"))
        );

        // Exercise the actual replacement journal with release-sized files.
        // Keep the fixture hermetic: validate the launch target, never run it.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let current = root.join(super::launcher_name());
        let core = root.join("vodka.exe");
        fs::write(&current, b"previous launcher").unwrap();
        fs::write(&core, b"previous runtime").unwrap();
        let config = root.join("launcher-config.json");
        fs::write(&config, b"preserve me").unwrap();
        apply(package, root, Some(&current), |target| {
            ensure!(target == current, "Wrong restart path");
            history::verify_pair(&tag, &fs::read(&core)?, &fs::read(target)?)
        })
        .unwrap();
        assert_eq!(fs::read(&config).unwrap(), b"preserve me");
        assert_eq!(
            fs::read(append_suffix(&current, ".old")).unwrap(),
            b"previous launcher"
        );
    }

    // -----------------------------------------------------------------------
    // ensure_execute unit tests
    // -----------------------------------------------------------------------

    #[test]
    #[cfg(unix)]
    fn ensure_execute_adds_missing_execute_bits() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("no-execute.bin");
        fs::write(&target, b"binary").unwrap();

        // Set mode 0o600 (rw-------), no execute bit.
        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o600);
        fs::set_permissions(&target, perms).unwrap();

        // Before: no execute.
        let before = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(before & 0o111, 0);

        let fixed = ensure_execute(&target).unwrap();
        assert!(fixed, "should report that execute was added");

        // After: execute bits present.
        let after = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert!(after & 0o111 != 0, "mode {:o} should have execute", after);
    }

    #[test]
    #[cfg(unix)]
    fn ensure_execute_noop_when_execute_present() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("with-execute.bin");
        fs::write(&target, b"binary").unwrap();

        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o755);
        fs::set_permissions(&target, perms).unwrap();

        assert!(!ensure_execute(&target).unwrap());
    }

    #[test]
    #[cfg(unix)]
    fn ensure_execute_fixes_group_execute_only() {
        // Mode 0o620: rw- w-- ---  (owner rw, group w, others none).
        // No execute at all.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("group-w-only.bin");
        fs::write(&target, b"binary").unwrap();

        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o620);
        fs::set_permissions(&target, perms).unwrap();

        let before = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(before & 0o111, 0);

        assert!(ensure_execute(&target).unwrap());
    }

    #[test]
    #[cfg(unix)]
    fn ensure_execute_preserves_other_bits() {
        // Mode 0o640 (rw-r-----) — execute bits are missing from all three
        // groups. ensure_execute should add them without disturbing existing
        // read/write bits. 0o640 | 0o111 = 0o751.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("setuid.bin");
        fs::write(&target, b"binary").unwrap();

        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o640);
        fs::set_permissions(&target, perms).unwrap();

        ensure_execute(&target).unwrap();

        let after = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        // Owner bits: rw- → rwx (0o600 | 0o111 = 0o700, at least rw- preserved).
        assert!((after & 0o700) >= 0o600, "owner bits {:o} should preserve rw-", after & 0o700);
        // Group read preserved (0o040) even though group execute (0o020) was added.
        assert_eq!(after & 0o040, 0o040);
        // All three execute bits present (0o111 added to the original mode).
        assert_eq!(after & 0o111, 0o111);
    }

    // -----------------------------------------------------------------------
    // apply integration test for the permission fix
    // -----------------------------------------------------------------------

    #[test]
    fn apply_fixes_target_permissions_before_launch() {
        // Simulates the real bug: a temp file created by stage() has
        // mode 0o600 (no execute), which causes EACCES when launched.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        // Create target file with 0o600 — the bug condition.
        let target = root.join(super::launcher_name());
        fs::write(&target, b"original").unwrap();
        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o600);
        fs::set_permissions(&target, perms).unwrap();

        let before = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(before, 0o600);

        // Apply with a launch closure that verifies the fix was applied.
        apply(package(), root, Some(&target), |launch_target| {
            // The launch target should be the same file we set up.
            assert_eq!(launch_target, target);

            // Permissions should have execute bits now.
            let mode = fs::metadata(launch_target)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert!(
                mode & 0o111 != 0,
                "launch target mode {:o} should have execute bits (was {:o})",
                mode,
                before
            );

            Ok(())
        })
        .unwrap();

        // Verify the file was backed up.
        let old = append_suffix(&target, ".old");
        assert!(old.exists(), "original should be .old");
    }

    #[test]
    fn apply_noop_when_target_already_has_execute() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let target = root.join(super::launcher_name());
        fs::write(&target, b"original").unwrap();

        // Set mode 0o755 — already has execute.
        let mut perms = fs::metadata(&target)
            .unwrap()
            .permissions()
            .clone();
        #[cfg(unix)]
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o755);
        fs::set_permissions(&target, perms).unwrap();

        let _fixed = false;
        apply(package(), root, Some(&target), |_| {
            Ok(())
        })
        .unwrap();

        // Verify the target still has the correct content.
        assert_eq!(fs::read(&target).unwrap(), b"new launcher");
    }
}
