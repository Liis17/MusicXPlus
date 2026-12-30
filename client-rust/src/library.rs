use crate::cache;
use gpui::RenderImage;
use image::{Frame, ImageReader, Limits, imageops::FilterType};
use reqwest::{
    Url,
    blocking::{Client, Request},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Cursor, Read},
    sync::Arc,
    time::Duration,
};

pub const PAGE_SIZE: usize = 250;
const PLAYLISTS_PER_PAGE: usize = 100;
// Feeds load to the end on their own. A common word matches far more than anyone scrolls through.
const SEARCH_LIMIT: usize = 1000;

#[derive(Clone, Copy, PartialEq)]
pub enum Refresh {
    Incremental,
    Full,
}

pub struct Library {
    cached: Option<cache::Snapshot>,
    pub(crate) client: Client,
    pub next: Option<usize>,
    pub page_error: Option<Error>,
    pub user_id: u64,
    pub name: String,
    pub avatar: Option<Arc<RenderImage>>,
    pub total: Option<u64>,
    pub tracks: Result<Arc<Vec<Track>>, Error>,
}

#[derive(Deserialize, Serialize, Clone, PartialEq)]
pub struct Album {
    #[serde(default, deserialize_with = "thumbnail")]
    pub thumb: Option<String>,
    pub title: Option<String>,
    pub id: Option<i64>,
    pub owner_id: Option<i64>,
    #[serde(skip_serializing)]
    pub access_key: Option<String>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub struct PlaylistId {
    pub owner_id: i64,
    pub id: i64,
    pub access_key: Option<String>,
}

impl Album {
    pub fn playlist_id(&self) -> Option<PlaylistId> {
        Some(PlaylistId {
            owner_id: self.owner_id?,
            id: self.id?,
            access_key: self.access_key.clone(),
        })
    }
}

#[derive(Clone, Deserialize)]
pub struct Playlist {
    #[serde(flatten)]
    pub key: PlaylistId,
    pub title: String,
    pub count: Option<usize>,
    #[serde(default, deserialize_with = "thumbnail")]
    pub photo: Option<String>,
}

#[derive(Default, Clone, PartialEq, Eq)]
pub enum TrackSource {
    #[default]
    Library,
    Playlist(PlaylistId),
    Similar(i64, i64),
    Search(String),
}

#[derive(Clone, PartialEq)]
pub struct RestrictionRequest {
    track_code: String,
    audio_id: String,
}

impl RestrictionRequest {
    fn from_item(item: &serde_json::Value) -> Option<Box<Self>> {
        let track_code = item["track_code"].as_str()?.trim();
        let owner = item["owner_id"].as_i64()?;
        let id = item["id"].as_i64()?;
        let key = item["access_key"].as_str().unwrap_or_default();
        (!track_code.is_empty()).then(|| {
            Box::new(Self {
                track_code: track_code.to_owned(),
                audio_id: format!("{owner}_{id}_{key}"),
            })
        })
    }
}

pub struct RestrictionMessage {
    pub title: String,
    pub text: String,
}

#[derive(Deserialize, Serialize, Clone, PartialEq)]
pub struct Track {
    // Temporary URLs are only valid in the current session. Never persist them in SQLite.
    #[serde(skip)]
    pub sources: Vec<crate::media_cache::Source>,
    #[serde(default)]
    pub restricted: bool,
    #[serde(skip)]
    pub popup: Option<Box<RestrictionRequest>>,
    #[serde(default, deserialize_with = "thumbnail")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_thumb: Option<String>,
    // The published track behind a copy saved in someone's library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_key: Option<(i64, i64)>,
    pub id: Option<i64>,
    pub owner_id: Option<i64>,
    pub duration: Option<u32>,
    pub album: Option<Album>,
    pub title: String,
    pub artist: String,
}

// VK sends an object of image sizes. SQLite stores only the chosen URL.
fn thumbnail<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let photo = serde_json::Value::deserialize(deserializer)?;
    let address = photo
        .as_str()
        .filter(|url| cdn_url(url).is_some())
        .or_else(|| {
            [
                "photo_135",
                "photo_68",
                "photo_270",
                "photo_300",
                "photo_600",
                "photo_1200",
            ]
            .into_iter()
            .filter_map(|key| photo.get(key)?.as_str())
            .find(|url| cdn_url(url).is_some())
        });
    Ok(address.map(str::to_owned))
}

impl Track {
    pub fn key(&self) -> Option<(i64, i64)> {
        Some((self.owner_id?, self.id?))
    }

    pub fn origin(&self) -> Option<(i64, i64)> {
        self.release_key.or(self.key())
    }

    pub fn artwork(&self) -> Option<&str> {
        self.album
            .as_ref()
            .and_then(|a| a.thumb.as_deref())
            .or(self.thumb.as_deref())
    }

    pub fn cover_name(&self) -> &str {
        self.album
            .as_ref()
            .and_then(|a| a.title.as_deref())
            .filter(|title| !title.is_empty())
            .unwrap_or(&self.artist)
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Change {
    Add((i64, i64)),
    Restore((i64, i64)),
    Remove((i64, i64)),
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Error {
    InvalidToken,
    ExpiredToken,
    Vk(u64),
    Http(u16),
    InvalidResponse,
    Timeout,
    Unavailable,
}

impl Error {
    pub fn rejects_session(self) -> bool {
        matches!(self, Self::InvalidToken | Self::ExpiredToken)
    }
}

#[derive(Clone, Deserialize)]
struct Profile {
    id: u64,
    first_name: String,
    last_name: String,
    counters: Option<Counters>,
    photo_200: Option<String>,
    photo_max_orig: Option<String>,
    photo_100: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Counters {
    audios: Option<u64>,
}

impl Profile {
    fn photos(&self) -> impl Iterator<Item = &str> {
        [
            self.photo_200.as_deref(),
            self.photo_max_orig.as_deref(),
            self.photo_100.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter(|url| !url.is_empty())
    }
}

fn parse_profile(body: serde_json::Value) -> Result<Profile, Error> {
    let profiles: Vec<Profile> =
        serde_json::from_value(response(body)?).map_err(|_| Error::InvalidResponse)?;
    let [profile]: [Profile; 1] = profiles.try_into().map_err(|_| Error::InvalidResponse)?;
    if profile.id == 0 {
        return Err(Error::InvalidResponse);
    }
    Ok(profile)
}

#[derive(Clone)]
pub struct VerifiedProfile {
    client: Client,
    profile: Profile,
}

pub fn verify_profile(
    session: &crate::auth::Session,
    lang: &str,
) -> Result<VerifiedProfile, Error> {
    let client = Client::builder()
        .user_agent(concat!("MusicX+/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .timeout(Duration::from_secs(12))
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map_err(|_| Error::Unavailable)?;
    let profile = parse_profile(request(
        &client,
        &session.access_token,
        session.device_id.as_deref(),
        lang,
        Method::Profile(session.user_id),
    )?)?;
    if session.user_id.is_some_and(|id| id != profile.id) {
        return Err(Error::InvalidResponse);
    }
    Ok(VerifiedProfile { client, profile })
}

impl VerifiedProfile {
    pub fn user_id(&self) -> u64 {
        self.profile.id
    }

    pub fn load(self, session: &crate::auth::Session, lang: &str, refresh: Refresh) -> Library {
        let Self { client, profile } = self;
        std::thread::scope(|scope| {
            let photo = scope.spawn(|| {
                profile
                    .photos()
                    .find_map(|url| public_image(&client, url, 160))
            });
            // Only a failed profile check can reject sign-in. A music-only error
            // belongs to the library, even when the account has a refresh grant.
            let (total, tracks) = collection(&profile, |method| {
                request(
                    &client,
                    &session.access_token,
                    session.device_id.as_deref(),
                    lang,
                    method,
                )
            });
            let next = tracks
                .as_ref()
                .ok()
                .and_then(|list| next_offset(0, list.len(), total));
            let cached = if refresh == Refresh::Incremental && next.is_some() {
                cache::load(profile.id)
            } else {
                None
            };
            let mut library = Library {
                cached,
                client: client.clone(),
                next,
                page_error: None,
                user_id: profile.id,
                name: format!("{} {}", profile.first_name, profile.last_name)
                    .trim()
                    .to_owned(),
                avatar: photo.join().ok().flatten(),
                total,
                tracks,
            };
            library.reuse_tail();
            library
        })
    }
}

#[derive(Clone, Copy)]
enum Method<'a> {
    Profile(Option<u64>),
    Tracks(u64, usize),
    Playlists(u64, usize),
    Playlist(&'a PlaylistId, usize),
    Similar(i64, i64, usize),
    Search(&'a str, usize),
    Restriction(&'a RestrictionRequest),
    Change(Change),
}

fn collection(
    profile: &Profile,
    call: impl Fn(Method) -> Result<serde_json::Value, Error>,
) -> (Option<u64>, Result<Arc<Vec<Track>>, Error>) {
    let mut total = profile.counters.as_ref().and_then(|c| c.audios);
    if total == Some(0) {
        return (total, Ok(Arc::new(Vec::new())));
    }
    let tracks = call(Method::Tracks(profile.id, 0)).and_then(|body| {
        let page_count = body
            .pointer("/response/count")
            .and_then(serde_json::Value::as_u64);
        let list = parse_tracks(body)?;
        total = total.or(page_count);
        if total.is_some_and(|n| n > 0) && list.is_empty() {
            return Err(Error::InvalidResponse);
        }
        Ok(list)
    });
    (total, tracks)
}

fn next_offset(offset: usize, received: usize, total: Option<u64>) -> Option<usize> {
    // VK can omit entries inside a requested range. Advancing by the shorter
    // response length would request the end of that range a second time.
    let next = offset + PAGE_SIZE;
    (received > 0 && total.map_or(received == PAGE_SIZE, |n| (next as u64) < n)).then_some(next)
}

impl Library {
    // Adding a track to "My music" makes a copy with the owner's ID and a new track ID.
    pub fn saved(&self, track: &Track) -> Option<(i64, i64)> {
        let tracks = self.tracks.as_ref().ok()?;
        let (key, origin) = (track.key()?, track.origin()?);
        let copy = |t: &&Track| t.key() == Some(key);
        tracks
            .iter()
            .find(copy)
            .or_else(|| tracks.iter().find(|t| t.origin() == Some(origin)))?
            .key()
    }

    pub fn toggle(&self, track: &Track, origin: (i64, i64)) -> Change {
        match self.saved(track) {
            Some(copy) => Change::Remove(copy),
            // An upload of the user has no other original to add again.
            None if u64::try_from(origin.0) == Ok(self.user_id) => Change::Restore(origin),
            // Another user's copy is added by its own ID, the way Music-M does it.
            None => Change::Add(
                track
                    .key()
                    .filter(|(owner, _)| u64::try_from(*owner) != Ok(self.user_id))
                    .unwrap_or(origin),
            ),
        }
    }

    pub fn apply(&mut self, change: Change, id: i64, track: &Track) {
        // A refresh started meanwhile reads the new list from VK.
        let (None, Ok(tracks)) = (self.next, &mut self.tracks) else {
            return;
        };
        let owner = self.user_id as i64;
        let before = tracks.len();
        if let Change::Remove(key) = change {
            Arc::make_mut(tracks).retain(|t| t.key() != Some(key));
        } else if tracks.iter().all(|t| t.key() != Some((owner, id))) {
            let mut copy = track.clone();
            copy.release_key = track.origin().filter(|key| *key != (owner, id));
            copy.owner_id = Some(owner);
            copy.id = Some(id);
            Arc::make_mut(tracks).insert(0, copy);
        }
        self.total = self
            .total
            .map(|total| (total + tracks.len() as u64).saturating_sub(before as u64));
    }

    fn reuse_tail(&mut self) {
        if self.next.is_none() {
            self.cached = None;
            return;
        }
        if let (Ok(tracks), Some(cached)) = (&mut self.tracks, &self.cached)
            && let Some(tail) = cached.tail(self.total, tracks)
        {
            Arc::make_mut(tracks).extend_from_slice(tail);
            self.next = None;
            self.cached = None;
        }
    }

    pub fn next_request(
        &self,
        lang: &'static str,
    ) -> Option<
        impl Fn(&crate::auth::Session) -> Result<Arc<Vec<Track>>, Error>
        + Clone
        + Send
        + 'static
        + use<>,
    > {
        Some(self.page_request(lang, TrackSource::Library, self.next?))
    }

    pub fn page_request(
        &self,
        lang: &'static str,
        source: TrackSource,
        offset: usize,
    ) -> impl Fn(&crate::auth::Session) -> Result<Arc<Vec<Track>>, Error> + Clone + Send + 'static + use<>
    {
        let user = self.user_id;
        let client = self.client.clone();
        move |session: &crate::auth::Session| {
            track_page(&client, session, lang, user, &source, offset)
                .map(|(items, _)| Arc::new(items))
        }
    }

    pub fn append_page(&mut self, result: Result<Arc<Vec<Track>>, Error>) {
        let (Some(offset), Ok(tracks)) = (self.next, &mut self.tracks) else {
            return;
        };
        self.page_error = None;
        match result {
            Err(e) => self.page_error = Some(e),
            Ok(page) if page.is_empty() => {
                self.next = None;
                if self.total.is_some_and(|n| n > offset as u64) {
                    self.page_error = Some(Error::InvalidResponse);
                }
            }
            Ok(page)
                if page.len() == PAGE_SIZE
                    && tracks.len() >= page.len()
                    && same_tracks(&tracks[tracks.len() - page.len()..], &page) =>
            {
                self.next = None;
                self.page_error = Some(Error::InvalidResponse);
            }
            Ok(page) => {
                self.next = next_offset(offset, page.len(), self.total);
                Arc::make_mut(tracks).extend(Arc::unwrap_or_clone(page));
                self.reuse_tail();
            }
        }
    }
}

pub fn same_tracks(a: &[Track], b: &[Track]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match x.key() {
            Some(key) => Some(key) == y.key(),
            None => x == y,
        })
}

// A repeated track can have incomplete metadata on one occurrence. Prefer
// a valid source, then an explicit restriction, over a missing URL.
pub fn matching_track(page: &[Track], key: Option<(i64, i64)>) -> Option<&Track> {
    let key = key?;
    page.iter()
        .filter(|t| t.key() == Some(key))
        .max_by_key(|t| (!t.sources.is_empty(), t.restricted))
}

// A page fetched to renew one URL may also change availability for other
// cached rows. Do not replace the list, reorder duplicates or match by title.
pub fn sync_restrictions(tracks: &mut Arc<Vec<Track>>, page: &[Track]) -> bool {
    if tracks.is_empty() {
        return false;
    }
    let mut updates = std::collections::HashMap::new();
    for row in page {
        let Some(key) = row.key() else { continue };
        if !row.sources.is_empty() {
            updates.insert(key, row);
        } else if row.restricted {
            updates.entry(key).or_insert(row);
        }
    }
    let mut changed = false;
    for i in 0..tracks.len() {
        if let Some(row) = tracks[i].key().and_then(|k| updates.get(&k))
            && tracks[i].restricted != row.restricted
        {
            let track = &mut Arc::make_mut(tracks)[i];
            track.restricted = row.restricted;
            track.popup.clone_from(&row.popup);
            track.sources.clone_from(&row.sources);
            changed = true;
        }
    }
    changed
}

fn build_request(
    client: &Client,
    token: &str,
    device_id: Option<&str>,
    lang: &str,
    method: Method<'_>,
) -> Result<Request, Error> {
    let mut params = vec![
        ("access_token", token.to_owned()),
        ("v", crate::auth::API_VERSION.to_owned()),
        ("lang", lang.to_owned()),
    ];
    if let Some(device_id) = device_id {
        params.push(("device_id", device_id.to_owned()));
    }
    let url = match method {
        Method::Profile(user_id) => {
            if let Some(user_id) = user_id {
                params.push(("user_ids", user_id.to_string()));
            }
            params.push((
                "fields",
                "photo_200,photo_max_orig,photo_100,counters".to_owned(),
            ));
            "https://api.vk.ru/method/users.get"
        }
        Method::Tracks(owner, offset) => {
            params.push(("owner_id", owner.to_string()));
            params.extend([
                ("offset", offset.to_string()),
                ("count", PAGE_SIZE.to_string()),
            ]);
            "https://api.vk.ru/method/audio.get"
        }
        Method::Playlists(owner, offset) => {
            params.extend([
                ("owner_id", owner.to_string()),
                ("offset", offset.to_string()),
                ("count", PLAYLISTS_PER_PAGE.to_string()),
            ]);
            "https://api.vk.ru/method/audio.getPlaylists"
        }
        Method::Playlist(key, offset) => {
            params.extend([
                ("owner_id", key.owner_id.to_string()),
                ("playlist_id", key.id.to_string()),
                ("offset", offset.to_string()),
                ("count", PAGE_SIZE.to_string()),
            ]);
            if let Some(key) = key.access_key.as_ref().filter(|v| !v.is_empty()) {
                params.push(("access_key", key.clone()));
            }
            "https://api.vk.ru/method/audio.get"
        }
        Method::Similar(owner, id, offset) => {
            params.extend([
                ("target_audio", format!("{owner}_{id}")),
                ("offset", offset.to_string()),
                ("count", PAGE_SIZE.to_string()),
            ]);
            "https://api.vk.ru/method/audio.getRecommendations"
        }
        Method::Search(query, offset) => {
            params.extend([
                ("q", query.to_owned()),
                ("offset", offset.to_string()),
                ("count", PAGE_SIZE.to_string()),
            ]);
            "https://api.vk.ru/method/audio.search"
        }
        Method::Restriction(popup) => {
            params.push(("track_code", popup.track_code.clone()));
            params.push(("audio_id", popup.audio_id.clone()));
            "https://api.vk.ru/method/audio.getRestrictionPopup"
        }
        Method::Change(change) => {
            let ((owner, id), url) = match change {
                Change::Add(key) => (key, "https://api.vk.ru/method/audio.add"),
                Change::Restore(key) => (key, "https://api.vk.ru/method/audio.restore"),
                Change::Remove(key) => (key, "https://api.vk.ru/method/audio.delete"),
            };
            params.extend([
                ("audio_id", id.to_string()),
                ("owner_id", owner.to_string()),
            ]);
            url
        }
    };
    crate::auth::api_headers(client.post(url))
        .form(&params)
        .build()
        .map_err(|_| Error::Unavailable)
}

fn request(
    client: &Client,
    token: &str,
    device_id: Option<&str>,
    lang: &str,
    method: Method<'_>,
) -> Result<serde_json::Value, Error> {
    let result = client
        .execute(build_request(client, token, device_id, lang, method)?)
        .map_err(|e| {
            if e.is_timeout() {
                Error::Timeout
            } else {
                Error::Unavailable
            }
        })?;
    if result.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err(Error::InvalidToken);
    }
    if !result.status().is_success() {
        return Err(Error::Http(result.status().as_u16()));
    }
    // Parse from memory so the JSON decoder does not read the network stream byte by byte.
    const LIMIT: u64 = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    result
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Unavailable)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Error::InvalidResponse);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse)
}

pub(crate) fn response(mut body: serde_json::Value) -> Result<serde_json::Value, Error> {
    if let Some(error) = body.get("error") {
        return Err(match error["error_code"].as_u64() {
            Some(5) => Error::InvalidToken,
            Some(1117) => Error::ExpiredToken,
            Some(code) => Error::Vk(code),
            None => Error::InvalidResponse,
        });
    }
    body.get_mut("response")
        .map(serde_json::Value::take)
        .ok_or(Error::InvalidResponse)
}

pub(crate) fn cdn_url(address: &str) -> Option<Url> {
    checked_cdn_url(address, &[])
}

pub(crate) fn audio_url(address: &str) -> Option<Url> {
    checked_cdn_url(address, &["okcdn.ru"])
}

fn checked_cdn_url(address: &str, extra: &[&str]) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || ![
            "vk.com",
            "vk.ru",
            "userapi.com",
            "vkuserphoto.ru",
            "vk-cdn.net",
            "vkuseraudio.net",
            "vkuseraudio.ru",
            "vkuseraudio.com",
            "vkusercdn.ru",
            "vkusercdn.net",
        ]
        .iter()
        .chain(extra)
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    {
        return None;
    }
    Some(url)
}

fn public_image(client: &Client, address: &str, size: u32) -> Option<Arc<RenderImage>> {
    decode_image(&image_bytes(client, address)?.0, size)
}

pub fn image_bytes(client: &Client, address: &str) -> Option<(Vec<u8>, bool)> {
    let url = cdn_url(address)?;
    // Fetch the public image separately. Never attach the session token to a CDN request.
    let response = client.get(url).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let cacheable = crate::media_cache::cacheable(&response);
    let mut bytes = Vec::new();
    response
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 4 * 1024 * 1024).then_some((bytes, cacheable))
}

pub fn decode_image(bytes: &[u8], size: u32) -> Option<Arc<RenderImage>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let side = image.width().min(image.height());
    let mut pixels = image
        .crop_imm(
            (image.width() - side) / 2,
            (image.height() - side) / 2,
            side,
            side,
        )
        .resize_exact(size, size, FilterType::Triangle)
        .into_rgba8();
    // GPUI stores image frames in BGRA order.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

pub type Page<T> = (Vec<T>, Option<usize>);

fn parse_page<T>(
    body: serde_json::Value,
    offset: usize,
    limit: usize,
    parse: impl Fn(serde_json::Value) -> Result<T, Error>,
) -> Result<Page<T>, Error> {
    let mut response = response(body)?;
    let total = response.get("count").and_then(serde_json::Value::as_u64);
    let items = response
        .get_mut("items")
        .ok_or(Error::InvalidResponse)?
        .take();
    let serde_json::Value::Array(items) = items else {
        return Err(Error::InvalidResponse);
    };
    let end = offset + items.len();
    let more =
        !items.is_empty() && total.map_or(items.len() >= limit, |count| end < count as usize);
    let rows = items.into_iter().map(parse).collect::<Result<_, _>>()?;
    Ok((rows, more.then_some(end)))
}

fn parse_track(item: serde_json::Value) -> Result<Track, Error> {
    let sources = crate::media_cache::sources(&item);
    let large_thumb = [item.pointer("/album/thumb"), item.get("thumb")]
        .into_iter()
        .flatten()
        .find_map(|photo| {
            ["photo_600", "photo_1200", "photo_300", "photo_270"]
                .into_iter()
                .filter_map(|key| photo.get(key)?.as_str())
                .find(|url| cdn_url(url).is_some())
                .map(str::to_owned)
        });
    let restriction = &item["content_restricted"];
    let restricted = sources.is_empty()
        && (restriction.is_object()
            || restriction == true
            || restriction.as_u64().is_some_and(|code| code > 0)
            || restriction
                .as_str()
                .is_some_and(|s| !matches!(s.trim(), "" | "0" | "false")));
    let release_key = item["release_audio_id"].as_str().and_then(|key| {
        let mut parts = key.split('_').map(str::parse);
        Some((parts.next()?.ok()?, parts.next()?.ok()?))
    });
    let popup = if restricted {
        RestrictionRequest::from_item(&item)
    } else {
        None
    };
    let mut track: Track = serde_json::from_value(item).map_err(|_| Error::InvalidResponse)?;
    track.sources = sources;
    track.large_thumb = large_thumb;
    track.release_key = release_key;
    track.restricted = restricted;
    track.popup = popup;
    Ok(track)
}

fn parse_restriction(body: serde_json::Value) -> Result<RestrictionMessage, Error> {
    let data = response(body)?;
    let field = |name: &str| data[name].as_str().unwrap_or_default().trim().to_owned();
    let title = field("title");
    let text = field("text");
    if title.is_empty() && text.is_empty() {
        return Err(Error::InvalidResponse);
    }
    Ok(RestrictionMessage { title, text })
}

pub fn restriction_popup(
    client: &Client,
    session: &crate::auth::Session,
    lang: &str,
    popup: &RestrictionRequest,
) -> Result<RestrictionMessage, Error> {
    parse_restriction(request(
        client,
        &session.access_token,
        session.device_id.as_deref(),
        lang,
        Method::Restriction(popup),
    )?)
}

// Returns the track ID in the library of the user, or None if VK made the change
// but the new copy could not be found.
pub fn change(
    client: &Client,
    session: &crate::auth::Session,
    lang: &str,
    user: u64,
    change: Change,
    track: &Track,
) -> Result<Option<i64>, Error> {
    let result = response(request(
        client,
        &session.access_token,
        session.device_id.as_deref(),
        lang,
        Method::Change(change),
    )?)?;
    match change {
        // Any answer without an error means the track is added. Failing here would
        // invite another click, or a renewal would repeat the request, and add it twice.
        Change::Add(key) => Ok(result.as_i64().or_else(|| {
            let source = &TrackSource::Library;
            let (rows, _) = track_page(client, session, lang, user, source, 0).ok()?;
            new_copy(&rows, key, track)
        })),
        Change::Restore((_, id)) | Change::Remove((_, id)) => Ok(Some(id)),
    }
}

// VK puts a new copy first, but does not always name its original.
fn new_copy(rows: &[Track], added: (i64, i64), track: &Track) -> Option<i64> {
    let original = |t: &&Track| {
        t.release_key
            .is_some_and(|key| key == added || Some(key) == track.origin())
    };
    rows.iter()
        .find(original)
        .or_else(|| {
            rows.first()
                .filter(|t| t.title == track.title && t.artist == track.artist)
        })?
        .id
}

fn parse_tracks(body: serde_json::Value) -> Result<Arc<Vec<Track>>, Error> {
    parse_page(body, 0, PAGE_SIZE, parse_track).map(|(items, _)| Arc::new(items))
}

pub fn track_page(
    client: &Client,
    session: &crate::auth::Session,
    lang: &str,
    user: u64,
    source: &TrackSource,
    offset: usize,
) -> Result<Page<Track>, Error> {
    let method = match source {
        TrackSource::Library => Method::Tracks(user, offset),
        TrackSource::Playlist(key) => Method::Playlist(key, offset),
        TrackSource::Similar(owner, id) => Method::Similar(*owner, *id, offset),
        TrackSource::Search(query) => Method::Search(query, offset),
    };
    let body = request(
        client,
        &session.access_token,
        session.device_id.as_deref(),
        lang,
        method,
    )?;
    let (rows, next) = parse_page(body, offset, PAGE_SIZE, parse_track)?;
    let next = next.filter(|n| !matches!(source, TrackSource::Search(_)) || *n < SEARCH_LIMIT);
    Ok((rows, next))
}

pub fn playlist_page(
    client: &Client,
    session: &crate::auth::Session,
    lang: &str,
    user: u64,
    offset: usize,
) -> Result<Page<Playlist>, Error> {
    let body = request(
        client,
        &session.access_token,
        session.device_id.as_deref(),
        lang,
        Method::Playlists(user, offset),
    )?;
    parse_page(body, offset, PLAYLISTS_PER_PAGE, |item| {
        serde_json::from_value(item).map_err(|_| Error::InvalidResponse)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn vk_rejection_is_distinct_from_an_unreadable_list() {
        let rejection =
            parse_tracks(json!({"error":{"error_code":8,"error_msg":"Invalid request"}})).err();
        let malformed = parse_tracks(json!({"response":{}})).err();
        assert_eq!(rejection, Some(Error::Vk(8)));
        assert_eq!(malformed, Some(Error::InvalidResponse));
    }

    fn profile_with_count(count: Option<u64>) -> Profile {
        parse_profile(json!({"response":[{
            "id":42, "first_name":"A", "last_name":"B", "counters":{"audios":count}
        }]}))
        .unwrap()
    }

    #[test]
    fn profile_count_survives_an_unavailable_track_list() {
        for (code, error) in [
            (8, Error::Vk(8)),
            (5, Error::InvalidToken),
            (1117, Error::ExpiredToken),
        ] {
            let (total, tracks) =
                collection(&profile_with_count(Some(1256)), |method| match method {
                    Method::Tracks(42, 0) => Ok(json!({"error":{"error_code":code}})),
                    _ => panic!("wrong method or owner"),
                });
            assert_eq!(total, Some(1256));
            assert_eq!(tracks.err(), Some(error));
        }
    }

    #[test]
    fn a_single_item_does_not_imply_a_total_of_one() {
        let (total, tracks) = collection(&profile_with_count(None), |method| match method {
            Method::Tracks(42, 0) => Ok(json!({"response":{"items":[{"artist":"A","title":"B"}]}})),
            _ => panic!("wrong method or owner"),
        });
        assert_eq!(total, None);
        assert_eq!(tracks.unwrap().len(), 1);
    }

    #[test]
    fn reads_a_page_with_extra_fields_from_the_dotnet_audio_model() {
        // Synthetic response with ResponseData.Items and Audio fields from MusicX.Core.
        let body = r#"{"response":{"count":251,"items":[
            {"id":1,"owner_id":42,"artist":"Группа","title":"Трек 1","duration":195,
             "album":null,"main_artists":[{"name":"Группа"}]},
            {"id":2,"owner_id":42,"artist":"B","title":"Two","subtitle":null}
        ]}}"#;
        let (total, tracks) = collection(&profile_with_count(None), |method| match method {
            Method::Tracks(42, 0) => Ok(serde_json::from_reader(body.as_bytes()).unwrap()),
            _ => unreachable!(),
        });
        let tracks = tracks.unwrap();
        assert_eq!(total, Some(251));
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].artist, "Группа");
        assert_eq!(tracks[1].title, "Two");
    }

    #[test]
    fn empty_library_needs_no_list_request() {
        let (total, tracks) = collection(&profile_with_count(Some(0)), |_| unreachable!());
        assert_eq!(total, Some(0));
        assert!(tracks.unwrap().is_empty());
    }

    #[test]
    fn nonempty_count_and_missing_items_do_not_report_an_empty_library() {
        let (total, tracks) = collection(&profile_with_count(Some(1)), |method| match method {
            Method::Tracks(_, _) => Ok(json!({"response":{"items":[]}})),
            _ => unreachable!(),
        });
        assert_eq!(total, Some(1));
        assert_eq!(tracks.err(), Some(Error::InvalidResponse));
    }

    #[test]
    fn profile_uses_original_photo_when_the_thumbnail_is_missing() {
        let profile = parse_profile(
            json!({"response":[{"id":42,"first_name":"A","last_name":"B",
            "photo_max_orig":"https://vk.ru/photo","photo_100":"https://vk.ru/small"}]}),
        )
        .unwrap();
        assert_eq!(
            profile.photos().collect::<Vec<_>>(),
            ["https://vk.ru/photo", "https://vk.ru/small"]
        );
    }

    #[test]
    fn pages_resume_after_error_and_keep_track_order() {
        let page = |start: usize, len: usize| {
            parse_tracks(json!({"response":{"items":(start..start+len)
            .map(|i|json!({"title":i.to_string(),"artist":"A","id":i})).collect::<Vec<_>>()}}))
        };
        let mut lib = Library {
            cached: None,
            client: Client::new(),
            user_id: 42,
            name: String::new(),
            avatar: None,
            total: Some(1768),
            tracks: page(0, 250),
            next: next_offset(0, 250, Some(1768)),
            page_error: None,
        };
        lib.append_page(Err(Error::Timeout));
        assert_eq!(lib.next, Some(250));
        assert_eq!(lib.page_error, Some(Error::Timeout));
        for i in (250..1768).step_by(250) {
            assert_eq!(lib.next, Some(i));
            lib.append_page(page(i, 250.min(1768 - i)));
        }
        assert_eq!(lib.next, None);
        assert_eq!(lib.page_error, None);
        let list = lib.tracks.as_ref().unwrap();
        assert_eq!(list.len(), 1768);
        assert!(list.iter().enumerate().all(|(i, t)| t.id == Some(i as i64)));
        assert_eq!(next_offset(1750, 17, Some(1768)), None);
        assert_eq!(next_offset(250, 249, Some(1768)), Some(500));
        assert_eq!(next_offset(250, 10, None), None);
        assert_eq!(next_offset(0, 250, None), Some(250));
        assert_eq!(next_offset(0, 0, Some(1768)), None);
        assert_eq!(next_offset(0, 250, Some(250)), None);
    }

    #[test]
    fn a_saved_copy_is_recognized_by_its_original_and_can_be_added_back() {
        let rows = parse_tracks(json!({"response":{"items":[
            {"artist":"A","title":"Copy","owner_id":42,"id":7,"release_audio_id":"-20_5"},
            {"artist":"A","title":"Upload","owner_id":42,"id":8}
        ]}}));
        let found = |owner: i64, id: i64| {
            parse_track(json!({"artist":"A","title":"X","owner_id":owner,"id":id})).unwrap()
        };
        let mut lib = Library {
            cached: None,
            client: Client::new(),
            user_id: 42,
            name: String::new(),
            avatar: None,
            total: Some(2),
            tracks: rows,
            next: None,
            page_error: None,
        };
        let playing = lib.tracks.as_ref().unwrap().clone();
        // The same track from the search has the ID of the original.
        assert_eq!(lib.saved(&found(-20, 5)), Some((42, 7)));
        assert_eq!(lib.saved(&found(-20, 6)), None);

        let toggle = |lib: &Library, t: &Track| lib.toggle(t, t.origin().unwrap());
        for (track, back, id) in [
            (&playing[0], Change::Add((-20, 5)), 9),
            (&playing[1], Change::Restore((42, 8)), 8),
        ] {
            let remove = toggle(&lib, track);
            assert_eq!(remove, Change::Remove(track.key().unwrap()));
            lib.apply(remove, 0, track);
            assert_eq!((lib.saved(track), lib.total), (None, Some(1)));
            assert_eq!(toggle(&lib, track), back);
            lib.apply(back, id, track);
            assert_eq!((lib.saved(track), lib.total), (Some((42, id)), Some(2)));
        }
        let rows = serde_json::to_vec(lib.tracks.as_ref().unwrap().as_ref()).unwrap();
        lib.tracks = Ok(Arc::new(serde_json::from_slice(&rows).unwrap()));
        assert_eq!(lib.saved(&found(-20, 5)), Some((42, 9)));
        // Pages that are still loading rely on the old offsets.
        lib.next = Some(250);
        lib.apply(Change::Remove((42, 9)), 9, &playing[0]);
        assert_eq!(lib.total, Some(2));
    }

    #[test]
    fn a_new_copy_is_found_when_vk_does_not_return_its_id() {
        let rows = parse_tracks(json!({"response":{"items":[
            {"artist":"A","title":"Upload","owner_id":42,"id":9},
            {"artist":"A","title":"Release","owner_id":42,"id":8,"release_audio_id":"-20_5"},
            {"artist":"A","title":"Old","owner_id":42,"id":7}
        ]}}))
        .unwrap();
        let track = |title: &str, release: Option<&str>| {
            parse_track(json!({
                "artist":"A","title":title,"owner_id":77,"id":3,"release_audio_id":release
            }))
            .unwrap()
        };
        let find = |t: Track| new_copy(&rows, (77, 3), &t);
        assert_eq!(find(track("Renamed", Some("-20_5"))), Some(8));
        assert_eq!(find(track("Upload", None)), Some(9));
        assert_eq!(find(track("Old", None)), None);

        let lib = Library {
            cached: None,
            client: Client::new(),
            user_id: 42,
            name: String::new(),
            avatar: None,
            total: Some(0),
            tracks: Ok(Arc::default()),
            next: None,
            page_error: None,
        };
        let shared = track("Release", Some("-20_5"));
        assert_eq!(
            lib.toggle(&shared, shared.origin().unwrap()),
            Change::Add((77, 3))
        );
    }

    #[test]
    fn token_is_only_in_the_form_body_for_vk_methods() {
        let client = Client::new();
        let token = "synthetic-token+value=";
        let key = PlaylistId {
            owner_id: -27,
            id: 18,
            access_key: Some("test+key".into()),
        };
        for (method, path, params) in [
            (
                Method::Profile(Some(42)),
                "users.get",
                "user_ids=42&fields=photo_200%2Cphoto_max_orig%2Cphoto_100%2Ccounters",
            ),
            (
                Method::Tracks(42, 0),
                "audio.get",
                "owner_id=42&offset=0&count=250",
            ),
            (
                Method::Playlists(42, 100),
                "audio.getPlaylists",
                "owner_id=42&offset=100&count=100",
            ),
            (
                Method::Playlist(&key, 250),
                "audio.get",
                "owner_id=-27&playlist_id=18&offset=250&count=250&access_key=test%2Bkey",
            ),
            (
                Method::Similar(-27, 18, 0),
                "audio.getRecommendations",
                "target_audio=-27_18&offset=0&count=250",
            ),
            (
                Method::Search("Кино & кровь", 250),
                "audio.search",
                "q=%D0%9A%D0%B8%D0%BD%D0%BE+%26+%D0%BA%D1%80%D0%BE%D0%B2%D1%8C&offset=250&count=250",
            ),
            (
                Method::Change(Change::Add((-20, 5))),
                "audio.add",
                "audio_id=5&owner_id=-20",
            ),
            (
                Method::Change(Change::Remove((42, 7))),
                "audio.delete",
                "audio_id=7&owner_id=42",
            ),
            (
                Method::Change(Change::Restore((42, 7))),
                "audio.restore",
                "audio_id=7&owner_id=42",
            ),
        ] {
            let req = build_request(&client, token, Some("device"), "en", method).unwrap();
            assert_eq!(req.method(), reqwest::Method::POST);
            assert_eq!(
                req.url().as_str(),
                format!("https://api.vk.ru/method/{path}")
            );
            assert!(!req.headers().contains_key("authorization"));
            assert!(
                req.headers()["user-agent"]
                    .to_str()
                    .unwrap()
                    .starts_with("VKAndroidApp/")
            );
            assert_eq!(req.headers()["x-vk-android-client"], "new");
            assert_eq!(req.headers()["referer"], "https://id.vk.ru/");
            assert_eq!(req.headers()["origin"], "https://id.vk.ru");
            let body = req.body().unwrap().as_bytes().unwrap();
            assert_eq!(
                body,
                format!(
                    "access_token=synthetic-token%2Bvalue%3D&v=5.291&lang=en&device_id=device&{params}"
                )
                .as_bytes()
            );
        }
    }

    #[test]
    fn playlists_preserve_their_owners_and_album_keys_stay_out_of_sqlite() {
        let body = json!({"response":{"count":108,"items":[
            {"owner_id":-4,"id":10,"title":"One","count":22,"access_key":"in-memory",
             "photo":{"photo_270":"https://a.userapi.com/cover.jpg"}},
            {"owner_id":3,"id":10,"title":"Two"}
        ]}});
        let (items, next) = parse_page(body, 100, PLAYLISTS_PER_PAGE, |v| {
            serde_json::from_value::<Playlist>(v).map_err(|_| Error::InvalidResponse)
        })
        .unwrap();
        assert_eq!(next, Some(102));
        assert_eq!(
            items[0].photo.as_deref(),
            Some("https://a.userapi.com/cover.jpg")
        );
        assert_ne!(items[0].key.owner_id, items[1].key.owner_id);
        assert_eq!(items[0].count, Some(22));
        assert_eq!(items[1].title, "Two");
        let album: Album =
            serde_json::from_value(json!({"owner_id":-4,"id":10,"access_key":"in-memory"}))
                .unwrap();
        assert!(album.playlist_id().as_ref() == Some(&items[0].key));
        assert!(!serde_json::to_string(&album).unwrap().contains("in-memory"));
        let empty = json!({"response":{"count":108,"items":[]}});
        assert_eq!(
            parse_page(empty, 102, PAGE_SIZE, parse_track).unwrap().1,
            None
        );
    }

    #[test]
    fn anonymous_token_expiry_does_not_reject_the_users_saved_login() {
        let err = json!({"error":{"error_code":1114}});
        assert_eq!(parse_profile(err.clone()).err(), Some(Error::Vk(1114)));
        assert_eq!(parse_tracks(err).err(), Some(Error::Vk(1114)));
    }

    #[test]
    fn profile_requires_one_user_and_rejects_expired_sessions() {
        let profile =
            parse_profile(json!({"response":[{"id":1,"first_name":"A","last_name":"B"}]})).unwrap();
        assert_eq!(profile.first_name, "A");
        assert!(profile.photo_200.is_none());
        assert_eq!(
            parse_profile(json!({"response":[]})).err(),
            Some(Error::InvalidResponse)
        );
        assert_eq!(
            parse_profile(json!({"response":[{"id":0,"first_name":"","last_name":""}]})).err(),
            Some(Error::InvalidResponse)
        );
        for (code, error) in [(5, Error::InvalidToken), (1117, Error::ExpiredToken)] {
            let body = json!({"error":{"error_code":code}});
            assert_eq!(parse_profile(body.clone()).err(), Some(error));
            assert_eq!(parse_tracks(body).err(), Some(error));
        }
    }

    #[test]
    fn tracks_preserve_order_and_distinguish_empty_from_denied() {
        let items = parse_tracks(json!({"response":{"count":2,"items":[
            {"artist":"A", "title":"One"}, {"artist":"B", "title":"Two"}
        ]}}))
        .unwrap();
        assert_eq!(items[0].artist, "A");
        assert_eq!(items[1].title, "Two");
        assert!(
            parse_tracks(json!({"response":{"items":[]}}))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            parse_tracks(json!({"error":{"error_code":3}})).err(),
            Some(Error::Vk(3))
        );
        assert_eq!(
            parse_tracks(json!({"error":{"error_code":15}})).err(),
            Some(Error::Vk(15))
        );
        assert_eq!(
            parse_tracks(json!({"response":{}})).err(),
            Some(Error::InvalidResponse)
        );
    }

    #[test]
    fn both_vk_restriction_codes_block_playback_and_popup_keys_stay_in_memory() {
        for code in [1, 7] {
            let track = parse_track(json!({
                "id":9,"owner_id":-2,"artist":"A","title":"B","content_restricted":code,
                "track_code":"marker+value","access_key":"private-key"
            }))
            .unwrap();
            assert!(track.restricted);
            let popup = track.popup.as_deref().unwrap();
            let req = build_request(
                &Client::new(),
                "test",
                None,
                "ru",
                Method::Restriction(popup),
            )
            .unwrap();
            assert_eq!(req.url().path(), "/method/audio.getRestrictionPopup");
            let body = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
            assert!(body.ends_with("track_code=marker%2Bvalue&audio_id=-2_9_private-key"));
            let stored = serde_json::to_string(&track).unwrap();
            assert!(!stored.contains("marker") && !stored.contains("private-key"));
            let cached: Track = serde_json::from_str(&stored).unwrap();
            assert!(cached.restricted && cached.popup.is_none());
        }
    }

    #[test]
    fn only_a_playable_refresh_lifts_a_saved_restriction() {
        let item = json!({"id":8,"owner_id":3,"artist":"A","title":"B"});
        let mut saved = parse_track(item.clone()).unwrap();
        saved.restricted = true;
        let mut rows = Arc::new(vec![saved.clone()]);
        assert!(!sync_restrictions(
            &mut rows,
            &[parse_track(item.clone()).unwrap()]
        ));
        assert!(rows[0].restricted);
        let mut playable = item;
        playable["url"] = json!("https://audio.okcdn.ru/available.mp3");
        let page = [parse_track(playable).unwrap(), saved];
        assert!(!matching_track(&page, rows[0].key()).unwrap().restricted);
        assert!(sync_restrictions(&mut rows, &page));
        assert!(!rows[0].restricted && !rows[0].sources.is_empty());
    }

    #[test]
    fn restriction_notice_keeps_a_title_only_response_and_ignores_unrelated_fields() {
        let message =
            parse_restriction(json!({"response":{"title":" Трек недоступен ", "icons":[]}}))
                .unwrap();
        assert_eq!(message.title, "Трек недоступен");
        assert!(message.text.is_empty());
        let message =
            parse_restriction(json!({"response":{"title":"Title","text":"Details"}})).unwrap();
        assert_eq!(message.text, "Details");
        assert!(parse_restriction(json!({"response":{"title":null,"text":"  "}})).is_err());
        assert!(
            parse_restriction(json!({"error":{"error_code":7,"error_msg":"Internal"}})).is_err()
        );
    }

    #[test]
    fn missing_address_is_distinct_from_an_explicit_vk_restriction() {
        let tracks = parse_tracks(json!({"response":{"items":[
            {"artist":"A","title":"B","url":"","content_restricted":{"reason":"test"}},
            {"artist":"A","title":"C","url":""},
            {"artist":"A","title":"D","url":"","content_restricted":false},
            {"artist":"A","title":"E","url":"https://audio.okcdn.ru/track.mp3"}
        ]}}))
        .unwrap();
        assert!(tracks[0].restricted);
        assert!(tracks[1..].iter().all(|track| !track.restricted));
        assert_eq!(tracks[3].sources.len(), 1);
        let stored = serde_json::to_value(&tracks[..]).unwrap();
        assert_eq!(stored[0]["restricted"], true);
        assert!(stored[0].get("content_restricted").is_none());
    }

    #[test]
    fn playback_addresses_stay_out_of_the_sqlite_snapshot() {
        let tracks = parse_tracks(json!({"response":{"items":[{
            "owner_id": 3, "id": 8, "artist":"A", "title":"Song",
            "url":"https://audio.vkuseraudio.net/sample.mp3?temporary=one",
            "audio_streams":[{"type":"hls_ts","url":"https://cdn.vk.com/sample.m3u8?temporary=two"}]
        }]}}))
        .unwrap();
        assert_eq!(tracks[0].sources.len(), 2);
        let json = serde_json::to_string(tracks.as_ref()).unwrap();
        assert!(!json.contains("temporary") && !json.contains("https:"));
        let cached: Vec<Track> = serde_json::from_str(&json).unwrap();
        assert!(cached[0].sources.is_empty());
        assert!(same_tracks(&tracks, &cached));
    }

    #[test]
    fn full_player_can_use_a_large_image_without_loading_it_for_every_row() {
        let track = parse_track(json!({"artist":"A","title":"X","album":{"thumb":{
            "photo_135":"https://a.userapi.com/row.jpg",
            "photo_600":"https://a.userapi.com/large.jpg"
        }}}))
        .unwrap();
        assert_eq!(track.artwork(), Some("https://a.userapi.com/row.jpg"));
        let cached: Track = serde_json::from_value(serde_json::to_value(&track).unwrap()).unwrap();
        assert_eq!(
            cached.large_thumb.as_deref(),
            Some("https://a.userapi.com/large.jpg")
        );
        let old: Track = serde_json::from_value(json!({"artist":"A","title":"X"})).unwrap();
        assert!(old.large_thumb.is_none());
    }

    #[test]
    fn artwork_prefers_album_then_track_and_survives_cache_serialization() {
        let tracks=parse_tracks(json!({"response":{"items":[
            {"artist":"A","title":"X","album":{"thumb":{"photo_68":"https://a.userapi.com/s.jpg","photo_135":"https://a.userapi.com/m.jpg"}},
             "thumb":{"photo_135":"https://a.userapi.com/track.jpg"}},
            {"artist":"A","title":"Y","album":{"thumb":null},"thumb":{"photo_135":"http://vk.com/unsafe","photo_68":"https://vk.com/cover.jpg"}},
            {"artist":"B","title":"Z","thumb":{"photo_135":"https://vk.com.example.org/cover.jpg"}}
        ]}})).unwrap();
        assert_eq!(tracks[0].artwork(), Some("https://a.userapi.com/m.jpg"));
        assert_eq!(tracks[1].artwork(), Some("https://vk.com/cover.jpg"));
        assert_eq!(tracks[2].artwork(), None);
        let cached: Vec<Track> =
            serde_json::from_slice(&serde_json::to_vec(tracks.as_ref()).unwrap()).unwrap();
        assert!(cached == *tracks);
    }

    #[test]
    fn avatar_is_bgra_and_invalid_images_fall_back() {
        let photo = image::RgbaImage::from_pixel(2, 2, image::Rgba([30, 60, 90, 255]));
        let mut png = Cursor::new(Vec::new());
        photo.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let decoded = decode_image(png.get_ref(), 160).unwrap();
        assert_eq!(&decoded.as_bytes(0).unwrap()[..4], &[90, 60, 30, 255]);
        assert!(decode_image(b"not an image", 96).is_none());
    }
}
