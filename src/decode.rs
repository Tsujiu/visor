//! Abre um arquivo: valida tamanho, identifica pelo conteúdo e escolhe o codec.

use std::fs::File;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use crate::catalog::{self, find_id};
use crate::meta::{self, jpeg_is_cmyk};
use crate::model::{
    Built, Decoded, Frame, ImageInfo, MAX_FILE, MAX_SIDE, Master, Support, check_dims, downscale,
    has_alpha,
};
use crate::sniff::{self, Kind};

pub fn open_image(path: &Path) -> Result<Decoded, String> {
    let opened = catch_unwind(AssertUnwindSafe(|| open_inner(path)));
    match opened {
        Ok(result) => result,
        Err(_) => Err("arquivo corrompido ou malformado; a leitura foi interrompida".to_owned()),
    }
}

pub fn thumbnail(path: &Path, max_side: u32) -> Result<Frame, String> {
    let decoded = open_image(path)?;
    let frame = decoded
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| "imagem vazia".to_owned())?;
    Ok(downscale(frame, max_side.max(1)).0)
}

fn open_inner(path: &Path) -> Result<Decoded, String> {
    let (master, exif) = load_master(path)?;
    present(master, exif)
}

pub(crate) fn open_master(path: &Path) -> Result<Master, String> {
    Ok(load_master(path)?.0)
}

fn load_master(path: &Path) -> Result<(Master, Vec<(String, String)>), String> {
    let meta = std::fs::metadata(path).map_err(|_| "arquivo não encontrado".to_owned())?;
    if !meta.is_file() {
        return Err("isso não é um arquivo".to_owned());
    }
    if meta.len() > MAX_FILE {
        return Err("arquivo acima de 512 MB".to_owned());
    }
    if meta.len() == 0 {
        return Err("arquivo vazio".to_owned());
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    let (head, tail) = read_edges(path, meta.len())?;
    let kind = sniff::sniff(&head, &tail, ext.as_deref());
    let mut master = decode_kind(path, &head, kind)?;
    if jpeg_is_cmyk(&head) {
        notes_mut(&mut master).push(
            "JPEG CMYK detectado no marcador SOF; os pixels exibidos estão em RGB".to_owned(),
        );
    }
    if !notes_mut(&mut master)
        .iter()
        .any(|note| note.contains("ICC"))
        && let Some(icc) = meta::read_icc_file(path)
    {
        notes_mut(&mut master).push(icc);
    }
    Ok((master, meta::read_exif(path)))
}

fn decode_kind(path: &Path, head: &[u8], kind: Kind) -> Result<Master, String> {
    let decoded = match kind {
        Kind::Png | Kind::Jpeg | Kind::Gif | Kind::Bmp | Kind::Tiff | Kind::Webp | Kind::Ico
        | Kind::Tga | Kind::Qoi | Kind::Pnm | Kind::Hdr | Kind::Exr => {
            crate::raster::decode_path(path, kind)
        }
        Kind::Svg => read_capped(path)
            .and_then(|bytes| crate::svg::decode_svg(&bytes))
            .map(Master::Frames),
        Kind::Jxl => crate::jxl::decode_jxl(path),
        Kind::Dds => read_capped(path)
            .and_then(|bytes| crate::dds::decode_dds(&bytes))
            .map(Master::Frames),
        Kind::Ktx => read_capped(path)
            .and_then(|bytes| crate::ktx::decode_ktx1(&bytes))
            .map(Master::Frames),
        Kind::Ktx2 => read_capped(path)
            .and_then(|bytes| crate::ktx::decode_ktx2(&bytes))
            .map(Master::Frames),
        Kind::Pcx => read_capped(path)
            .and_then(|bytes| crate::simple::decode_pcx(&bytes))
            .map(Master::Frames),
        Kind::Wbmp => read_capped(path)
            .and_then(|bytes| crate::simple::decode_wbmp(&bytes))
            .map(Master::Frames),
        Kind::Ras => read_capped(path)
            .and_then(|bytes| crate::simple::decode_ras(&bytes))
            .map(Master::Frames),
        Kind::Sgi => read_capped(path)
            .and_then(|bytes| crate::simple::decode_sgi(&bytes))
            .map(Master::Frames),
        Kind::Wal => read_capped(path)
            .and_then(|bytes| crate::simple::decode_wal(&bytes))
            .map(Master::Frames),
        Kind::Dib => read_capped(path)
            .and_then(|bytes| crate::simple::decode_dib(&bytes))
            .map(Master::Frames),
        Kind::Cur => read_capped(path)
            .and_then(|bytes| crate::simple::decode_cur(&bytes))
            .map(Master::Frames),
        Kind::Ani => read_capped(path)
            .and_then(|bytes| crate::ani::decode_ani_bytes(&bytes)),
        Kind::Emf => read_capped(path)
            .and_then(|bytes| crate::emf::decode_emf(&bytes))
            .map(Master::Frames),
        Kind::Psd => read_capped(path)
            .and_then(|bytes| crate::psd::decode_psd(&bytes)),
        Kind::Jp2 => read_capped(path)
            .and_then(|bytes| crate::jp2::decode_jp2_bytes(&bytes)),
        Kind::Xcf => read_capped(path)
            .and_then(|bytes| crate::xcf::decode_xcf_bytes(&bytes)),
        Kind::Ora => read_capped(path)
            .and_then(|bytes| crate::ora::decode_ora_bytes(&bytes)),
        Kind::Farbfeld => read_capped(path)
            .and_then(|bytes| crate::farbfeld::decode_farbfeld_bytes(&bytes)),
        Kind::Xbm => read_capped(path)
            .and_then(|bytes| crate::xbm::decode_xbm_bytes(&bytes)),
        Kind::Avif => read_capped(path)
            .and_then(|bytes| crate::avif::decode_avif_bytes(&bytes))
            .map(Master::Frames),
        Kind::Heif => crate::heif::decode_heif(path).map(Master::Frames),
        Kind::Wmf => read_capped(path)
            .and_then(|bytes| crate::emf::decode_wmf(&bytes))
            .map(Master::Frames),
        Kind::Mng => read_capped(path)
            .and_then(|bytes| crate::mng::decode_mng_bytes(&bytes))
            .map(Master::Frames),
        Kind::Lottie | Kind::Tgs => read_capped(path)
            .and_then(|bytes| crate::lottie::decode_lottie_bytes(&bytes))
            .map(Master::Frames),
        Kind::Dxf => read_capped(path)
            .and_then(|bytes| crate::dxf::decode_dxf_bytes(&bytes))
            .map(Master::Frames),
        Kind::Cr3 => read_capped(path)
            .and_then(|bytes| crate::cr3::decode_cr3_bytes(&bytes))
            .map(Master::Frames),
        Kind::Astc => read_capped(path)
            .and_then(|bytes| crate::astc::decode_astc_bytes(&bytes))
            .map(Master::Frames),
        Kind::Basis => read_capped(path)
            .and_then(|bytes| crate::basis::decode_basis_bytes(&bytes))
            .map(Master::Frames),
        Kind::Pvr => read_capped(path)
            .and_then(|bytes| crate::pvr::decode_pvr_bytes(&bytes))
            .map(Master::Frames),
        Kind::Atf => read_capped(path)
            .and_then(|bytes| crate::atf::decode_atf_bytes(&bytes))
            .map(Master::Frames),
        Kind::Vtf => read_capped(path)
            .and_then(|bytes| crate::vtf::decode_vtf_bytes(&bytes))
            .map(Master::Frames),
        Kind::Blp => read_capped(path)
            .and_then(|bytes| crate::blp::decode_blp_bytes(&bytes))
            .map(Master::Frames),
        Kind::Spr => read_capped(path)
            .and_then(|bytes| crate::spr::decode_spr_bytes(&bytes))
            .map(Master::Frames),
        Kind::Txd => read_capped(path)
            .and_then(|bytes| crate::txd::decode_txd_bytes(&bytes))
            .map(Master::Frames),
        Kind::Tex => read_capped(path)
            .and_then(|bytes| crate::ktex::decode_ktex_bytes(&bytes))
            .map(Master::Frames),
        Kind::Cdr => read_capped(path).and_then(|bytes| crate::cdr::decode_cdr_bytes(&bytes)),
        Kind::Raw => crate::rawimg::decode_raw(path).or_else(|err| {
            if is_tiff(head) {
                crate::raster::decode_path(path, Kind::Tiff).map_err(|_| err)
            } else {
                Err(err)
            }
        }),
        Kind::Unsupported(id) => Err(unsupported_message(id)),
        Kind::Unknown => Err(
            "formato não reconhecido pelo conteúdo. A extensão sozinha não torna o arquivo suportado."
                .to_owned(),
        ),
    };
    match decoded {
        Ok(master) => Ok(master),
        Err(err) => {
            if let Some(id) = external_id(kind)
                && crate::magick::available()
            {
                return crate::magick::rasterize(path, id);
            }
            Err(err)
        }
    }
}

fn external_id(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Unsupported(id) if matches!(id, "pdf" | "eps" | "ps" | "ai") => Some(id),
        Kind::Heif => Some("heif"),
        _ => None,
    }
}

fn unsupported_message(id: &'static str) -> String {
    let spec = find_id(id);
    match spec {
        Some(spec) => format!("{} não suportado. {}", spec.name, spec.note),
        None => format!("{id} não suportado"),
    }
}

fn notes_mut(master: &mut Master) -> &mut Vec<String> {
    match master {
        Master::Still { notes, .. } | Master::Frames(Built { notes, .. }) => notes,
    }
}

fn present(master: Master, exif: Vec<(String, String)>) -> Result<Decoded, String> {
    let (frames, bit_depth, color, mipmaps, mut notes, id, loop_forever) = match master {
        Master::Still {
            image,
            bit_depth,
            color,
            mipmaps,
            notes,
            id,
        } => {
            check_dims(image.width(), image.height())?;
            let width = image.width();
            let height = image.height();
            let rgba = image.to_rgba8().into_raw();
            (
                vec![Frame {
                    rgba,
                    width,
                    height,
                    delay_ms: 0,
                }],
                bit_depth,
                color,
                mipmaps,
                notes,
                id,
                false,
            )
        }
        Master::Frames(built) => (
            built.frames,
            built.bit_depth,
            built.color,
            built.mipmaps,
            built.notes,
            built.id,
            built.loop_forever,
        ),
    };
    if frames.is_empty() {
        return Err("a imagem não tem pixels".to_owned());
    }
    let original_w = frames[0].width;
    let original_h = frames[0].height;
    let mut reduced = false;
    let frames: Vec<Frame> = frames
        .into_iter()
        .map(|frame| {
            let (frame, did) = downscale(frame, MAX_SIDE);
            reduced |= did;
            frame
        })
        .collect();
    if reduced {
        notes.push(format!(
            "exibição reduzida para caber em {MAX_SIDE} px; a exportação relê o arquivo"
        ));
    }
    let spec = find_id(id);
    let alpha = has_alpha(&frames[0].rgba);
    Ok(Decoded {
        info: ImageInfo {
            id,
            name: spec
                .map(|spec| spec.name.to_owned())
                .unwrap_or_else(|| id.to_owned()),
            category: spec
                .map(|spec| spec.category)
                .unwrap_or(crate::model::Category::Raster),
            support: spec.map(|spec| spec.support).unwrap_or(Support::Partial),
            bit_depth,
            color,
            original_w,
            original_h,
            display_w: frames[0].width,
            display_h: frames[0].height,
            reduced,
            has_alpha: alpha,
            frame_count: frames.len(),
            loop_forever,
            mipmaps,
            exif,
            icc: notes.iter().find(|note| note.contains("ICC")).cloned(),
            notes,
        },
        frames,
    })
}

fn read_edges(path: &Path, len: u64) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut file = File::open(path).map_err(|err| format!("não abriu o arquivo: {err}"))?;
    let head_len = len.min(8192) as usize;
    let mut head = vec![0u8; head_len];
    file.read_exact(&mut head)
        .map_err(|_| "não leu o começo do arquivo".to_owned())?;
    if len <= 8192 {
        return Ok((head.clone(), head));
    }
    use std::io::{Seek, SeekFrom};
    let tail_at = len.saturating_sub(64);
    file.seek(SeekFrom::Start(tail_at))
        .map_err(|_| "não alcançou o fim do arquivo".to_owned())?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)
        .map_err(|_| "não leu o fim do arquivo".to_owned())?;
    Ok((head, tail))
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|err| format!("não abriu o arquivo: {err}"))?;
    if meta.len() > MAX_FILE {
        return Err("arquivo acima de 512 MB".to_owned());
    }
    std::fs::read(path).map_err(|err| format!("não leu o arquivo: {err}"))
}

fn is_tiff(head: &[u8]) -> bool {
    head.starts_with(b"II*\0") || head.starts_with(b"MM\0*")
}

pub fn browsable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(catalog::browsable_extension)
}

pub fn decoded_from_rgba(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    id: &'static str,
    name: &str,
    note: &str,
) -> Result<Decoded, String> {
    check_dims(width, height)?;
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "estouro ao validar buffer RGBA".to_owned())?;
    if rgba.len() != expected {
        return Err("tamanho de buffer RGBA incompatível".to_owned());
    }
    let notes = if note.is_empty() {
        Vec::new()
    } else {
        vec![note.to_owned()]
    };
    let (frame, reduced) = downscale(
        Frame {
            rgba,
            width,
            height,
            delay_ms: 0,
        },
        MAX_SIDE,
    );
    let alpha = has_alpha(&frame.rgba);
    Ok(Decoded {
        info: ImageInfo {
            id,
            name: name.to_owned(),
            category: crate::model::Category::Raster,
            support: Support::Full,
            bit_depth: 8,
            color: "RGBA".to_owned(),
            original_w: width,
            original_h: height,
            display_w: frame.width,
            display_h: frame.height,
            reduced,
            has_alpha: alpha,
            frame_count: 1,
            loop_forever: false,
            mipmaps: 1,
            exif: Vec::new(),
            icc: None,
            notes,
        },
        frames: vec![frame],
    })
}

pub fn open_png_bytes(bytes: &[u8]) -> Result<Decoded, String> {
    let image = crate::raster::read_memory_image(bytes, image::ImageFormat::Png)?;
    let width = image.width();
    let height = image.height();
    let rgba = image.to_rgba8().into_raw();
    decoded_from_rgba(
        rgba,
        width,
        height,
        "png",
        "Área de Transferência (PNG)",
        "Imagem colada diretamente da área de transferência",
    )
}
