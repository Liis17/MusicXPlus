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
    pub name: String,
    pub avatar: Option<Arc<RenderImage>>,
    pub tracks: Result<Arc<[Track]>, Error>,
}

#[derive(Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Error {
    InvalidToken,
    Restricted,
    Unsupported,
    Timeout,
    Unavailable,
}

pub struct Token(String);

#[derive(Debug, PartialEq)]
pub enum PasteError {
    Invalid,
    TooShort,
}

impl Token {
    pub fn parse(value: &str) -> Result<Self, PasteError> {
        let value = value.trim();
        if value.is_empty() || value.len() > 8192 {
            return Err(PasteError::Invalid);
        }
        // Only join wrapped VK tokens, never arbitrary words or a second token.
        let value = if value.starts_with("vk1.a.") {
            let joined: String = value.lines().map(str::trim).collect();
            if joined.matches("vk1.a.").count() != 1 {
                return Err(PasteError::Invalid);
            }
            joined
        } else {
            value.to_owned()
        };
        // Accept just the token, never a redirect URL, cookie or authorization header.
        let data = value.trim_end_matches('=');
        if data.is_empty()
            || !data
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
        {
            return Err(PasteError::Invalid);
        }
        if data.len() < 20 {
            return Err(PasteError::TooShort);
        }
        Ok(Self(value))
    }
}

#[derive(Deserialize)]
struct Profile {
    id: u64,
    first_name: String,
    last_name: String,
    photo_200: Option<String>,
}

fn parse_profile(body: serde_json::Value) -> Result<Profile, Error> {
    let profiles: Vec<Profile> =
        serde_json::from_value(response(body)?).map_err(|_| Error::Unavailable)?;
    let [profile]: [Profile; 1] = profiles.try_into().map_err(|_| Error::InvalidToken)?;
    if profile.id == 0 {
        return Err(Error::InvalidToken);
    }
    Ok(profile)
}

pub fn prepare(token: &Token) -> Result<Library, Error> {
    let client = Client::builder()
        .timeout(Duration::from_secs(12))
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map_err(|_| Error::Unavailable)?;
    let profile = parse_profile(request(&client, token, Method::Profile)?)?;
    std::thread::scope(|scope| {
        let photo = scope.spawn(|| avatar(&client, profile.photo_200.as_deref()?));
        let tracks = request(&client, token, Method::Tracks).and_then(parse_tracks);
        if matches!(tracks, Err(Error::InvalidToken)) {
            return Err(Error::InvalidToken);
        }
        Ok(Library {
            name: format!("{} {}", profile.first_name, profile.last_name)
                .trim()
                .to_owned(),
            avatar: photo.join().ok().flatten(),
            tracks,
        })
    })
}

enum Method {
    Profile,
    Tracks,
}

fn build_request(client: &Client, token: &Token, method: Method) -> Result<Request, Error> {
    let mut params = vec![("access_token", token.0.as_str()), ("v", "5.268")];
    let url = match method {
        Method::Profile => {
            params.push(("fields", "photo_200"));
            "https://api.vk.ru/method/users.get"
        }
        Method::Tracks => {
            params.extend([("offset", "0"), ("count", "100")]);
            "https://api.vk.ru/method/audio.get"
        }
    };
    client
        .post(url)
        .form(&params)
        .build()
        .map_err(|_| Error::Unavailable)
}

fn request(client: &Client, token: &Token, method: Method) -> Result<serde_json::Value, Error> {
    let result = client
        .execute(build_request(client, token, method)?)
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
    if result.status() == reqwest::StatusCode::FORBIDDEN {
        return Err(Error::Restricted);
    }
    if !result.status().is_success() {
        return Err(Error::Unavailable);
    }
    serde_json::from_reader(result.take(4 * 1024 * 1024)).map_err(|_| Error::Unavailable)
}

fn response(mut body: serde_json::Value) -> Result<serde_json::Value, Error> {
    if let Some(error) = body.get("error") {
        return Err(match error["error_code"].as_u64() {
            Some(5 | 1114 | 1117) => Error::InvalidToken,
            Some(3) => Error::Unsupported,
            Some(7 | 15 | 201) => Error::Restricted,
            _ => Error::Unavailable,
        });
    }
    body.get_mut("response")
        .map(serde_json::Value::take)
        .ok_or(Error::Unavailable)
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
        .ok_or(Error::Unavailable)?
        .take();
    serde_json::from_value::<Vec<Track>>(items)
        .map(Arc::from)
        .map_err(|_| Error::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paste_only_accepts_a_single_token() {
        assert_eq!(
            Token::parse("  vk1.a.demo-1234\r\n  5678_9ABC\r\n")
                .unwrap()
                .0,
            "vk1.a.demo-12345678_9ABC"
        );
        for value in [
            "",
            "   ",
            "a\nb",
            "Bearer abc",
            "Bearer vk1.a.demo-12345678_9ABC",
            "vk1.a.demo-12345678_9ABC\nvk1.a.demo-12345678_9ABC",
            "vk1.a.demo-12345678_9ABC some extra words",
            "some random text that is not a token",
            "access_token=abc",
            "cookie=abc",
            "https://example.org/#access_token=abc",
            "a&b",
        ] {
            assert!(Token::parse(value).is_err());
        }
    }

    #[test]
    fn short_or_truncated_tokens_are_rejected_before_sign_in() {
        assert_eq!(
            Token::parse("vk1.a.short").err(),
            Some(PasteError::TooShort)
        );
        assert_eq!(
            Token::parse("1234567890123456789").err(),
            Some(PasteError::TooShort)
        );
        assert!(Token::parse("12345678901234567890").is_ok());
    }

    #[test]
    fn token_is_only_in_the_form_body_for_vk_methods() {
        let client = Client::new();
        let token = Token::parse("synthetic-token+value=").unwrap();
        for (method, path, params) in [
            (Method::Profile, "users.get", "fields=photo_200"),
            (Method::Tracks, "audio.get", "offset=0&count=100"),
        ] {
            let req = build_request(&client, &token, method).unwrap();
            assert_eq!(req.method(), reqwest::Method::POST);
            assert_eq!(
                req.url().as_str(),
                format!("https://api.vk.ru/method/{path}")
            );
            assert!(!req.headers().contains_key("authorization"));
            let body = req.body().unwrap().as_bytes().unwrap();
            assert_eq!(
                body,
                format!("access_token=synthetic-token%2Bvalue%3D&v=5.268&{params}").as_bytes()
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
            Some(Error::Unsupported)
        );
        assert_eq!(
            parse_tracks(json!({"error":{"error_code":15}})).err(),
            Some(Error::Restricted)
        );
        assert_eq!(
            parse_tracks(json!({"response":{}})).err(),
            Some(Error::Unavailable)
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
