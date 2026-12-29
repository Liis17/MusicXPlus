use gpui::RenderImage;
use image::{Frame, Rgba, RgbaImage};
use std::sync::Arc;

pub fn image(content: &str) -> Option<Arc<RenderImage>> {
    let code =
        qrcode::QrCode::with_error_correction_level(content.as_bytes(), qrcode::EcLevel::H).ok()?;
    let luma = code
        .render::<image::Luma<u8>>()
        .module_dimensions(8, 8)
        .build();
    let (width, height) = luma.dimensions();
    let rgba = RgbaImage::from_fn(width, height, |x, y| {
        let value = luma.get_pixel(x, y)[0];
        Rgba([value, value, value, 255])
    });
    Some(Arc::new(RenderImage::new([Frame::new(rgba)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_square_qr_image() {
        let image = image("https://qr.vk.ru/ca?q=test").unwrap();
        let bytes = image.as_bytes(0).unwrap();
        assert!(bytes.len() > 8 * 8 * 4);
        assert_eq!(bytes.len() % 4, 0);
    }
}
