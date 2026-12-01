//! EXIF e helpers de perfil de cor ICC (leitura segura e conversão ICC -> sRGB via moxcms).

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use exif::{Reader, Tag};
use moxcms::{ColorProfile, DataColorSpace, Layout, ProfileText, TransformOptions};

fn profile_description(profile: &ColorProfile) -> Option<String> {
    let raw = match profile.description.as_ref()? {
        ProfileText::PlainString(text) => text.clone(),
        ProfileText::Localizable(entries) => entries.first()?.value.clone(),
        ProfileText::Description(desc) => {
            if !desc.unicode_string.trim().is_empty() {
                desc.unicode_string.clone()
            } else {
                desc.ascii_string.clone()
            }
        }
    };
    let clean = raw.trim().to_owned();
    if clean.is_empty() { None } else { Some(clean) }
}

fn is_standard_srgb_profile(profile: &ColorProfile, desc: Option<&str>) -> bool {
    let Some(name) = desc else {
        return false;
    };
    if !name.to_ascii_lowercase().starts_with("srgb") {
        return false;
    }
    let srgb = ColorProfile::new_srgb();
    (profile.red_colorant.x - srgb.red_colorant.x).abs() < 0.002
        && (profile.green_colorant.y - srgb.green_colorant.y).abs() < 0.002
        && (profile.blue_colorant.z - srgb.blue_colorant.z).abs() < 0.002
}

/// Converte pixels de uma imagem RGB/RGBA com perfil ICC embutido para o espaço sRGB de exibição,
/// preservando o canal alfa original. Retorna uma descrição legível do perfil quando reconhecido.
pub fn apply_icc_to_dynamic_image(
    image: &mut image::DynamicImage,
    icc_bytes: &[u8],
) -> Option<String> {
    if icc_bytes.is_empty() {
        return None;
    }
    let src_profile = ColorProfile::new_from_slice(icc_bytes).ok()?;
    if src_profile.color_space != DataColorSpace::Rgb {
        return None;
    }
    let desc = profile_description(&src_profile);
    let label = desc.as_deref().unwrap_or("RGB ICC");
    if is_standard_srgb_profile(&src_profile, desc.as_deref()) {
        return Some(format!("perfil ICC {label} ({} bytes); sRGB nativo", icc_bytes.len()));
    }

    let srgb = ColorProfile::new_srgb();
    let transform = src_profile
        .create_transform_8bit(Layout::Rgba, &srgb, Layout::Rgba, TransformOptions::default())
        .ok()?;

    let mut rgba_img = image.to_rgba8();
    let src_bytes = rgba_img.as_raw().to_vec();
    transform.transform(&src_bytes, rgba_img.as_mut()).ok()?;
    // Preserva exatamente os valores originais de transparência (alfa).
    let (dst_chunks, _) = rgba_img.as_mut().as_chunks_mut::<4>();
    let (src_chunks, _) = src_bytes.as_chunks::<4>();
    for (dst_px, src_px) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
        dst_px[3] = src_px[3];
    }
    *image = image::DynamicImage::ImageRgba8(rgba_img);
    Some(format!(
        "perfil ICC {label} ({} bytes) aplicado para sRGB",
        icc_bytes.len()
    ))
}

pub fn jpeg_is_cmyk(head: &[u8]) -> bool {
    let mut index = 0;
    while index + 1 < head.len() {
        if head[index] != 0xFF {
            index += 1;
            continue;
        }
        let marker = head[index + 1];
        if matches!(marker, 0xC0..=0xC2) {
            return head.get(index + 9).copied() == Some(4);
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            index += 2;
            continue;
        }
        if index + 4 > head.len() {
            break;
        }
        let len = u16::from_be_bytes([head[index + 2], head[index + 3]]) as usize;
        if len < 2 {
            break;
        }
        index += 2 + len;
    }
    false
}

pub fn icc_note(data: &[u8]) -> Option<String> {
    let pos = data.windows(4).position(|window| window == b"acsp")?;
    if pos >= 36 {
        let size = u32::from_be_bytes(data[pos - 36..pos - 32].try_into().ok()?);
        if (128..20_000_000).contains(&size) {
            return Some(format!("perfil ICC presente ({size} bytes); não aplicado"));
        }
    }
    Some(format!(
        "perfil ICC presente (assinatura acsp no byte {pos}); não aplicado"
    ))
}

pub fn read_icc_file(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; 8 * 1024 * 1024];
    let read = file.read(&mut buf).ok()?;
    icc_note(&buf[..read])
}

pub fn read_exif(path: &Path) -> Vec<(String, String)> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let Ok(meta) = file.metadata() else {
        return Vec::new();
    };
    if meta.len() > 48 * 1024 * 1024 {
        return vec![(
            "EXIF".to_owned(),
            "não lido: arquivo acima de 48 MB".to_owned(),
        )];
    }
    let mut reader = BufReader::new(file);
    let Ok(exif) = Reader::new().read_from_container(&mut reader) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for field in exif.fields() {
        if field.tag == Tag::MakerNote {
            continue;
        }
        let mut value = field.display_value().to_string();
        if value.len() > 160 {
            value.truncate(160);
            value.push('…');
        }
        rows.push((field.tag.to_string(), value));
        if rows.len() == 40 {
            break;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_icc_transforms_display_p3_to_srgb_and_preserves_alpha() {
        let p3_icc = ColorProfile::new_display_p3()
            .encode()
            .expect("encode Display P3 profile");
        let rgba = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 210, 60, 123]));
        let mut img = image::DynamicImage::ImageRgba8(rgba);

        let note = apply_icc_to_dynamic_image(&mut img, &p3_icc)
            .expect("Display P3 profile should produce ICC note");
        assert!(note.contains("aplicado para sRGB"), "unexpected note: {note}");

        let out = img.to_rgba8();
        let px = out.get_pixel(0, 0).0;
        assert_eq!(px[3], 123, "alpha channel must remain identical");
        // Display P3 green/teal maps into wider sRGB gamut values distinct from original raw [0, 210, 60]
        assert_ne!(px[1], 0);
        assert!(
            px[0] != 0 || px[1] != 210 || px[2] != 60,
            "Display P3 pixel should be color-managed into sRGB, got {px:?}"
        );
    }

    #[test]
    fn apply_icc_recognizes_srgb_and_ignores_invalid_profiles() {
        let srgb_icc = ColorProfile::new_srgb()
            .encode()
            .expect("encode sRGB profile");
        let rgba = image::RgbaImage::from_pixel(1, 1, image::Rgba([42, 128, 200, 255]));
        let mut img = image::DynamicImage::ImageRgba8(rgba);
        let note = apply_icc_to_dynamic_image(&mut img, &srgb_icc)
            .expect("sRGB profile should produce ICC note");
        assert!(note.contains("sRGB nativo"), "unexpected note: {note}");
        assert_eq!(img.to_rgba8().get_pixel(0, 0).0, [42, 128, 200, 255]);

        assert!(apply_icc_to_dynamic_image(&mut img, &[]).is_none());
        assert!(apply_icc_to_dynamic_image(&mut img, b"not-an-icc").is_none());
    }
}
