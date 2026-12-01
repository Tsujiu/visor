//! Operações de transformação de imagens (rotações e ajustes em buffers de pixel).

pub fn rotate_pixels(
    pixels: &[u8],
    width: u32,
    height: u32,
    clockwise: bool,
) -> (Vec<u8>, u32, u32) {
    let Some(buffer) =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels.to_vec())
    else {
        return (pixels.to_vec(), width, height);
    };
    let rotated = if clockwise {
        image::imageops::rotate90(&buffer)
    } else {
        image::imageops::rotate270(&buffer)
    };
    let (width, height) = rotated.dimensions();
    (rotated.into_raw(), width, height)
}

/// Espelha horizontal ou verticalmente um buffer RGBA8 sem alterar dimensões.
pub fn flip_pixels(pixels: &[u8], width: u32, height: u32, horizontal: bool) -> Vec<u8> {
    let Some(buffer) =
        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, pixels.to_vec())
    else {
        return pixels.to_vec();
    };
    let flipped = if horizontal {
        image::imageops::flip_horizontal(&buffer)
    } else {
        image::imageops::flip_vertical(&buffer)
    };
    flipped.into_raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rotate_and_flip_pixels() {
        // 2x2 RGBA:
        // [R, G]
        // [B, W]
        let src = vec![
            255, 0, 0, 255, 0, 255, 0, 255,
            0, 0, 255, 255, 255, 255, 255, 255,
        ];

        let h_flip = flip_pixels(&src, 2, 2, true);
        assert_eq!(
            h_flip,
            vec![
                0, 255, 0, 255, 255, 0, 0, 255,
                255, 255, 255, 255, 0, 0, 255, 255,
            ]
        );

        let v_flip = flip_pixels(&src, 2, 2, false);
        assert_eq!(
            v_flip,
            vec![
                0, 0, 255, 255, 255, 255, 255, 255,
                255, 0, 0, 255, 0, 255, 0, 255,
            ]
        );

        let (rot, rw, rh) = rotate_pixels(&src, 2, 2, true);
        assert_eq!((rw, rh), (2, 2));
        assert_eq!(&rot[0..4], &[0, 0, 255, 255]); // B sobe para canto superior esquerdo
    }
}
