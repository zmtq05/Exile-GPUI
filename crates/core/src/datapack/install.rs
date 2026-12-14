//! Validate in a private directory on the same volume before replacing the live pack.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::Path,
    sync::atomic::{AtomicU8, Ordering},
};

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use super::{DataPack, LoadError, Meta, manifest::Pack};
use crate::{game::Game, paths::datapack_dir_name};

const MAX_ENTRIES: usize = 20_000;
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;

const CANCELLABLE: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTING: u8 = 2;

/// Cancellation and the start of the disk swap compete for the same state transition.
#[derive(Default)]
pub struct InstallCancellation(AtomicU8);

impl InstallCancellation {
    pub fn request_cancel(&self) -> bool {
        self.transition(CANCELLED)
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed) == CANCELLED
    }

    pub fn is_committing(&self) -> bool {
        self.0.load(Ordering::Relaxed) == COMMITTING
    }

    fn begin_commit(&self) -> Result<(), InstallError> {
        if self.transition(COMMITTING) {
            Ok(())
        } else {
            Err(InstallError::Cancelled)
        }
    }

    fn transition(&self, next: u8) -> bool {
        self.0
            .compare_exchange(CANCELLABLE, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    #[error("데이터 팩 ZIP을 풀 수 없습니다")]
    Archive,
    #[error("데이터 팩 ZIP에 허용되지 않는 항목이 있습니다")]
    Entry,
    #[error("데이터 팩 ZIP의 크기 또는 항목 수가 제한을 넘었습니다")]
    Limit,
    #[error("데이터 팩의 파일 목록이나 해시가 일치하지 않습니다")]
    Integrity,
    #[error("데이터 팩 내용을 읽을 수 없습니다")]
    InvalidPack,
    #[error("이 데이터 팩을 읽으려면 최신 프로그램이 필요합니다")]
    NewerFormat,
    #[error("데이터 팩 폴더를 교체하거나 복구하지 못했습니다")]
    Replace,
    #[error("데이터 팩 ZIP 파일을 열 수 없습니다")]
    Open,
    #[error("데이터 팩 파일을 디스크에 쓰지 못했습니다")]
    Write,
    #[error("데이터 팩 설치가 취소되었습니다")]
    Cancelled,
}

/// A remaining backup is either the only live copy or a prior pack awaiting cleanup.
pub fn recover(home: &Path, game: Game) -> Result<(), InstallError> {
    let live = home.join(datapack_dir_name(game));
    let previous = live.with_extension("prev");
    if !directory_exists(&previous)? {
        return Ok(());
    }
    let result = if directory_exists(&live)? {
        fs::remove_dir_all(previous)
    } else {
        fs::rename(previous, live)
    };
    result.map_err(|_| InstallError::Replace)
}

fn directory_exists(path: &Path) -> Result<bool, InstallError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(InstallError::Replace),
    }
}

/// The caller has already verified the streamed ZIP size and hash and holds the startup lock.
pub fn extract_and_install(
    home: &Path,
    zip_path: &Path,
    pack: &Pack,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    let root = datapack_dir_name(pack.game);
    let staging = tempfile::tempdir_in(home).map_err(|_| InstallError::Replace)?;
    let staged = staging.path().join(root);
    let files = extract(zip_path, &staged, root, cancel)?;

    if !files
        .get("meta.json")
        .is_some_and(|hash| hash.eq_ignore_ascii_case(&pack.meta_sha256))
    {
        return Err(InstallError::Integrity);
    }
    let loaded = DataPack::load(&staged, pack.game).map_err(|error| match error {
        LoadError::NewerFormat { .. } => InstallError::NewerFormat,
        _ => InstallError::InvalidPack,
    })?;
    if loaded.meta.game != pack.game
        || loaded.meta.format_version != pack.format_version
        || loaded.meta.patch != pack.patch
    {
        return Err(InstallError::Integrity);
    }
    verify_files(&loaded.meta, &files, cancel)?;
    replace_live(staging, &staged, &home.join(root), cancel)
}

fn replace_live(
    staging: tempfile::TempDir,
    staged: &Path,
    live: &Path,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    let previous = live.with_extension("prev");
    let directories = directory_exists(live).and_then(|had_live| {
        directory_exists(&previous).map(|had_previous| (had_live, had_previous))
    });
    let (had_live, had_previous) = directories.map_err(|error| {
        if cancel.is_cancelled() {
            InstallError::Cancelled
        } else {
            error
        }
    })?;
    cancel.begin_commit()?;
    let displaced = if had_live {
        // Keep an existing `.prev` intact until the replacement is live, in case moving `live` fails.
        let displaced = if had_previous {
            staging.path().join("replaced")
        } else {
            previous.clone()
        };
        fs::rename(live, &displaced).map_err(|_| InstallError::Replace)?;
        Some(displaced)
    } else {
        None
    };
    if fs::rename(staged, live).is_err() {
        if let Some(displaced) = displaced
            && fs::rename(&displaced, live).is_err()
            && had_previous
        {
            // Keep the displaced live pack on disk if rolling back its name also fails.
            let _ = staging.keep();
        }
        return Err(InstallError::Replace);
    }
    if had_live || had_previous {
        let _ = fs::remove_dir_all(&previous);
    }
    Ok(())
}

fn check_cancel(cancel: &InstallCancellation) -> Result<(), InstallError> {
    if cancel.is_cancelled() {
        return Err(InstallError::Cancelled);
    }
    Ok(())
}

/// Records a write failure so `io::copy` errors split into ZIP read errors and local disk errors.
struct HashingWriter {
    output: BufWriter<File>,
    hash: Sha256,
    failed: bool,
}

impl Write for HashingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self
            .output
            .write(bytes)
            .inspect_err(|_| self.failed = true)?;
        self.hash.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

fn extract(
    zip_path: &Path,
    staged: &Path,
    root: &str,
    cancel: &InstallCancellation,
) -> Result<HashMap<String, String>, InstallError> {
    let zip = File::open(zip_path).map_err(|_| InstallError::Open)?;
    let mut archive = ZipArchive::new(zip).map_err(|_| InstallError::Archive)?;
    if archive.has_duplicate_names() {
        return Err(InstallError::Entry);
    }
    if archive.len() > MAX_ENTRIES {
        return Err(InstallError::Limit);
    }
    let mut seen = HashSet::new();
    let mut files = HashMap::new();
    let mut remaining = MAX_EXTRACTED_BYTES;
    for index in 0..archive.len() {
        check_cancel(cancel)?;
        let mut entry = archive.by_index(index).map_err(|_| InstallError::Archive)?;
        let enclosed = entry.enclosed_name().ok_or(InstallError::Entry)?;
        let relative = enclosed
            .strip_prefix(root)
            .map_err(|_| InstallError::Entry)?;
        let name = entry.name().map_err(|_| InstallError::Entry)?;
        let name = name.strip_suffix('/').unwrap_or(&name);
        if entry.is_symlink()
            || !name.split('/').all(safe_component)
            || !seen.insert(name.to_lowercase())
        {
            return Err(InstallError::Entry);
        }
        let path = staged.join(relative);
        let size = entry.size();
        remaining = remaining.checked_sub(size).ok_or(InstallError::Limit)?;
        if entry.is_dir() {
            if size != 0 {
                return Err(InstallError::Entry);
            }
            fs::create_dir_all(path).map_err(|_| InstallError::Write)?;
            continue;
        }
        let member = name
            .strip_prefix(root)
            .and_then(|name| name.strip_prefix('/'))
            .ok_or(InstallError::Entry)?
            .to_owned();
        fs::create_dir_all(path.parent().ok_or(InstallError::Entry)?)
            .map_err(|_| InstallError::Write)?;
        let mut output = HashingWriter {
            output: BufWriter::new(File::create_new(path).map_err(|_| InstallError::Write)?),
            hash: Sha256::new(),
            failed: false,
        };
        let written = io::copy(&mut (&mut entry).take(size), &mut output).map_err(|_| {
            if output.failed {
                InstallError::Write
            } else {
                InstallError::Archive
            }
        })?;
        if written != size || entry.read(&mut [0]).map_err(|_| InstallError::Archive)? != 0 {
            return Err(InstallError::Limit);
        }
        output.flush().map_err(|_| InstallError::Write)?;
        let mut hash = String::with_capacity(64);
        for byte in output.hash.finalize() {
            write!(hash, "{byte:02x}").expect("writing to a string cannot fail");
        }
        files.insert(member, hash);
    }
    Ok(files)
}

/// Win32 also resolves devices and alternate streams inside otherwise enclosed paths.
fn safe_component(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn verify_files(
    meta: &Meta,
    files: &HashMap<String, String>,
    cancel: &InstallCancellation,
) -> Result<(), InstallError> {
    if files.len() != meta.files.len() + 1 {
        return Err(InstallError::Integrity);
    }
    for (name, actual) in files {
        if name == "meta.json" {
            continue;
        }
        check_cancel(cancel)?;
        let expected = meta
            .files
            .get(name)
            .and_then(|hash| hash.strip_prefix("sha256:"))
            .ok_or(InstallError::Integrity)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(InstallError::Integrity);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::sources::file_hash;
    use std::{io::Cursor, path::PathBuf};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    const GAME: Game = Game::Poe1;
    const ROOT: &str = "datapack";
    const FIXTURE_FILES: &[&str] = &[
        "game/gems.json",
        "game/names.json",
        "game/quest_rewards.json",
        "game/regex_ko.json",
        "guide/.gitkeep",
        "vendor/LICENSE-vendor-data",
        "vendor/vendor_rewards.ko.json",
    ];

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/datapack-mini")
            .join(name)
    }

    fn fixture_zip(home: &Path, extra: Option<&str>, change_vendor_file: bool) -> (PathBuf, Pack) {
        let mut meta: Meta =
            serde_json::from_slice(&fs::read(fixture("meta.json")).unwrap()).unwrap();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for name in FIXTURE_FILES {
            let source = fixture(name);
            meta.files.insert(
                (*name).into(),
                format!("sha256:{}", file_hash(&source).unwrap()),
            );
            zip.start_file(format!("{ROOT}/{name}"), options).unwrap();
            let bytes = if change_vendor_file && *name == "vendor/LICENSE-vendor-data" {
                b"modified license".to_vec()
            } else {
                fs::read(source).unwrap()
            };
            zip.write_all(&bytes).unwrap();
        }
        zip.start_file(format!("{ROOT}/meta.json"), options)
            .unwrap();
        zip.write_all(&serde_json::to_vec(&meta).unwrap()).unwrap();
        if let Some(name) = extra {
            zip.start_file(name, options).unwrap();
            zip.write_all(b"extra").unwrap();
        }
        let path = home.join("fixture.zip");
        fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        let mut archive = ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut meta_bytes = Vec::new();
        archive
            .by_name("datapack/meta.json")
            .unwrap()
            .read_to_end(&mut meta_bytes)
            .unwrap();
        let meta_path = home.join("expected-meta.json");
        fs::write(&meta_path, meta_bytes).unwrap();
        let pack = Pack {
            game: GAME,
            format_version: meta.format_version,
            patch: meta.patch,
            file: "fixture.zip".into(),
            size: fs::metadata(&path).unwrap().len(),
            sha256: file_hash(&path).unwrap(),
            meta_sha256: file_hash(&meta_path).unwrap(),
        };
        (path, pack)
    }

    #[test]
    fn cancellation_and_commit_are_mutually_exclusive() {
        let cancelled = InstallCancellation::default();
        assert!(cancelled.request_cancel());
        assert_eq!(cancelled.begin_commit(), Err(InstallError::Cancelled));
        assert!(cancelled.is_cancelled());
        assert!(!cancelled.is_committing());

        let committing = InstallCancellation::default();
        committing.begin_commit().unwrap();
        assert!(!committing.request_cancel());
        assert!(!committing.is_cancelled());
        assert!(committing.is_committing());
    }

    #[test]
    fn accepted_cancel_takes_priority_over_an_invalid_backup_path() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&live).unwrap();
        fs::write(live.join("old-file"), b"live pack").unwrap();
        fs::write(&previous, b"invalid backup").unwrap();

        let cancelled = InstallCancellation::default();
        assert!(cancelled.request_cancel());
        for (cancel, expected) in [
            (InstallCancellation::default(), InstallError::Replace),
            (cancelled, InstallError::Cancelled),
        ] {
            let staging = tempfile::tempdir_in(home.path()).unwrap();
            let staged = staging.path().join(ROOT);
            fs::create_dir(&staged).unwrap();

            assert_eq!(
                replace_live(staging, &staged, &live, &cancel),
                Err(expected)
            );
            assert!(!cancel.is_committing());
            assert_eq!(fs::read(live.join("old-file")).unwrap(), b"live pack");
            assert_eq!(fs::read(&previous).unwrap(), b"invalid backup");
        }
    }

    #[test]
    fn installs_and_replaces_a_pack() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let (zip, pack) = fixture_zip(home, None, false);
        let live = home.join(ROOT);
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        fs::write(live.join("old-file"), b"old pack").unwrap();
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert!(!live.join("old-file").exists());
        assert!(!live.with_extension("prev").exists());
    }

    #[test]
    fn keeps_a_backup_until_the_replacement_is_verified() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let live = home.join(ROOT);
        let previous = live.with_extension("prev");
        for dir in [&live, &previous] {
            fs::create_dir(dir).unwrap();
            fs::write(dir.join("meta.json"), b"old pack").unwrap();
        }
        let (zip, mut pack) = fixture_zip(home, None, false);
        let good_hash = std::mem::replace(&mut pack.meta_sha256, "0".repeat(64));
        assert_eq!(
            extract_and_install(home, &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Integrity),
        );
        assert_eq!(fs::read(previous.join("meta.json")).unwrap(), b"old pack");

        pack.meta_sha256 = good_hash;
        extract_and_install(home, &zip, &pack, &InstallCancellation::default()).unwrap();
        assert_eq!(DataPack::load(&live, GAME).unwrap().meta.patch, pack.patch);
        assert!(!previous.exists());
    }

    #[test]
    fn rejects_zip_slip_and_windows_aliases() {
        let home = tempfile::tempdir().unwrap();
        for name in [
            "../escape",
            "/absolute",
            "C:/absolute",
            "other/file",
            "datapack/guide/../escape",
            "datapack/guide/NUL.txt",
            "datapack/guide/extra:stream",
            "datapack/GAME/names.json",
        ] {
            let (zip, pack) = fixture_zip(home.path(), Some(name), false);
            assert_eq!(
                extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
                Err(InstallError::Entry),
                "{name}",
            );
            assert!(!home.path().join(ROOT).exists());
        }
    }

    #[test]
    fn rejects_extra_files_and_hash_mismatches_before_replacing() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        fs::create_dir(&live).unwrap();
        fs::write(live.join("meta.json"), b"old pack").unwrap();
        for (extra, changed, wrong_meta_hash) in [
            (Some("datapack/extra"), false, false),
            (None, true, false),
            (None, false, true),
        ] {
            let (zip, mut pack) = fixture_zip(home.path(), extra, changed);
            if wrong_meta_hash {
                pack.meta_sha256 = "0".repeat(64);
            }
            assert_eq!(
                extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
                Err(InstallError::Integrity),
            );
            assert_eq!(fs::read(live.join("meta.json")).unwrap(), b"old pack");
            assert!(!live.with_extension("prev").exists());
        }
    }

    #[test]
    fn rejects_excessive_uncompressed_size() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let mut bytes = fs::read(&zip).unwrap();
        let directory = bytes
            .windows(4)
            .position(|signature| signature == b"PK\x01\x02")
            .unwrap();
        // The first central-directory record declares an uncompressed size above the total limit.
        bytes[directory + 24..directory + 28]
            .copy_from_slice(&((MAX_EXTRACTED_BYTES + 1) as u32).to_le_bytes());
        fs::write(&zip, bytes).unwrap();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Limit),
        );
    }

    #[test]
    fn extraction_write_failures_are_local_errors() {
        let home = tempfile::tempdir().unwrap();
        let (zip, _) = fixture_zip(home.path(), None, false);
        // A file where the staging folder should be stops every write below it.
        let blocker = home.path().join("blocker");
        fs::write(&blocker, b"").unwrap();
        assert_eq!(
            extract(
                &zip,
                &blocker.join(ROOT),
                ROOT,
                &InstallCancellation::default()
            ),
            Err(InstallError::Write),
        );
    }

    #[test]
    fn recovers_the_backup_then_cleans_it_up_if_a_live_pack_exists() {
        let home = tempfile::tempdir().unwrap();
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("meta.json"), b"previous").unwrap();
        recover(home.path(), GAME).unwrap();
        assert_eq!(fs::read(live.join("meta.json")).unwrap(), b"previous");
        assert!(!previous.exists());

        fs::create_dir(&previous).unwrap();
        fs::write(live.join("meta.json"), b"current").unwrap();
        recover(home.path(), GAME).unwrap();
        assert_eq!(fs::read(live.join("meta.json")).unwrap(), b"current");
        assert!(!previous.exists());
    }

    #[cfg(windows)]
    #[test]
    fn keeps_the_backup_if_moving_a_locked_live_pack_fails() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = home.path().join(ROOT);
        let previous = live.with_extension("prev");
        fs::create_dir(&live).unwrap();
        fs::write(live.join("meta.json"), b"damaged").unwrap();
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("meta.json"), b"healthy backup").unwrap();

        let _lock = File::open(live.join("meta.json")).unwrap();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Replace),
        );
        assert_eq!(
            fs::read(previous.join("meta.json")).unwrap(),
            b"healthy backup"
        );
        assert_eq!(fs::read(live.join("meta.json")).unwrap(), b"damaged");
    }

    /// Appends entries to a fixture ZIP. `extract_and_install` trusts the caller's ZIP hash check.
    fn append(zip: &Path, add: impl FnOnce(&mut ZipWriter<File>)) {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(zip)
            .unwrap();
        let mut writer = ZipWriter::new_append(file).unwrap();
        add(&mut writer);
        writer.finish().unwrap();
    }

    fn with_live_pack(home: &Path) -> PathBuf {
        let live = home.join(ROOT);
        fs::create_dir(&live).unwrap();
        fs::write(live.join("old-file"), b"live pack").unwrap();
        live
    }

    fn assert_live_pack_untouched(live: &Path) {
        assert_eq!(fs::read(live.join("old-file")).unwrap(), b"live pack");
        assert!(!live.with_extension("prev").exists());
    }

    #[test]
    fn missing_or_corrupt_archives_leave_the_live_pack() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let cancel = InstallCancellation::default();

        let missing = home.path().join("missing.zip");
        assert_eq!(
            extract_and_install(home.path(), &missing, &pack, &cancel),
            Err(InstallError::Open)
        );
        fs::write(&zip, b"not a zip archive").unwrap();
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &cancel),
            Err(InstallError::Archive)
        );
        assert_live_pack_untouched(&live);
    }

    #[test]
    fn rejects_a_pack_whose_meta_disagrees_with_the_manifest() {
        let home = tempfile::tempdir().unwrap();
        let (zip, mut pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let check = |pack: &Pack| {
            assert_eq!(
                extract_and_install(home.path(), &zip, pack, &InstallCancellation::default()),
                Err(InstallError::Integrity)
            );
            assert_live_pack_untouched(&live);
        };
        let patch = std::mem::replace(&mut pack.patch, "0.0.0.0".into());
        check(&pack);
        pack.patch = patch;
        pack.format_version += 1;
        check(&pack);
    }

    #[test]
    fn cancelled_install_stops_before_touching_the_live_pack() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        let live = with_live_pack(home.path());
        let cancel = InstallCancellation::default();
        assert!(cancel.request_cancel());
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &cancel),
            Err(InstallError::Cancelled)
        );
        assert_live_pack_untouched(&live);
    }

    #[test]
    fn rejects_symlink_entries() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        append(&zip, |writer| {
            writer
                .add_symlink(
                    format!("{ROOT}/guide/link"),
                    "../../outside",
                    SimpleFileOptions::default(),
                )
                .unwrap();
        });
        assert_eq!(
            extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()),
            Err(InstallError::Entry)
        );
        assert!(!home.path().join(ROOT).exists());
    }

    #[test]
    fn explicit_directory_entries_are_allowed_but_must_be_empty() {
        let home = tempfile::tempdir().unwrap();
        let (zip, pack) = fixture_zip(home.path(), None, false);
        append(&zip, |writer| {
            writer
                .add_directory(format!("{ROOT}/guide/empty/"), SimpleFileOptions::default())
                .unwrap();
        });
        extract_and_install(home.path(), &zip, &pack, &InstallCancellation::default()).unwrap();
        assert!(home.path().join(ROOT).join("guide/empty").is_dir());
    }
}
