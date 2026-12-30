use crate::library;
#[cfg(any(windows, test))]
use crate::{
    download::Download,
    library::{Error, Track},
};
use gpui::RenderImage;
use reqwest::{Url, blocking::Client};
use serde_json::Value;
use std::{
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
#[cfg(any(windows, test))]
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[cfg(any(windows, test))]
const AUDIO_TYPES: &[&str] = &["mp3", "m4a", "aac", "flac", "wav", "ogg"];
const COVER_TYPES: &[&str] = &["jpg", "png", "webp", "bmp"];
#[cfg(any(windows, test))]
const MAX_FILE: u64 = 128 * 1024 * 1024;
#[cfg(any(windows, test))]
const MAX_MANIFEST: u64 = 1024 * 1024;
#[cfg(any(windows, test))]
const MAX_AUDIO_CACHE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, PartialEq)]
pub struct Source {
    url: Url,
    adaptive: bool,
}

#[cfg(any(windows, test))]
#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "No macOS audio engine yet")
)]
pub enum Location {
    File(PathBuf),
    Partial(Arc<Download>),
    Stream(Url),
    Manifest {
        url: Url,
        mime: &'static str,
        bytes: Vec<u8>,
    },
}

// A URL can be signed. Pass it on unchanged and keep it out of filenames and logs.
pub fn sources(item: &Value) -> Vec<Source> {
    let mut result = Vec::new();
    let mut add = |value: &Value, kind: &str| {
        let Some(url) = value.as_str().and_then(library::audio_url) else {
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

pub fn init() {
    if let Some(root) = crate::paths::media() {
        for dir in [".cover", ".track"] {
            let _ = fs::create_dir_all(root.join(dir));
        }
        // Left by downloads that were running when the app closed.
        for entry in fs::read_dir(root.join(".track"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("mx-") && name.ends_with(".part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn base(dir: &str, key: impl Hash) -> Option<PathBuf> {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    Some(
        crate::paths::media()?
            .join(dir)
            .join(format!("mx-{:016x}", hash.finish())),
    )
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

pub fn cover(client: &Client, url: &str, size: u32) -> Option<Arc<RenderImage>> {
    if let Some(path) = cover_file(url) {
        let mut bytes = Vec::new();
        if File::open(&path)
            .and_then(|f| f.take(4 * 1024 * 1024).read_to_end(&mut bytes))
            .is_ok()
            && let Some(image) = library::decode_image(&bytes, size)
        {
            return Some(image);
        }
        let _ = fs::remove_file(path);
    }
    let (bytes, cacheable) = library::image_bytes(client, url)?;
    let image = library::decode_image(&bytes, size)?;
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

#[cfg(any(windows, test))]
pub fn audio_type(header: &[u8]) -> Option<&'static str> {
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

#[cfg(any(windows, test))]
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

#[cfg(any(windows, test))]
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

#[cfg(windows)]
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

#[cfg(any(windows, test))]
fn manifest_type(prefix: &[u8]) -> Option<&'static str> {
    let text = prefix
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(prefix)
        .trim_ascii_start();
    if text.starts_with(b"#EXTM3U") {
        Some("application/vnd.apple.mpegurl")
    } else if text.starts_with(b"<MPD")
        || (text.starts_with(b"<?xml") && text.windows(4).any(|w| w == b"<MPD"))
    {
        Some("application/dash+xml")
    } else {
        None
    }
}

#[cfg(any(windows, test))]
pub fn open(
    client: &Client,
    account: u64,
    track: &Track,
    source: &Source,
    cancelled: &Arc<AtomicBool>,
) -> Result<Location, Error> {
    let mut url = source.url.clone();
    // This client has automatic redirects disabled. Recheck every media host
    // and never send API credentials to the file server.
    for _ in 0..4 {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::Unavailable);
        }
        let mut response = client
            .get(url.clone())
            .timeout(Duration::from_secs(if source.adaptive { 12 } else { 90 }))
            .send()
            .map_err(|e| {
                if e.is_timeout() {
                    Error::Timeout
                } else {
                    Error::Unavailable
                }
            })?;
        if response.status().is_redirection() {
            url = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|link| url.join(link).ok())
                .and_then(|next| library::audio_url(next.as_str()))
                .ok_or(Error::InvalidResponse)?;
            continue;
        }
        if response.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            // Never publish a single byte range as a complete track.
            return Ok(Location::Stream(url));
        }
        if response.status() != reqwest::StatusCode::OK {
            return Err(Error::Http(response.status().as_u16()));
        }
        let length = response.content_length();
        // Some CDN links have neither a manifest suffix nor the correct MIME.
        // Keep the exact bytes and the final URI for relative segment addresses.
        let mut prefix = Vec::new();
        response
            .by_ref()
            .take(1024)
            .read_to_end(&mut prefix)
            .map_err(|_| Error::Unavailable)?;
        if let Some(mime) = manifest_type(&prefix) {
            response
                .take(MAX_MANIFEST + 1 - prefix.len() as u64)
                .read_to_end(&mut prefix)
                .map_err(|_| Error::Unavailable)?;
            if prefix.len() as u64 > MAX_MANIFEST {
                return Ok(Location::Stream(url));
            }
            return Ok(Location::Manifest {
                url,
                mime,
                bytes: prefix,
            });
        }
        let Some(base) = track.key().and_then(|id| base(".track", (account, id))) else {
            return Ok(Location::Stream(url));
        };
        if length.is_some_and(|len| len > MAX_FILE)
            || !cacheable(&response)
            || audio_type(&prefix).is_none()
        {
            return Ok(Location::Stream(url));
        }
        let dir = base.parent().unwrap().to_owned();
        let saved = match length {
            // Playback starts while the rest is still on its way.
            Some(total) => {
                let done = move |path: &Path| trim(&dir, path, MAX_AUDIO_CACHE);
                Download::start(
                    &base,
                    prefix,
                    response,
                    total,
                    client.clone(),
                    cancelled.clone(),
                    done,
                )
                .map(Location::Partial)
            }
            None => {
                save_audio(&base, prefix.as_slice().chain(response), None, cancelled).map(|path| {
                    trim(&dir, &path, MAX_AUDIO_CACHE);
                    Location::File(path)
                })
            }
        };
        return match saved {
            Ok(location) => Ok(location),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied
                        | io::ErrorKind::StorageFull
                        | io::ErrorKind::FileTooLarge
                        | io::ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                Ok(Location::Stream(url))
            }
            Err(_) => Err(Error::Unavailable),
        };
    }
    Err(Error::InvalidResponse)
}

// Only evict cache files created by this app. Never touch other files in .temp.
#[cfg(any(windows, test))]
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
    fn a_playlist_with_a_file_url_is_not_rejected_as_corrupt_audio() {
        use std::{
            io::{BufRead, BufReader},
            net::TcpListener,
        };
        const BODY: &str =
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\npart.ts\n#EXT-X-ENDLIST\n";
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/song.mp3?test=1",
            server.local_addr().unwrap()
        ))
        .unwrap();
        let reply = std::thread::spawn(move || {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            for line in BufReader::new(&socket).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BODY}", BODY.len()).unwrap();
        });
        let track =
            serde_json::from_value(json!({"owner_id":5,"id":7,"artist":"A","title":"B"})).unwrap();
        let client = Client::builder().no_proxy().build().unwrap();
        let source = Source {
            url,
            adaptive: false,
        };
        let location = open(&client, 42, &track, &source, &Default::default());
        reply.join().unwrap();
        let Location::Manifest { url, bytes, mime } = location.unwrap() else {
            panic!("playlist was not recognized before reaching Windows");
        };
        assert_eq!(url, source.url);
        assert_eq!(bytes, BODY.as_bytes());
        assert_eq!(mime, "application/vnd.apple.mpegurl");
    }

    #[test]
    fn okcdn_audio_includes_direct_and_fallback_links_but_rejects_lookalikes() {
        let links = sources(&json!({
            "url":"https://a.okcdn.ru/music/index.m3u8?sample=test",
            "audio_streams":[
                {"type":"mp3","url":"https://m1.audio.okcdn.ru/file?x=example%2Fvalue",
                 "fallback_url":"https://m2.audio.okcdn.ru/other"},
                {"url":"https://okcdn.ru.example.org/bad"},
                {"url":"https://notokcdn.ru/bad"},
                {"url":"https://user@audio.okcdn.ru/bad"},
                {"url":"https://audio.okcdn.ru:8080/bad"},
                {"url":"http://audio.okcdn.ru/bad"}
            ]
        }));
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0].url.as_str(),
            "https://m1.audio.okcdn.ru/file?x=example%2Fvalue"
        );
        assert_eq!(links[1].url.host_str(), Some("m2.audio.okcdn.ru"));
        assert!(links[2].adaptive);
        assert!(library::cdn_url("https://a.okcdn.ru/photo").is_none());
    }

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
