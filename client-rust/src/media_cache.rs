use crate::library::{self, Track};
use gpui::RenderImage;
use reqwest::{Url, blocking::Client};
use serde_json::Value;
use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const AUDIO_TYPES: &[&str] = &["mp3", "m4a", "aac", "flac", "wav", "ogg"];
const COVER_TYPES: &[&str] = &["jpg", "png", "webp", "bmp"];
const MAX_FILE: u64 = 128 * 1024 * 1024;
const MAX_AUDIO_CACHE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, PartialEq)]
pub struct Source {
    url: Url,
    adaptive: bool,
}

pub enum Location {
    File(PathBuf),
    Stream(Url),
}

// A URL can be signed. Pass it on unchanged and keep it out of filenames and logs.
pub fn sources(item: &Value) -> Vec<Source> {
    let mut result = Vec::new();
    let mut add = |value: &Value, kind: &str| {
        let Some(url) = value.as_str().and_then(library::cdn_url) else {
            return;
        };
        if result.iter().any(|(_, s): &(u8, Source)| s.url == url) {
            return;
        }
        let path = url.path().to_ascii_lowercase();
        let adaptive = kind.starts_with("hls")
            || kind == "dash"
            || path.ends_with(".m3u8")
            || path.ends_with(".mpd");
        let priority = match (adaptive, kind) {
            (false, "mp3") => 0,
            (false, "aac") => 1,
            (false, "flac") => 2,
            (false, _) => 3,
            (true, "hls_range") => 4,
            (true, "dash") => 5,
            (true, _) => 6,
        };
        result.push((priority, Source { url, adaptive }));
    };
    if let Some(streams) = item["audio_streams"].as_array() {
        for stream in streams {
            let kind = stream["type"].as_str().unwrap_or_default();
            add(&stream["url"], kind);
            add(&stream["fallback_url"], kind);
        }
    }
    add(&item["url"], "");
    result.sort_by_key(|(priority, _)| *priority);
    result.into_iter().map(|(_, source)| source).collect()
}

fn root() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(".temp"))
}

pub fn init() {
    if let Some(root) = root() {
        for dir in [".cover", ".track"] {
            let _ = fs::create_dir_all(root.join(dir));
        }
    }
}

fn base(dir: &str, key: impl Hash) -> Option<PathBuf> {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    Some(root()?.join(dir).join(format!("mx-{:016x}", hash.finish())))
}

fn existing(base: &Path, extensions: &[&str]) -> Option<PathBuf> {
    extensions
        .iter()
        .map(|ext| base.with_extension(ext))
        .find(|p| p.is_file())
}

pub fn cover_file(url: &str) -> Option<PathBuf> {
    existing(&base(".cover", url)?, COVER_TYPES)
}

pub fn cover(client: &Client, url: &str) -> Option<Arc<RenderImage>> {
    if let Some(path) = cover_file(url) {
        let mut bytes = Vec::new();
        if File::open(&path)
            .and_then(|f| f.take(4 * 1024 * 1024).read_to_end(&mut bytes))
            .is_ok()
            && let Some(image) = library::decode_image(&bytes, 128)
        {
            return Some(image);
        }
        let _ = fs::remove_file(path);
    }
    let (bytes, cacheable) = library::image_bytes(client, url)?;
    let image = library::decode_image(&bytes, 128)?;
    if cacheable
        && let Some(path) = base(".cover", url)
        && let Some(ext) = match image::guess_format(&bytes).ok() {
            Some(image::ImageFormat::Jpeg) => Some("jpg"),
            Some(image::ImageFormat::Png) => Some("png"),
            Some(image::ImageFormat::WebP) => Some("webp"),
            Some(image::ImageFormat::Bmp) => Some("bmp"),
            _ => None,
        }
    {
        let _ = publish(&path.with_extension(ext), |file| file.write_all(&bytes));
    }
    Some(image)
}

// Keep partially written files invisible to the decoder, including during skips.
fn publish(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension(format!("{:016x}.part", fastrand::u64(..)));
    let mut file = File::create_new(&tmp)?;
    let result = write(&mut file).and_then(|_| file.flush());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn audio_type(header: &[u8]) -> Option<&'static str> {
    match header {
        [b'I', b'D', b'3', ..] => Some("mp3"),
        [0xff, b, ..] if b & 0xf6 == 0xf0 => Some("aac"),
        [0xff, b, ..] if b & 0xe0 == 0xe0 => Some("mp3"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("m4a"),
        [b'f', b'L', b'a', b'C', ..] => Some("flac"),
        [b'O', b'g', b'g', b'S', ..] => Some("ogg"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ] => Some("wav"),
        _ => None,
    }
}

fn cached_audio(base: &Path) -> Option<PathBuf> {
    let path = existing(base, AUDIO_TYPES)?;
    let mut header = [0; 12];
    if File::open(&path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && audio_type(&header) == path.extension().and_then(|s| s.to_str())
    {
        return Some(path);
    }
    let _ = fs::remove_file(path);
    None
}

fn save_audio(
    base: &Path,
    mut input: impl Read,
    expected: Option<u64>,
    cancelled: &AtomicBool,
) -> io::Result<PathBuf> {
    let mut header = [0; 12];
    input.read_exact(&mut header)?;
    let ext = audio_type(&header).ok_or(io::ErrorKind::InvalidData)?;
    let path = base.with_extension(ext);
    publish(&path, |file| {
        file.write_all(&header)?;
        let mut total = header.len() as u64;
        let mut buf = [0; 64 * 1024];
        while !cancelled.load(Ordering::Relaxed) {
            let n = input.read(&mut buf)?;
            if n == 0 {
                return if expected.is_none_or(|len| total == len) && total > 12 {
                    Ok(())
                } else {
                    Err(io::ErrorKind::UnexpectedEof.into())
                };
            }
            total += n as u64;
            if total > MAX_FILE {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            file.write_all(&buf[..n])?;
        }
        Err(io::ErrorKind::Interrupted.into())
    })?;
    Ok(path)
}

pub fn track_file(account: u64, track: &Track) -> Option<PathBuf> {
    cached_audio(&base(".track", (account, track.key()?))?)
}

pub fn cacheable(response: &reqwest::blocking::Response) -> bool {
    !response
        .headers()
        .get_all(reqwest::header::CACHE_CONTROL)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(','))
        .any(|directive| directive.trim().eq_ignore_ascii_case("no-store"))
}

pub fn open(
    client: &Client,
    account: u64,
    track: &Track,
    source: &Source,
    cancelled: &AtomicBool,
) -> Option<Location> {
    let mut url = source.url.clone();
    let base = track.key().and_then(|id| base(".track", (account, id)));
    let Some(base) = base.filter(|_| !source.adaptive) else {
        return Some(Location::Stream(url));
    };
    // This client has automatic redirects disabled. Recheck every media host
    // and never send API credentials to the file server.
    for _ in 0..4 {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let response = client
            .get(url.clone())
            .timeout(Duration::from_secs(90))
            .send()
            .ok()?;
        if response.status().is_redirection() {
            let link = response
                .headers()
                .get(reqwest::header::LOCATION)?
                .to_str()
                .ok()?;
            url = library::cdn_url(url.join(link).ok()?.as_str())?;
            continue;
        }
        if response.status() != reqwest::StatusCode::OK {
            return None;
        }
        let length = response.content_length();
        let mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|s| s.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if mime.contains("mpegurl")
            || mime.contains("dash+xml")
            || length.is_some_and(|len| len > MAX_FILE)
            || !cacheable(&response)
        {
            return Some(Location::Stream(url));
        }
        return match save_audio(&base, response, length, cancelled) {
            Ok(path) => {
                trim(base.parent()?, &path, MAX_AUDIO_CACHE);
                Some(Location::File(path))
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied
                        | io::ErrorKind::StorageFull
                        | io::ErrorKind::FileTooLarge
                        | io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Some(Location::Stream(url))
            }
            Err(_) => None,
        };
    }
    None
}

// Only evict cache files created by this app. Never touch other files in .temp.
fn trim(dir: &Path, keep: &Path, limit: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files = Vec::new();
    let mut size = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("mx-"))
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || !AUDIO_TYPES.contains(
                &path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
            )
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        size += meta.len();
        if path != keep {
            files.push((
                meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                meta.len(),
                path,
            ));
        }
    }
    if size > limit {
        files.sort_unstable_by_key(|file| file.0);
        for (_, len, path) in files {
            if size <= limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                size -= len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn streams_follow_format_priority_regardless_of_response_order() {
        let links = sources(&json!({"audio_streams":[
            {"type":"hls_ts","url":"https://cdn.vk.com/list.m3u8"},
            {"type":"flac","url":"https://cdn.vk.com/a.flac"},
            {"type":"mp3","url":"https://cdn.vk.com/a.mp3","fallback_url":"https://cdn.vk.com/b.mp3"},
            {"type":"aac","url":"https://cdn.vk.com/a.aac"}
        ]}));
        let paths: Vec<_> = links.iter().map(|s| s.url.path()).collect();
        assert_eq!(
            paths,
            ["/a.mp3", "/b.mp3", "/a.aac", "/a.flac", "/list.m3u8"]
        );
    }

    #[test]
    fn direct_files_precede_manifests_and_foreign_hosts_are_rejected() {
        let links = sources(&json!({
            "url":"https://good.vkuseraudio.net/file.mp3?x=1",
            "audio_streams":[
                {"type":"hls_range","url":"https://example.vkuseraudio.ru/list"},
                {"type":"mp3","url":"https://good.vkuseraudio.net/file.mp3?x=1"},
                {"type":"aac","url":"https://userapi.com.example.org/song.aac"},
                {"url":"https://u:p@vk.com/bad"},
                {"url":"file:///bad"}, {"url":"http://vk.com/not-https"},
                {"type":"mp3","url":null,"fallback_url":"https://media.userapi.com/index.m3u8?x=2"}
            ]
        }));
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0].url.as_str(),
            "https://good.vkuseraudio.net/file.mp3?x=1"
        );
        assert!(!links[0].adaptive);
        assert!(links[1].adaptive && links[2].adaptive);
        assert_ne!(base(".track", (1, (2, 3))), base(".track", (4, (2, 3))));
    }

    #[test]
    fn cache_never_publishes_an_incomplete_or_cancelled_download() {
        let dir = std::env::temp_dir().join(format!("musicx-cache-{:016x}", fastrand::u64(..)));
        let path = dir.join("mx-0123456789abcdef");
        let cancel = AtomicBool::new(true);
        let sample = b"RIFF....WAVEfake test payload";
        assert!(save_audio(&path, &sample[..], None, &cancel).is_err());
        cancel.store(false, Ordering::Relaxed);
        assert!(save_audio(&path, &sample[..], Some(9000), &cancel).is_err());
        assert!(save_audio(&path, &b"<html>not an audio file"[..], None, &cancel).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let file = save_audio(&path, &sample[..], Some(sample.len() as u64), &cancel).unwrap();
        assert_eq!(cached_audio(&path).as_ref(), Some(&file));
        let other = dir.join("other.wav");
        fs::write(&other, sample).unwrap();
        trim(&dir, &file, 1);
        assert!(file.exists());
        trim(&dir, &other, 1);
        assert!(!file.exists() && other.exists());
        fs::remove_file(other).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
