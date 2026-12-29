use gpui::RenderImage;
use image::{Frame, ImageReader, Limits, imageops::FilterType};
use reqwest::{
    Url,
    blocking::{Client, Request},
    redirect::Policy,
};
use serde::Deserialize;
use std::{
    io::{Cursor, Read},
    sync::Arc,
    time::Duration,
};

pub struct Library {
    pub user_id: u64,
    pub name: String,
    pub avatar: Option<Arc<RenderImage>>,
    pub total: Option<u64>,
    pub tracks: Result<Arc<[Track]>, Error>,
}

#[derive(Deserialize)]
pub struct Album {
    pub title: Option<String>,
    pub id: Option<i64>,
    pub owner_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct Track {
    pub id: Option<i64>,
    pub owner_id: Option<i64>,
    pub duration: Option<u32>,
    pub album: Option<Album>,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Error {
    InvalidToken,
    Vk(u64),
    Http(u16),
    InvalidResponse,
    Timeout,
    Unavailable,
}

#[derive(Deserialize)]
struct Profile {
    id: u64,
    first_name: String,
    last_name: String,
    counters: Option<Counters>,
    photo_200: Option<String>,
    photo_max_orig: Option<String>,
    photo_100: Option<String>,
}

#[derive(Deserialize)]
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
    let [profile]: [Profile; 1] = profiles.try_into().map_err(|_| Error::InvalidToken)?;
    if profile.id == 0 {
        return Err(Error::InvalidToken);
    }
    Ok(profile)
}

pub fn prepare(
    token: &str,
    user_id: Option<u64>,
    device_id: Option<&str>,
    lang: &str,
) -> Result<Library, Error> {
    let client = Client::builder()
        .user_agent(concat!("MusicX+/", env!("CARGO_PKG_VERSION"), " (Windows)"))
        .timeout(Duration::from_secs(12))
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map_err(|_| Error::Unavailable)?;
    let call = |method| request(&client, token, device_id, lang, method);
    let profile = parse_profile(call(Method::Profile(user_id))?)?;
    std::thread::scope(|scope| {
        let photo = scope.spawn(|| profile.photos().find_map(|url| avatar(&client, url)));
        let (total, tracks) = collection(&profile, call);
        if matches!(tracks, Err(Error::InvalidToken)) {
            return Err(Error::InvalidToken);
        }
        Ok(Library {
            user_id: profile.id,
            name: format!("{} {}", profile.first_name, profile.last_name)
                .trim()
                .to_owned(),
            avatar: photo.join().ok().flatten(),
            total,
            tracks,
        })
    })
}

enum Method {
    Profile(Option<u64>),
    Tracks(u64),
}

fn collection(
    profile: &Profile,
    call: impl Fn(Method) -> Result<serde_json::Value, Error>,
) -> (Option<u64>, Result<Arc<[Track]>, Error>) {
    let mut total = profile.counters.as_ref().and_then(|c| c.audios);
    if total == Some(0) {
        return (total, Ok(Arc::from([])));
    }
    let tracks = call(Method::Tracks(profile.id)).and_then(|body| {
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

fn build_request(
    client: &Client,
    token: &str,
    device_id: Option<&str>,
    lang: &str,
    method: Method,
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
        Method::Tracks(owner) => {
            params.push(("owner_id", owner.to_string()));
            params.extend([("offset", "0".to_owned()), ("count", "250".to_owned())]);
            "https://api.vk.ru/method/audio.get"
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
    method: Method,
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
    serde_json::from_reader(result.take(4 * 1024 * 1024)).map_err(|_| Error::InvalidResponse)
}

fn response(mut body: serde_json::Value) -> Result<serde_json::Value, Error> {
    if let Some(error) = body.get("error") {
        return Err(match error["error_code"].as_u64() {
            Some(5 | 1114 | 1117) => Error::InvalidToken,
            Some(code) => Error::Vk(code),
            None => Error::InvalidResponse,
        });
    }
    body.get_mut("response")
        .map(serde_json::Value::take)
        .ok_or(Error::InvalidResponse)
}

fn avatar(client: &Client, address: &str) -> Option<Arc<RenderImage>> {
    let url = Url::parse(address).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || ![
            "vk.com",
            "vk.ru",
            "userapi.com",
            "vkuserphoto.ru",
            "vk-cdn.net",
        ]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    {
        return None;
    }
    // Fetch the public image separately. Never attach the session token to a CDN request.
    let response = client.get(url).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    response
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    decode_avatar(&bytes)
}

fn decode_avatar(bytes: &[u8]) -> Option<Arc<RenderImage>> {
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
        .resize_exact(160, 160, FilterType::Triangle)
        .into_rgba8();
    // GPUI stores image frames in BGRA order.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

fn parse_tracks(body: serde_json::Value) -> Result<Arc<[Track]>, Error> {
    let items = response(body)?
        .get_mut("items")
        .ok_or(Error::InvalidResponse)?
        .take();
    serde_json::from_value::<Vec<Track>>(items)
        .map(Arc::from)
        .map_err(|_| Error::InvalidResponse)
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
        let (total, tracks) = collection(&profile_with_count(Some(1256)), |method| match method {
            Method::Tracks(42) => Ok(json!({"error":{"error_code":8}})),
            _ => panic!("wrong method or owner"),
        });
        assert_eq!(total, Some(1256));
        assert_eq!(tracks.err(), Some(Error::Vk(8)));
    }

    #[test]
    fn a_single_item_does_not_imply_a_total_of_one() {
        let (total, tracks) = collection(&profile_with_count(None), |method| match method {
            Method::Tracks(42) => Ok(json!({"response":{"items":[{"artist":"A","title":"B"}]}})),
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
            Method::Tracks(42) => Ok(serde_json::from_reader(body.as_bytes()).unwrap()),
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
            Method::Tracks(_) => Ok(json!({"response":{"items":[]}})),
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
    fn token_is_only_in_the_form_body_for_vk_methods() {
        let client = Client::new();
        let token = "synthetic-token+value=";
        for (method, path, params) in [
            (
                Method::Profile(Some(42)),
                "users.get",
                "user_ids=42&fields=photo_200%2Cphoto_max_orig%2Cphoto_100%2Ccounters",
            ),
            (
                Method::Tracks(42),
                "audio.get",
                "owner_id=42&offset=0&count=250",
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
    fn profile_requires_one_user_and_rejects_expired_sessions() {
        let profile =
            parse_profile(json!({"response":[{"id":1,"first_name":"A","last_name":"B"}]})).unwrap();
        assert_eq!(profile.first_name, "A");
        assert!(profile.photo_200.is_none());
        assert_eq!(
            parse_profile(json!({"response":[]})).err(),
            Some(Error::InvalidToken)
        );
        for code in [5, 1114, 1117] {
            let body = json!({"error":{"error_code":code}});
            assert_eq!(parse_profile(body.clone()).err(), Some(Error::InvalidToken));
            assert_eq!(parse_tracks(body).err(), Some(Error::InvalidToken));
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
    fn avatar_is_bgra_and_invalid_images_fall_back() {
        let photo = image::RgbaImage::from_pixel(2, 2, image::Rgba([30, 60, 90, 255]));
        let mut png = Cursor::new(Vec::new());
        photo.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let decoded = decode_avatar(png.get_ref()).unwrap();
        assert_eq!(&decoded.as_bytes(0).unwrap()[..4], &[90, 60, 30, 255]);
        assert!(decode_avatar(b"not an image").is_none());
    }
}
