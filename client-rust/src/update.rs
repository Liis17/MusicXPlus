// Finds a newer version in the releases of the fork, downloads it and replaces the app.
use reqwest::blocking::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fmt, fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub const VERSION: &str = env!("MUSICX_VERSION");
pub const PAGE: &str = "https://github.com/Liis17/MusicXPlus/releases";
const API: &str = "https://api.github.com/repos/Liis17/MusicXPlus/releases?per_page=100";
// Next to the app, because a file is replaced at once only within one disk.
const FOLDER: &str = ".musicx-update";

// Each client has its own releases and version numbers.
#[cfg(windows)]
const TAG: &str = "windows-v";
#[cfg(windows)]
const FILE: &str = "MusicXPlus-windows-x64.exe";
#[cfg(target_os = "macos")]
const TAG: &str = "macos-v";
#[cfg(target_os = "macos")]
const FILE: &str = "MusicXPlus-macos-universal.zip";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(version))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    url: String,
    sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Failure {
    Network,
    // The app cannot change files in its own folder.
    Folder,
    Damaged,
    // The new version is in place, but did not start.
    Restart,
}

// The timeout covers each read, not the whole download.
fn client() -> Result<Client, Failure> {
    Client::builder()
        .user_agent(concat!("MusicX+/", env!("MUSICX_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| Failure::Network)
}

pub fn find() -> Result<Option<Release>, Failure> {
    let body = client()?
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .and_then(|response| response.error_for_status()?.text())
        .map_err(|_| Failure::Network)?;
    let list = serde_json::from_str(&body).map_err(|_| Failure::Network)?;
    Ok(newest(&list).filter(|release| Some(release.version) > Version::parse(VERSION)))
}

fn newest(list: &Value) -> Option<Release> {
    list.as_array()?
        .iter()
        .filter(|release| release["draft"] == false && release["prerelease"] == false)
        .filter_map(|release| {
            let tag = release["tag_name"].as_str()?;
            let version = Version::parse(tag.strip_prefix(TAG)?)?;
            let file = release["assets"]
                .as_array()?
                .iter()
                .find(|file| file["name"] == FILE && file["state"] == "uploaded")?;
            Some(Release {
                version,
                size: file["size"].as_u64()?,
                url: format!("{PAGE}/download/{tag}/{FILE}"),
                sha256: file["digest"].as_str()?.strip_prefix("sha256:")?.to_owned(),
            })
        })
        .max_by_key(|release| release.version)
}

// What gets replaced: the executable on Windows, the whole bundle on a Mac.
fn application() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    if cfg!(windows) {
        return Some(exe);
    }
    let bundle = exe.ancestors().nth(3)?;
    (bundle.extension()? == "app").then(|| bundle.to_owned())
}

// The new version is on disk after this. The caller has to start it and quit.
pub fn install(release: &Release, received: &AtomicU64) -> Result<PathBuf, Failure> {
    let app = application().ok_or(Failure::Folder)?;
    let folder = app.with_file_name(FOLDER);
    let result = prepare(release, &folder, received)
        .and_then(|new| replace(&app, &new, &folder.join("old")).map_err(|_| Failure::Folder));
    if result.is_err() {
        let _ = fs::remove_dir_all(folder);
    }
    result.map(|_| app)
}

fn prepare(release: &Release, folder: &Path, received: &AtomicU64) -> Result<PathBuf, Failure> {
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder).map_err(|_| Failure::Folder)?;
    let file = folder.join(FILE);
    let input = client()?
        .get(&release.url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|_| Failure::Network)?;
    save(input, &file, release, received)?;
    unpack(file)
}

fn save(
    input: impl Read,
    path: &Path,
    release: &Release,
    received: &AtomicU64,
) -> Result<(), Failure> {
    let mut output = fs::File::create(path).map_err(|_| Failure::Folder)?;
    // One extra byte is enough to notice a wrong file.
    let mut input = input.take(release.size + 1);
    let mut hash = Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        let read = match input.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Failure::Network),
        };
        hash.update(&buf[..read]);
        output
            .write_all(&buf[..read])
            .map_err(|_| Failure::Folder)?;
        received.fetch_add(read as u64, Ordering::Relaxed);
    }
    output.sync_all().map_err(|_| Failure::Folder)?;
    let hash: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    (hash == release.sha256)
        .then_some(())
        .ok_or(Failure::Damaged)
}

#[cfg(windows)]
fn unpack(file: PathBuf) -> Result<PathBuf, Failure> {
    Ok(file)
}

#[cfg(target_os = "macos")]
fn unpack(file: PathBuf) -> Result<PathBuf, Failure> {
    let folder = file.with_file_name("new");
    let app = folder.join("MusicX+.app");
    let done = |command: &mut Command| command.status().is_ok_and(|status| status.success());
    let unpacked = done(
        Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .args([&file, &folder]),
    );
    let whole = unpacked
        && done(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(&app),
        );
    whole.then_some(app).ok_or(Failure::Damaged)
}

// Both systems let a running app be renamed, but not overwritten.
fn replace(app: &Path, new: &Path, old: &Path) -> io::Result<()> {
    fs::rename(app, old)?;
    fs::rename(new, app).inspect_err(|_| {
        let _ = fs::rename(old, app);
    })
}

pub fn start(app: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let mut command = Command::new(app);
    #[cfg(windows)]
    command.arg(UPDATED);
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/bin/open");
    #[cfg(target_os = "macos")]
    command.arg("-n").arg(app);
    command.spawn().map(|_| ())
}

#[cfg(windows)]
const UPDATED: &str = "--updated";

// The previous version may still be closing.
#[cfg(windows)]
pub fn just_updated() -> bool {
    std::env::args().any(|arg| arg == UPDATED)
}

// Remove the previous version and what an interrupted update has left.
pub fn clean() {
    let Some(folder) = application().map(|app| app.with_file_name(FOLDER)) else {
        return;
    };
    std::thread::spawn(move || {
        // Windows keeps the old file locked until its process is gone.
        for _ in 0..20 {
            if !folder.exists() || fs::remove_dir_all(&folder).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release(tag: &str, file: &str) -> Value {
        json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": [
            {"name": "notes.txt", "state": "uploaded", "size": 1, "digest": "sha256:00"},
            {"name": file, "state": "uploaded", "size": 5, "digest": "sha256:ab"},
        ]})
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.99"));
        assert_eq!(version("0.5.1").to_string(), "0.5.1");
        for text in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "v1.2.3"] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
        // A build with an unreadable version would be offered every release.
        version(VERSION);
    }

    #[test]
    fn only_complete_releases_of_this_client_are_offered() {
        let tag = |version: &str| format!("{TAG}{version}");
        let mut draft = release(&tag("9.0.0"), FILE);
        draft["draft"] = true.into();
        let mut beta = release(&tag("8.0.0"), FILE);
        beta["prerelease"] = true.into();
        let mut uploading = release(&tag("7.0.0"), FILE);
        uploading["assets"][1]["state"] = "starter".into();
        let mut unsigned = release(&tag("6.0.0"), FILE);
        unsigned["assets"][1]["digest"] = Value::Null;
        let list = json!([
            draft,
            beta,
            uploading,
            unsigned,
            release("other-v5.0.0", FILE),
            release("4.0.0", FILE),
            release(&tag("3.0.0"), "MusicXPlus-other.zip"),
            release(&tag("0.9.0"), FILE),
            release(&tag("0.10.0"), FILE),
            release(&tag("0.2.0"), FILE),
        ]);
        let found = newest(&list).unwrap();
        assert_eq!(found.version, version("0.10.0"));
        assert_eq!((found.size, found.sha256.as_str()), (5, "ab"));
        assert_eq!(
            found.url,
            format!(
                "https://github.com/Liis17/MusicXPlus/releases/download/{}/{FILE}",
                tag("0.10.0")
            )
        );
        assert_eq!(newest(&json!([])), None);
        assert_eq!(newest(&json!({"message": "rate limit"})), None);
    }

    #[test]
    fn a_damaged_file_is_refused_and_a_good_one_replaces_the_app() {
        let folder = std::env::temp_dir().join(format!("musicx-{:016x}", fastrand::u64(..)));
        fs::create_dir_all(&folder).unwrap();
        let path = |name| folder.join(name);
        let good = Release {
            version: version("1.0.0"),
            size: 3,
            url: String::new(),
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        };
        let received = AtomicU64::new(0);
        for wrong in ["abd", "ab", "abcd", ""] {
            let result = save(wrong.as_bytes(), &path("new"), &good, &received);
            assert_eq!(result, Err(Failure::Damaged), "{wrong}");
        }
        received.store(0, Ordering::Relaxed);
        save(&b"abc"[..], &path("new"), &good, &received).unwrap();
        assert_eq!(received.into_inner(), 3);
        fs::write(path("app"), "previous").unwrap();
        // Without the new file the previous one has to stay in place.
        assert!(replace(&path("app"), &path("missing"), &path("old")).is_err());
        assert_eq!(fs::read(path("app")).unwrap(), b"previous");
        replace(&path("app"), &path("new"), &path("old")).unwrap();
        assert_eq!(fs::read(path("app")).unwrap(), b"abc");
        assert_eq!(fs::read(path("old")).unwrap(), b"previous");
        fs::remove_dir_all(folder).unwrap();
    }
}
