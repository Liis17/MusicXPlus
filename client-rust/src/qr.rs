use gpui::{ClipboardEntry, ClipboardItem};
use image::{ImageReader, Limits};
use std::io::Cursor;

#[derive(Debug, PartialEq)]
pub enum Status {
    Ready,
    Checking,
    NoImage,
    Invalid,
    NotFound,
    Found,
}

pub fn check(item: Option<ClipboardItem>) -> Status {
    let Some(image) = item.and_then(|item| {
        item.into_entries().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image),
            _ => None,
        })
    }) else {
        return Status::NoImage;
    };
    if image.bytes.len() > 64 * 1024 * 1024 {
        return Status::Invalid;
    }
    let Ok(mut reader) = ImageReader::new(Cursor::new(image.bytes)).with_guessed_format() else {
        return Status::Invalid;
    };
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let Ok(image) = reader.decode() else {
        return Status::Invalid;
    };
    let gray = if image.width().max(image.height()) > 2048 {
        image.thumbnail(2048, 2048).into_luma8()
    } else {
        image.into_luma8()
    };
    // Only locate the grid. The payload is never decoded or passed to VK ID.
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    if prepared.detect_grids().is_empty() {
        Status::NotFound
    } else {
        Status::Found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, ImageFormat, Luma};

    fn screenshot(image: &GrayImage, format: ImageFormat) -> ClipboardItem {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, format).unwrap();
        let format = if format == ImageFormat::Bmp {
            gpui::ImageFormat::Bmp
        } else {
            gpui::ImageFormat::Png
        };
        ClipboardItem::new_image(&gpui::Image::from_bytes(format, bytes.into_inner()))
    }

    #[test]
    fn finds_qr_in_windows_screenshot_formats() {
        let tile = qrcode::QrCode::new(b"MusicX+ offline test")
            .unwrap()
            .render::<Luma<u8>>()
            .min_dimensions(240, 240)
            .build();
        let mut screen = GrayImage::from_pixel(1280, 720, Luma([32]));
        image::imageops::overlay(&mut screen, &tile, 500, 180);
        for format in [ImageFormat::Png, ImageFormat::Bmp] {
            assert_eq!(check(Some(screenshot(&screen, format))), Status::Found);
        }
    }

    #[test]
    fn separates_empty_clipboard_unreadable_and_missing_qr() {
        assert_eq!(check(None), Status::NoImage);
        assert_eq!(
            check(Some(ClipboardItem::new_string("text".into()))),
            Status::NoImage
        );
        assert_eq!(
            check(Some(ClipboardItem::new_image(&gpui::Image::empty()))),
            Status::Invalid
        );
        let blank = GrayImage::from_pixel(320, 240, Luma([255]));
        assert_eq!(
            check(Some(screenshot(&blank, ImageFormat::Png))),
            Status::NotFound
        );
    }
}
