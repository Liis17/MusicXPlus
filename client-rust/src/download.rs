// An audio file that can be read while the rest of it is still arriving.
#![cfg_attr(
    target_os = "macos",
    allow(dead_code, reason = "No macOS audio engine yet")
)]

use crate::media_cache::audio_type;
use reqwest::{
    StatusCode, Url,
    blocking::{Client, Response},
    header::{CONTENT_RANGE, RANGE},
};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const RETRIES: u32 = 5;
// Windows reads the end of an MP3 or the index at the end of an M4A before it plays.
const TAIL: u64 = 512 * 1024;

#[derive(Default)]
struct Progress {
    ready: u64,
    end: Option<Result<PathBuf, ()>>,
}

pub struct Download {
    pub kind: &'static str,
    total: u64,
    // Tags with a cover can take a tenth of an MP3 and play no sound.
    audio: u64,
    client: Client,
    url: Url,
    file: Mutex<File>,
    progress: Mutex<Progress>,
    changed: Condvar,
    cancelled: Arc<AtomicBool>,
}

fn audio_start(header: &[u8]) -> u64 {
    match header {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => [a, b, c, d]
            .iter()
            .fold(0, |size, byte| size << 7 | u64::from(**byte & 0x7f)),
        _ => 0,
    }
}

// The start of a "bytes 100-199/200" answer, if it belongs to a file of this length.
fn range_start(value: &str, total: u64) -> Option<u64> {
    let (range, length) = value.strip_prefix("bytes ")?.split_once('/')?;
    (length.parse() == Ok(total)).then_some(())?;
    range.split_once('-')?.0.parse().ok()
}

impl Download {
    // `head` is the part of the response that has already been read.
    pub fn start(
        base: &Path,
        head: Vec<u8>,
        response: Response,
        total: u64,
        client: Client,
        cancelled: Arc<AtomicBool>,
        done: impl FnOnce(&Path) + Send + 'static,
    ) -> io::Result<Arc<Self>> {
        let kind = audio_type(&head).ok_or(io::ErrorKind::InvalidData)?;
        let path = base.with_extension(kind);
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("{:016x}.part", fastrand::u64(..)));
        let mut output = File::create_new(&tmp)?;
        let opened = output.write_all(&head).and_then(|_| File::open(&tmp));
        let file = match opened {
            Ok(file) => file,
            Err(error) => {
                drop(output);
                let _ = std::fs::remove_file(tmp);
                return Err(error);
            }
        };
        let download = Arc::new(Self {
            kind,
            total,
            audio: audio_start(&head).min(total / 2),
            client,
            url: response.url().clone(),
            file: Mutex::new(file),
            progress: Mutex::new(Progress {
                ready: head.len() as u64,
                end: None,
            }),
            changed: Condvar::new(),
            cancelled,
        });
        let shared = download.clone();
        std::thread::spawn(move || {
            let result = shared.receive(&mut output, response);
            drop(output);
            // Publish only a complete file, the cache trusts the name.
            let result = result.and_then(|_| std::fs::rename(&tmp, &path));
            if result.is_err() {
                let _ = std::fs::remove_file(tmp);
            } else {
                done(&path);
            }
            shared.progress().end = Some(result.map(|_| path).map_err(|_| ()));
            shared.changed.notify_all();
        });
        Ok(download)
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    // Continue from the same byte after a lost connection.
    fn receive(&self, output: &mut File, response: Response) -> io::Result<()> {
        let mut input = Some(response);
        let mut failures = 0;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let ready = self.progress().ready;
            if self.cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if ready == self.total {
                return Ok(());
            }
            let left = (self.total - ready).min(buf.len() as u64) as usize;
            match input.as_mut().map(|r| r.read(&mut buf[..left])) {
                Some(Ok(n)) if n > 0 => {
                    output.write_all(&buf[..n])?;
                    failures = 0;
                    self.progress().ready += n as u64;
                    self.changed.notify_all();
                }
                _ => {
                    failures += 1;
                    if failures > RETRIES {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    if failures > 1 {
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    input = self.range(ready, None);
                }
            }
        }
    }

    fn range(&self, start: u64, end: Option<u64>) -> Option<Response> {
        let end = end.map_or(String::new(), |end| (end - 1).to_string());
        let response = self
            .client
            .get(self.url.clone())
            .header(RANGE, format!("bytes={start}-{end}"))
            .timeout(Duration::from_secs(30))
            .send()
            .ok()?;
        let offered = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
        (response.status() == StatusCode::PARTIAL_CONTENT
            && range_start(offered, self.total) == Some(start))
        .then_some(response)
    }

    pub fn len(&self) -> u64 {
        self.total
    }

    // Waits for the bytes. Fails only after a cancellation, because Windows
    // takes a read error for the end of the track.
    pub fn read(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        let end = (at + buf.len() as u64).min(self.total);
        let Some(count) = end.checked_sub(at).filter(|n| *n > 0) else {
            return Ok(0);
        };
        let buf = &mut buf[..count as usize];
        if at + TAIL >= self.total
            && self.progress().ready < at
            && let Some(mut response) = self.range(at, Some(end))
            && response.read_exact(buf).is_ok()
        {
            return Ok(buf.len());
        }
        let mut progress = self.progress();
        while progress.ready < end {
            if self.cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            progress = self
                .changed
                .wait_timeout(progress, Duration::from_millis(30))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(progress);
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(buf)?;
        Ok(buf.len())
    }

    fn fraction(&self, bytes: u64) -> f64 {
        bytes.saturating_sub(self.audio) as f64 / (self.total - self.audio) as f64
    }

    // The downloaded part of the timeline, from 0 to 1.
    pub fn loaded(&self) -> f64 {
        self.fraction(self.progress().ready)
    }

    // The part that is safe to play. Windows asks for whole blocks ahead of the sound.
    pub fn playable(&self) -> f64 {
        let ready = self.progress().ready;
        if ready == self.total {
            return f64::INFINITY;
        }
        let block = if self.kind == "m4a" || self.kind == "aac" {
            256
        } else {
            64
        };
        self.fraction(ready.saturating_sub(block * 1024))
    }

    pub fn failed(&self) -> bool {
        matches!(self.progress().end, Some(Err(())))
    }

    pub fn finished(&self) -> Option<Result<PathBuf, ()>> {
        self.progress().end.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::mpsc,
    };

    // Each connection gets the next answer: how many bytes to send and whether
    // to respect the requested range.
    fn serve(data: Vec<u8>, answers: Vec<(usize, bool)>) -> (Url, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/a", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for (limit, ranges) in answers {
                let (mut socket, _) = listener.accept().unwrap();
                let mut asked = String::new();
                for line in BufReader::new(&socket).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        asked = range.to_owned();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let _ = tx.send(asked.clone());
                let (start, end) = asked.split_once('-').unwrap_or(("0", ""));
                let start = start.parse::<usize>().unwrap();
                let end = end.parse().map_or(data.len(), |end: usize| end + 1);
                let part = if ranges { start..end } else { 0..data.len() };
                let status = if ranges && !asked.is_empty() {
                    format!(
                        "206 Partial Content\r\nContent-Range: bytes {start}-{}/{}",
                        end - 1,
                        data.len()
                    )
                } else {
                    "200 OK".into()
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    part.len()
                );
                let _ = socket.write_all(head.as_bytes());
                let _ = socket.write_all(&data[part][..limit.min(end - start)]);
            }
        });
        (url.parse().unwrap(), rx)
    }

    fn start(url: Url, total: usize) -> (Arc<Download>, PathBuf, Arc<AtomicBool>) {
        let path = std::env::temp_dir().join(format!("musicx-{:016x}.mp3", fastrand::u64(..)));
        let client = Client::builder().no_proxy().build().unwrap();
        let mut response = client.get(url).send().unwrap();
        let mut head = vec![0; 16];
        response.read_exact(&mut head).unwrap();
        let cancelled = Arc::<AtomicBool>::default();
        let download = Download::start(
            &path,
            head,
            response,
            total as u64,
            client,
            cancelled.clone(),
            |_| (),
        )
        .unwrap();
        (download, path, cancelled)
    }

    fn wait(download: &Download) -> Result<PathBuf, ()> {
        for _ in 0..500 {
            if let Some(end) = download.finished() {
                return end;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the download did not finish");
    }

    fn sample(len: usize) -> Vec<u8> {
        let mut data: Vec<_> = (0..len).map(|i| (i * 7 + i / 251) as u8).collect();
        data[..10].copy_from_slice(b"ID3\x03\0\0\0\0\x07\x76");
        data
    }

    #[test]
    fn a_lost_connection_continues_and_the_tail_does_not_wait() {
        let data = sample(3 * 1024 * 1024);
        let total = data.len();
        // The first connection breaks, the second one brings the tail, the third the rest.
        let (url, asked) = serve(
            data.clone(),
            vec![(100_000, true), (usize::MAX, true), (usize::MAX, true)],
        );
        let (download, path, _) = start(url, total);
        let mut head = vec![0; 1000];
        assert_eq!(download.read(5, &mut head).unwrap(), 1000);
        assert_eq!(head, data[5..1005]);
        assert_eq!(wait(&download), Ok(path.clone()));
        assert_eq!(std::fs::read(&path).unwrap(), data);
        assert_eq!(
            (download.loaded(), download.playable()),
            (1., f64::INFINITY)
        );
        // The published file stays readable through the open handle.
        let mut tail = vec![0; 5000];
        let at = total - 1000;
        assert_eq!(download.read(at as u64, &mut tail).unwrap(), 1000);
        assert_eq!(tail[..1000], data[at..]);
        assert_eq!(download.read(total as u64, &mut tail).unwrap(), 0);
        assert_eq!(asked.recv().unwrap(), "");
        assert_eq!(asked.recv().unwrap(), "100000-");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_end_of_a_file_is_requested_before_the_middle_arrives() {
        let data = sample(3 * 1024 * 1024);
        let (url, asked) = serve(data.clone(), vec![(2000, true), (usize::MAX, true)]);
        let total = data.len() as u64;
        let mut response = Client::new().get(url).send().unwrap();
        let mut head = vec![0; 1000];
        response.read_exact(&mut head).unwrap();
        // No receiving thread here, so only the separate request can bring the bytes.
        let path = std::env::temp_dir().join(format!("musicx-{:016x}.tmp", fastrand::u64(..)));
        std::fs::write(&path, &head).unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        let download = Download {
            kind: "mp3",
            total,
            audio: 0,
            client: Client::builder().no_proxy().build().unwrap(),
            url: response.url().clone(),
            file: Mutex::new(File::open(&path).unwrap()),
            progress: Mutex::new(Progress {
                ready: 1000,
                end: None,
            }),
            changed: Condvar::new(),
            cancelled: cancelled.clone(),
        };
        let mut tail = vec![0; 65536];
        assert_eq!(download.read(total - 1024, &mut tail).unwrap(), 1024);
        assert_eq!(tail[..1024], data[data.len() - 1024..]);
        asked.recv().unwrap();
        assert_eq!(
            asked.recv().unwrap(),
            format!("{}-{}", total - 1024, total - 1)
        );
        assert_eq!(download.playable(), 0.);
        // A skipped track releases the reader that waits for the middle.
        cancelled.store(true, Ordering::Relaxed);
        assert!(download.read(500_000, &mut tail).is_err());
        drop(download);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_cancelled_or_broken_download_leaves_no_file() {
        let data = sample(400_000);
        // The server ignores ranges, so the lost part cannot be requested.
        let (url, _) = serve(data.clone(), vec![(50_000, false), (0, false)]);
        let (download, path, cancelled) = start(url, data.len());
        std::thread::sleep(Duration::from_millis(300));
        assert!(download.loaded() < 1. && download.finished().is_none());
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(wait(&download), Err(()));
        assert!(!path.exists());
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let left = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten();
        assert!(
            left.into_iter()
                .all(|f| !f.file_name().to_string_lossy().starts_with(&stem))
        );
    }

    #[test]
    fn tags_and_ranges_are_parsed() {
        assert_eq!(audio_start(b"ID3\x03\0\0\0\0\x07\x76"), 1014);
        assert_eq!(audio_start(b"\xff\xfb\x90\0\0\0\0\0\0\0"), 0);
        assert_eq!(range_start("bytes 5-9/10", 10), Some(5));
        assert_eq!(range_start("bytes 5-9/11", 10), None);
        assert_eq!(range_start("bytes */10", 10), None);
    }
}
