use crate::auth::Session;
use gpui::RenderImage;
use image::{Frame, ImageReader, Limits, imageops::FilterType};
use reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;
use std::{
    io::{Cursor, Read},
    sync::Arc,
    time::Duration,
};
use url::Url;

pub struct Library {
    pub avatar: Option<Arc<RenderImage>>,
    pub tracks: Result<Arc<[Track]>, TrackError>,
}

#[derive(Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
}

#[derive(Debug, PartialEq)]
pub enum TrackError {
    Unsupported,
    Restricted,
    Unavailable,
}

pub fn prepare(session: &Session) -> Library {
    let Ok(client) = Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(Policy::none())
        .build()
    else {
        return Library {
            avatar: None,
            tracks: Err(TrackError::Unavailable),
        };
    };
    std::thread::scope(|scope| {
        let photo = scope.spawn(|| avatar(&client, session.avatar_url.as_deref()?));
        let tracks = tracks(&client, &session.access_token);
        Library {
            avatar: photo.join().ok().flatten(),
            tracks,
        }
    })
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

fn tracks(client: &Client, token: &str) -> Result<Arc<[Track]>, TrackError> {
    let response = client
        .post("https://api.vk.ru/method/audio.get")
        .form(&[("access_token", token), ("v", "5.268"), ("count", "100")])
        .send()
        .map_err(|_| TrackError::Unavailable)?;
    let body = serde_json::from_reader(response.take(4 * 1024 * 1024))
        .map_err(|_| TrackError::Unavailable)?;
    parse_tracks(body)
}

fn parse_tracks(mut body: serde_json::Value) -> Result<Arc<[Track]>, TrackError> {
    if let Some(error) = body.get("error") {
        return Err(match error["error_code"].as_u64() {
            Some(3) => TrackError::Unsupported,
            Some(7 | 15 | 201) => TrackError::Restricted,
            _ => TrackError::Unavailable,
        });
    }
    let items = body
        .pointer_mut("/response/items")
        .ok_or(TrackError::Unavailable)?
        .take();
    serde_json::from_value::<Vec<Track>>(items)
        .map(Arc::from)
        .map_err(|_| TrackError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
            Some(TrackError::Unsupported)
        );
        assert_eq!(
            parse_tracks(json!({"error":{"error_code":15}})).err(),
            Some(TrackError::Restricted)
        );
        assert_eq!(
            parse_tracks(json!({"response":{}})).err(),
            Some(TrackError::Unavailable)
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
