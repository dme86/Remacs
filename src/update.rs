//! Check public release metadata in the background. Only --upgrade writes an executable.
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

const NAME: &str = env!("CARGO_PKG_NAME");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const INTERVAL: u64 = 24 * 60 * 60;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

fn stable(tag: &str) -> Option<Version> {
    let v = Version::parse(tag.strip_prefix('v')?).ok()?;
    (v.pre.is_empty() && v.build.is_empty()).then_some(v)
}

fn newer(version: &Version) -> bool {
    version
        .cmp_precedence(&Version::parse(VERSION).expect("Cargo version"))
        .is_gt()
}

fn curl(seconds: &str, limit: u64) -> Command {
    let mut cmd = Command::new("curl");
    // Ignore .curlrc. Do not send credentials, editor paths or document contents.
    cmd.args([
        "-q",
        "--silent",
        "--location",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "8",
        "--max-time",
        seconds,
        "--max-filesize",
        &limit.to_string(),
        "--user-agent",
        NAME,
    ])
    .stdin(Stdio::null())
    .stderr(Stdio::null());
    cmd
}

fn latest() -> Result<Option<(Version, Release)>, String> {
    let repo = REPOSITORY
        .strip_prefix("https://github.com/")
        .ok_or("Unsupported release host")?;
    let response = curl("15", 2_000_000)
        .args(["--write-out", "\n%{http_code}"])
        .arg(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .output()
        .map_err(|e| format!("Cannot run curl: {e}"))?;
    if !response.status.success() {
        return Err(format!("GitHub request failed ({})", response.status));
    }
    let body = std::str::from_utf8(&response.stdout).map_err(|_| "Invalid GitHub response")?;
    let (json, status) = body.rsplit_once('\n').ok_or("Missing HTTP status")?;
    match status {
        "404" => return Ok(None),
        "200" => {}
        _ => return Err(format!("GitHub returned HTTP {status}")),
    }
    let release: Release = serde_json::from_str(json).map_err(|_| "Invalid GitHub release")?;
    let version = stable(&release.tag_name)
        .filter(|_| !release.draft && !release.prerelease)
        .ok_or("Expected a stable vMAJOR.MINOR.PATCH release")?;
    Ok(Some((version, release)))
}

#[derive(Default, Deserialize, Serialize)]
struct Cache {
    checked: u64,
    latest: Option<String>,
}

fn cache_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            let home = PathBuf::from(env::var_os("HOME")?);
            Some(home.join(if cfg!(target_os = "macos") {
                "Library/Caches"
            } else {
                ".cache"
            }))
        })?;
    Some(base.join(NAME))
}

// Serialize startup checks across editor processes. Keep the last known release
// when offline and throttle failed requests too. The UI never waits on the lock.
fn cached_check(
    dir: &Path,
    now: u64,
    query: impl FnOnce() -> Result<Option<String>, String>,
) -> io::Result<Option<Version>> {
    fs::create_dir_all(dir)?;
    let path = dir.join("release.json");
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("release.lock"))?;
    let owns_check = lock.try_lock().is_ok();
    let mut cache: Cache = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if (cache.checked == 0 || cache.checked > now || now - cache.checked >= INTERVAL) && owns_check
    {
        if let Ok(tag) = query() {
            cache.latest = tag;
        }
        cache.checked = now;
        let mut file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, &cache)?;
        file.persist(path)?;
        // A concurrently forked child can briefly retain the descriptor.
        // Release the completed check explicitly before returning.
        lock.unlock()?;
    }
    Ok(cache.latest.as_deref().and_then(stable).filter(newer))
}

pub fn start() -> Option<mpsc::Receiver<Version>> {
    if env::var("VIMACS_UPDATE_CHECK").as_deref() == Ok("0") {
        return None;
    }
    let dir = cache_dir()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("release-check".into())
        .spawn(move || {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if let Ok(Some(version)) = cached_check(&dir, now, || {
                latest().map(|result| result.map(|(_, release)| release.tag_name))
            }) {
                let _ = tx.send(version);
            }
        })
        .ok()?;
    Some(rx)
}

fn platform() -> Result<String, String> {
    let suffix = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else if cfg!(all(target_os = "linux", target_env = "gnu")) {
        "unknown-linux-gnu"
    } else {
        return Err(
            "No binary for this platform. Use make install from an updated checkout.".into(),
        );
    };
    Ok(format!("{}-{suffix}", env::consts::ARCH))
}

fn install(
    target: &Path,
    asset: &Asset,
    version: &Version,
    download: impl FnOnce(&fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let hash = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("Missing GitHub SHA-256 digest"))?;
    if asset.size == 0 || asset.size > 128 * 1024 * 1024 {
        return Err(io::Error::other("Invalid release asset size"));
    }
    // Same directory means a single atomic rename, with no partially written
    // executable or backup left behind on a failed transfer.
    let dir = target
        .parent()
        .ok_or_else(|| io::Error::other("Missing install directory"))?;
    let file = NamedTempFile::new_in(dir)?;
    download(file.as_file())?;
    if file.as_file().metadata()?.len() != asset.size {
        return Err(io::Error::other("Incomplete release download"));
    }
    let mut sha = Sha256::new();
    io::copy(&mut file.reopen()?, &mut sha)?;
    if !format!("{:x}", sha.finalize()).eq_ignore_ascii_case(hash) {
        return Err(io::Error::other("SHA-256 mismatch"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    file.as_file().sync_all()?;
    // Check OS and runtime compatibility while the previous executable is
    // still in place. Drop the writable descriptor before exec on Linux.
    let path = file.into_temp_path();
    let probe = Command::new(&path)
        .arg("--version")
        .stdin(Stdio::null())
        .output()?;
    if !probe.status.success() || probe.stdout != format!("{NAME} {version}\n").as_bytes() {
        return Err(io::Error::other(
            "Downloaded executable failed its version check",
        ));
    }
    path.persist(target)?;
    Ok(())
}

pub fn run(upgrade: bool) -> Result<(), String> {
    let Some((version, release)) = latest()? else {
        println!("{NAME} v{VERSION} · No published stable release yet");
        return Ok(());
    };
    if !newer(&version) {
        println!("{NAME} v{VERSION} · No newer stable release");
        return Ok(());
    }
    if !upgrade {
        println!("{NAME} v{VERSION} → v{version} · Run {NAME} --upgrade");
        return Ok(());
    }
    let target = env::current_exe().map_err(|e| e.to_string())?;
    let name = format!("{NAME}-v{version}-{}", platform()?);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == name)
        .ok_or_else(|| {
            format!("No {name} release asset. Use make install from an updated checkout.")
        })?;
    let url = format!("{REPOSITORY}/releases/download/v{version}/{name}");
    println!(
        "Upgrading {} from v{VERSION} to v{version}",
        target.display()
    );
    install(&target, asset, &version, |file| {
        let status = curl("120", asset.size)
            .arg("--fail")
            .arg(url)
            .stdout(file.try_clone()?)
            .status()?;
        if !status.success() {
            return Err(io::Error::other(format!("Download failed ({status})")));
        }
        Ok(())
    })
    .map_err(|e| format!("Upgrade failed, existing binary unchanged: {e}"))?;
    println!("Installed {NAME} v{version}. Restart existing editor sessions to use it.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_stable_versions_and_compare_numerically() {
        for tag in [
            "v2.0.0-rc.1",
            "v2.0.0+build",
            "2.0.0",
            "v1.0",
            "v1.0.0/extra",
        ] {
            assert!(stable(tag).is_none());
        }
        assert!(stable("v0.10.0") > stable("v0.9.9"));
        assert!(!newer(&Version::parse(VERSION).unwrap()));
    }

    #[test]
    fn startup_throttles_even_when_offline_and_recovers_from_corrupt_cache() {
        let dir = tempfile::tempdir().unwrap();
        let now = 100_000;
        let future = Version::parse("999.0.0").unwrap();
        fs::write(dir.path().join("release.json"), "bad").unwrap();
        let first = cached_check(dir.path(), now, || Ok(Some(format!("v{future}")))).unwrap();
        assert_eq!(first, Some(future));
        assert_eq!(
            cached_check(dir.path(), now + INTERVAL - 1, || panic!()).unwrap(),
            first
        );
        assert_eq!(
            cached_check(dir.path(), now + INTERVAL, || Err("offline".into())).unwrap(),
            first
        );
        assert_eq!(
            cached_check(dir.path(), now + INTERVAL + 1, || panic!()).unwrap(),
            first
        );
        assert!(cached_check(dir.path(), now + 2 * INTERVAL, || Ok(None))
            .unwrap()
            .is_none());
    }

    #[test]
    fn concurrent_startups_only_request_once() {
        let dir = tempfile::tempdir().unwrap();
        cached_check(dir.path(), 100, || {
            assert!(
                cached_check(dir.path(), 100, || panic!("duplicate request"))
                    .unwrap()
                    .is_none()
            );
            Ok(None)
        })
        .unwrap();
    }
}
