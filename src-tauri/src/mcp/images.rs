use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, ImageReader, Limits};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::io::Cursor;

// Only bytes are accepted. A tool call cannot make the desktop app open a path or URL.
pub(super) fn save(db: &Connection, args: &Value) -> Result<Value, String> {
    let kind = args["kind"].as_str().ok_or("IMAGE_KIND_REQUIRED")?;
    let (owner, w, h) =
        match kind {
            "cover" => ("", 800, 1200),
            "avatar" => {
                let id = args["characterId"]
                    .as_str()
                    .ok_or("CHARACTER_ID_REQUIRED")?;
                let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM characters WHERE character_id=?1 AND retired=0)",
                [id], |r| r.get(0)).map_err(|e|e.to_string())?;
                if !exists {
                    return Err("CHARACTER_NOT_FOUND".into());
                }
                (id, 320, 320)
            }
            _ => return Err("INVALID_IMAGE_KIND".into()),
        };
    let input = args["base64"].as_str().ok_or("IMAGE_REQUIRED")?;
    if input.len() > 5_592_408 {
        return Err("IMAGE_TOO_LARGE".into());
    }
    let bytes = STANDARD.decode(input).map_err(|_| "INVALID_BASE64")?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("IMAGE_TOO_LARGE".into());
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "INVALID_IMAGE")?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| "INVALID_OR_OVERSIZED_IMAGE")?;
    // Crop before resampling so a panoramic input never expands to a giant intermediate image.
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 || iw * ih > 20_000_000 {
        return Err("IMAGE_DIMENSIONS_INVALID".into());
    }
    let cw = iw.min(ih * w / h).max(1);
    let ch = ih.min(iw * h / w).max(1);
    let mut pixels = img
        .crop_imm((iw - cw) / 2, (ih - ch) / 2, cw, ch)
        .resize_exact(w, h, FilterType::Triangle)
        .to_rgba8();
    for pixel in pixels.pixels_mut() {
        let a = pixel[3] as u16;
        for v in &mut pixel.0[..3] {
            *v = (((*v as u16) * a + 255 * (255 - a)) / 255) as u8;
        }
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 86)
        .encode_image(&image::DynamicImage::ImageRgba8(pixels).to_rgb8())
        .map_err(|_| "IMAGE_ENCODING_FAILED")?;
    let rev:i64=db.query_row("INSERT INTO book_images(kind,owner_id,jpeg,revision) VALUES(?1,?2,?3,1)
        ON CONFLICT(kind,owner_id) DO UPDATE SET jpeg=excluded.jpeg,revision=revision+1 RETURNING revision",
        params![kind,owner,jpeg],|r|r.get(0)).map_err(|e|e.to_string())?;
    Ok(
        json!({"kind":kind,"characterId":owner,"width":w,"height":h,"mime":"image/jpeg","revision":rev}),
    )
}
