use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256, Sha512};

use crate::error::{self, ApgError, Result};
use crate::pkgbuild::PkgbuildInfo;

const EXCLUDED_FROM_SRC_COPY: &[&str] = &["APGBUILD", "PKGBUILD", "src", "pkg"];

pub fn prepare_srcdir(
    startdir: &Path,
    info: &PkgbuildInfo,
    clean: bool,
    offline: bool,
) -> Result<PathBuf> {
    let srcdir = startdir.join("src");

    if clean && srcdir.exists() {
        remove_dir_all_writable(&srcdir)?;
    }

    if srcdir.exists() {
        return Ok(srcdir);
    }
    fs::create_dir_all(&srcdir).map_err(|e| error::io(&srcdir, e))?;

    if let Err(err) = populate_srcdir(startdir, &srcdir, info, offline) {
        let _ = remove_dir_all_writable(&srcdir);
        return Err(err);
    }

    Ok(srcdir)
}

fn populate_srcdir(
    startdir: &Path,
    srcdir: &Path,
    info: &PkgbuildInfo,
    offline: bool,
) -> Result<()> {
    for entry in fs::read_dir(startdir).map_err(|e| error::io(startdir, e))? {
        let entry = entry.map_err(|e| error::io(startdir, e))?;
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if EXCLUDED_FROM_SRC_COPY.iter().any(|n| *n == name) || name.ends_with(".install") {
            continue;
        }
        let dest = srcdir.join(&file_name);
        copy_recursive(&entry.path(), &dest)?;
    }

    resolve_sources(startdir, srcdir, info, offline)
}

pub fn fetch_sources(startdir: &Path, info: &PkgbuildInfo) -> Result<()> {
    for (idx, entry) in info.source.iter().enumerate() {
        let (rename, location) = split_source_entry(entry);
        let location = strip_fragment(&location);

        if is_unsupported_scheme(&location) {
            return Err(ApgError::UnsupportedSource(entry.clone()));
        }

        if is_url(&location) {
            let filename = rename.unwrap_or_else(|| basename_from_url(&location));
            let cached = fetch_verified(info, idx, &location, &filename, false)?;
            println!("apgbuild: cached {}", cached.display());
        } else {
            let filename = rename.unwrap_or_else(|| location.clone());
            let found = find_local_file(startdir, &filename)
                .ok_or_else(|| ApgError::SourceNotFound(filename.clone()))?;
            if found.is_file() {
                verify_checksum(info, idx, &filename, &found)?;
            }
        }
    }
    Ok(())
}

fn resolve_sources(
    startdir: &Path,
    srcdir: &Path,
    info: &PkgbuildInfo,
    offline: bool,
) -> Result<()> {
    for (idx, entry) in info.source.iter().enumerate() {
        let (rename, location) = split_source_entry(entry);
        let location = strip_fragment(&location);

        if is_unsupported_scheme(&location) {
            return Err(ApgError::UnsupportedSource(entry.clone()));
        }

        if is_url(&location) {
            let filename = rename.unwrap_or_else(|| basename_from_url(&location));
            let dest = srcdir.join(&filename);
            if dest.exists() {
                continue;
            }
            let cached = fetch_verified(info, idx, &location, &filename, offline)?;
            fs::copy(&cached, &dest).map_err(|e| error::io(&dest, e))?;
            if archive_kind(&filename).is_some() {
                extract_archive(&dest, srcdir)?;
            }
        } else {
            let filename = rename.unwrap_or_else(|| location.clone());
            let dest = srcdir.join(&filename);
            if !dest.exists() {
                let found = find_local_file(startdir, &filename)
                    .ok_or_else(|| ApgError::SourceNotFound(filename.clone()))?;
                copy_recursive(&found, &dest)?;
            }
            if dest.is_file() {
                verify_checksum(info, idx, &filename, &dest)?;
                if archive_kind(&filename).is_some() {
                    extract_archive(&dest, srcdir)?;
                }
            }
        }
    }
    Ok(())
}

fn fetch_verified(
    info: &PkgbuildInfo,
    idx: usize,
    url: &str,
    filename: &str,
    offline: bool,
) -> Result<PathBuf> {
    let (cached, from_cache) = download_cached(url, filename, offline)?;
    let first = verify_checksum(info, idx, filename, &cached);
    let err = match first {
        Ok(()) => return Ok(cached),
        Err(err) => err,
    };
    fs::remove_file(&cached).map_err(|e| error::io(&cached, e))?;
    if !from_cache || offline {
        return Err(err);
    }
    let (fresh, _) = download_cached(url, filename, false)?;
    if let Err(err) = verify_checksum(info, idx, filename, &fresh) {
        fs::remove_file(&fresh).map_err(|e| error::io(&fresh, e))?;
        return Err(err);
    }
    Ok(fresh)
}

fn split_source_entry(entry: &str) -> (Option<String>, String) {
    match entry.split_once("::") {
        Some((name, location)) => (Some(name.to_string()), location.to_string()),
        None => (None, entry.to_string()),
    }
}

fn strip_fragment(location: &str) -> String {
    match location.split_once('#') {
        Some((base, _)) => base.to_string(),
        None => location.to_string(),
    }
}

fn is_url(location: &str) -> bool {
    location.starts_with("http://") || location.starts_with("https://")
}

fn is_unsupported_scheme(location: &str) -> bool {
    ["ftp://", "git+", "svn+", "hg+", "bzr+", "fossil+"]
        .iter()
        .any(|prefix| location.starts_with(prefix))
}

fn basename_from_url(url: &str) -> String {
    url.rsplit('/').next().unwrap_or(url).to_string()
}

fn find_local_file(startdir: &Path, filename: &str) -> Option<PathBuf> {
    let direct = startdir.join(filename);
    if direct.is_file() {
        return Some(direct);
    }
    let shared = startdir.parent()?.join("files").join(filename);
    if shared.is_file() {
        return Some(shared);
    }
    None
}

fn source_cache_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join("apg").join("sources");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".cache")
        .join("apg")
        .join("sources")
}

fn download_cached(url: &str, filename: &str, offline: bool) -> Result<(PathBuf, bool)> {
    let cache_dir = source_cache_dir();
    fs::create_dir_all(&cache_dir).map_err(|e| error::io(&cache_dir, e))?;

    let url_digest = Sha256::digest(url.as_bytes());
    let url_prefix: String = url_digest
        .iter()
        .take(8)
        .map(|byte| format!("{:02x}", byte))
        .collect();
    let cache_name = format!("{}-{}", url_prefix, filename);

    let cached_path = cache_dir.join(&cache_name);
    if cached_path.is_file() {
        return Ok((cached_path, true));
    }

    if offline {
        return Err(ApgError::NotCached(url.to_string()));
    }

    println!("apgbuild: downloading {}", url);

    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let response = agent
        .get(url)
        .call()
        .map_err(|e| ApgError::Download(url.to_string(), e.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(ApgError::Download(
            url.to_string(),
            format!("HTTP {}", status),
        ));
    }

    let mut tmp_file = tempfile::Builder::new()
        .prefix(&format!("{}.", cache_name))
        .suffix(".part")
        .tempfile_in(&cache_dir)
        .map_err(|e| error::io(&cache_dir, e))?;
    let body = response.into_body();
    let mut reader = body.into_reader();
    io::copy(&mut reader, &mut tmp_file).map_err(|e| error::io(tmp_file.path(), e))?;
    tmp_file
        .persist(&cached_path)
        .map_err(|e| error::io(&cached_path, e.error))?;

    Ok((cached_path, false))
}

fn verify_checksum(info: &PkgbuildInfo, idx: usize, name: &str, file: &Path) -> Result<()> {
    if let Some(expected) = info.sha256sums.get(idx).filter(|sum| *sum != "SKIP") {
        check_digest::<Sha256>(name, expected, file)?;
    }
    if let Some(expected) = info.sha512sums.get(idx).filter(|sum| *sum != "SKIP") {
        check_digest::<Sha512>(name, expected, file)?;
    }
    Ok(())
}

fn check_digest<D: Digest>(name: &str, expected: &str, file: &Path) -> Result<()> {
    let actual = hash_file::<D>(file)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(ApgError::ChecksumMismatch {
            name: name.to_string(),
            expected: expected.to_string(),
            actual,
        })
    }
}

fn hash_file<D: Digest>(path: &Path) -> Result<String> {
    use std::io::Read;

    let mut file = fs::File::open(path).map_err(|e| error::io(path, e))?;
    let mut hasher = D::new();
    let mut buffer = [0u8; 65536];
    loop {
        let read = file.read(&mut buffer).map_err(|e| error::io(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let mut hex = String::new();
    for byte in hasher.finalize() {
        hex.push_str(&format!("{:02x}", byte));
    }
    Ok(hex)
}

fn archive_kind(name: &str) -> Option<&'static str> {
    let suffixes: &[(&str, &str)] = &[
        (".tar.gz", "tar"),
        (".tgz", "tar"),
        (".tar.xz", "tar"),
        (".txz", "tar"),
        (".tar.bz2", "tar"),
        (".tbz2", "tar"),
        (".tar.zst", "tar"),
        (".tar", "tar"),
        (".zip", "zip"),
    ];
    suffixes
        .iter()
        .find(|(suffix, _)| name.ends_with(suffix))
        .map(|(_, kind)| *kind)
}

fn extract_archive(archive: &Path, srcdir: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let status = match archive_kind(&name) {
        Some("tar") => Command::new("tar")
            .arg("xf")
            .arg(archive)
            .arg("-C")
            .arg(srcdir)
            .status(),
        Some("zip") => Command::new("unzip")
            .arg("-o")
            .arg(archive)
            .arg("-d")
            .arg(srcdir)
            .status(),
        _ => return Ok(()),
    }
    .map_err(ApgError::BashSpawn)?;

    if !status.success() {
        return Err(ApgError::ExtractFailed(archive.to_path_buf()));
    }
    Ok(())
}

fn copy_recursive(src: &Path, dest: &Path) -> Result<()> {
    if src.is_dir() {
        fs::create_dir_all(dest).map_err(|e| error::io(dest, e))?;
        for entry in fs::read_dir(src).map_err(|e| error::io(src, e))? {
            let entry = entry.map_err(|e| error::io(src, e))?;
            copy_recursive(&entry.path(), &dest.join(entry.file_name()))?;
        }
    } else {
        fs::copy(src, dest).map_err(|e| error::io(src, e))?;
    }
    Ok(())
}

fn remove_dir_all_writable(path: &Path) -> Result<()> {
    make_writable_recursive(path)?;
    fs::remove_dir_all(path).map_err(|e| error::io(path, e))
}

fn make_writable_recursive(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|e| error::io(path, e))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    set_writable(path, &meta)?;
    if meta.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| error::io(path, e))? {
            let entry = entry.map_err(|e| error::io(path, e))?;
            make_writable_recursive(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_writable(path: &Path, meta: &fs::Metadata) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = meta.permissions();
    let mode = perms.mode() | 0o700;
    perms.set_mode(mode);
    fs::set_permissions(path, perms).map_err(|e| error::io(path, e))
}

#[cfg(not(unix))]
fn set_writable(path: &Path, meta: &fs::Metadata) -> Result<()> {
    let mut perms = meta.permissions();
    perms.set_readonly(false);
    fs::set_permissions(path, perms).map_err(|e| error::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info_with(source: &[&str], sha256: &[&str]) -> PkgbuildInfo {
        PkgbuildInfo {
            source: source.iter().map(|s| s.to_string()).collect(),
            sha256sums: sha256.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn detects_archive_kinds() {
        assert_eq!(archive_kind("a.tar.gz"), Some("tar"));
        assert_eq!(archive_kind("a.zip"), Some("zip"));
        assert_eq!(archive_kind("a.patch"), None);
    }

    #[test]
    fn splits_source_entries() {
        assert_eq!(
            split_source_entry("name.tgz::https://x/y"),
            (Some("name.tgz".to_string()), "https://x/y".to_string())
        );
        assert_eq!(split_source_entry("a.patch"), (None, "a.patch".to_string()));
        assert_eq!(strip_fragment("https://x/y#tag=1"), "https://x/y");
    }

    #[test]
    fn rejects_vcs_and_ftp_sources() {
        assert!(is_unsupported_scheme("git+https://x/y.git"));
        assert!(is_unsupported_scheme("ftp://x/y"));
        assert!(!is_unsupported_scheme("https://x/y"));
        assert!(is_url("https://x/y"));
        assert!(!is_url("ftp://x/y"));
    }

    #[test]
    fn checksum_of_local_source_is_enforced() {
        let start = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        fs::write(start.path().join("a.txt"), "hello").unwrap();
        fs::write(src.path().join("a.txt"), "hello").unwrap();

        let good = info_with(&["a.txt"], &[HELLO_SHA256]);
        resolve_sources(start.path(), src.path(), &good, false).unwrap();

        let bad = info_with(&["a.txt"], &["00"]);
        let err = resolve_sources(start.path(), src.path(), &bad, false).unwrap_err();
        assert!(matches!(err, ApgError::ChecksumMismatch { .. }));
    }

    #[test]
    fn skip_checksum_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "hello").unwrap();
        let info = info_with(&["a.txt"], &["SKIP"]);
        verify_checksum(&info, 0, "a.txt", &file).unwrap();
    }

    #[test]
    fn sha512_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "hello").unwrap();
        let mut info = info_with(&["a.txt"], &[]);
        info.sha512sums = vec!["00".to_string()];
        assert!(verify_checksum(&info, 0, "a.txt", &file).is_err());
    }

    #[test]
    fn missing_local_source_is_an_error() {
        let start = tempfile::tempdir().unwrap();
        let src = tempfile::tempdir().unwrap();
        let info = info_with(&["missing.patch"], &["SKIP"]);
        let err = resolve_sources(start.path(), src.path(), &info, false).unwrap_err();
        assert!(matches!(err, ApgError::SourceNotFound(_)));
    }

    #[test]
    fn unlisted_local_archive_is_not_extracted() {
        let start = tempfile::tempdir().unwrap();
        let payload = tempfile::tempdir().unwrap();
        fs::write(payload.path().join("inner.txt"), "x").unwrap();
        let archive = start.path().join("extra.tar");
        let status = Command::new("tar")
            .arg("cf")
            .arg(&archive)
            .arg("-C")
            .arg(payload.path())
            .arg("inner.txt")
            .status()
            .unwrap();
        assert!(status.success());

        let info = info_with(&[], &[]);
        let srcdir = prepare_srcdir(start.path(), &info, false, false).unwrap();
        assert!(srcdir.join("extra.tar").exists());
        assert!(!srcdir.join("inner.txt").exists());
    }

    #[test]
    fn offline_cache_miss_is_an_error() {
        let cache = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_CACHE_HOME", cache.path());
        let err =
            download_cached("https://example.invalid/a.tar.gz", "a.tar.gz", true).unwrap_err();
        assert!(matches!(err, ApgError::NotCached(_)));
        assert!(!cache
            .path()
            .join("apg")
            .join("sources")
            .read_dir()
            .unwrap()
            .any(|_| true));
    }

    #[test]
    fn fetch_checks_local_sources_without_touching_srcdir() {
        let start = tempfile::tempdir().unwrap();
        fs::write(start.path().join("a.txt"), "hello").unwrap();

        let good = info_with(&["a.txt"], &[HELLO_SHA256]);
        fetch_sources(start.path(), &good).unwrap();
        assert!(!start.path().join("src").exists());

        let bad = info_with(&["a.txt"], &["00"]);
        assert!(matches!(
            fetch_sources(start.path(), &bad).unwrap_err(),
            ApgError::ChecksumMismatch { .. }
        ));

        let missing = info_with(&["b.txt"], &["SKIP"]);
        assert!(matches!(
            fetch_sources(start.path(), &missing).unwrap_err(),
            ApgError::SourceNotFound(_)
        ));

        let vcs = info_with(&["git+https://x/y.git"], &["SKIP"]);
        assert!(matches!(
            fetch_sources(start.path(), &vcs).unwrap_err(),
            ApgError::UnsupportedSource(_)
        ));
    }

    #[test]
    fn failed_preparation_leaves_no_srcdir() {
        let start = tempfile::tempdir().unwrap();
        fs::write(start.path().join("a.txt"), "hello").unwrap();
        let info = info_with(&["a.txt"], &["00"]);
        assert!(prepare_srcdir(start.path(), &info, false, false).is_err());
        assert!(!start.path().join("src").exists());
    }
}
