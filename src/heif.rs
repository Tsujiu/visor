//! Decodificador HEIC / HEIF / HIF nativo no Windows via Windows Imaging Component (WIC).
//!
//! Usa exclusivamente COM padrão do Windows (`ole32` + `CLSID_WICImagingFactory1`),
//! sem adicionar DLLs externas nem dependências C/MinGW no binário.

use crate::model::{Built, Frame, check_dims};

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::{self, null_mut};

    use super::*;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const COINIT_MULTITHREADED: u32 = 0x0;
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = -2_147_417_850; // 0x80010106
    const GENERIC_READ: u32 = 0x8000_0000;
    const WIC_DECODE_METADATA_CACHE_ON_DEMAND: u32 = 0;
    const WIC_BITMAP_DITHER_TYPE_NONE: u32 = 0;
    const WIC_BITMAP_PALETTE_TYPE_CUSTOM: u32 = 0;
    const WINCODEC_ERR_COMPONENTNOTFOUND: i32 = -2_003_292_336; // 0x88982F50

    const CLSID_WIC_IMAGING_FACTORY1: Guid = Guid {
        data1: 0xCACA_F262,
        data2: 0x9370,
        data3: 0x4615,
        data4: [0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A],
    };

    const IID_IWIC_IMAGING_FACTORY: Guid = Guid {
        data1: 0xEC5E_C8A9,
        data2: 0xC395,
        data3: 0x4314,
        data4: [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70],
    };

    const GUID_WIC_PIXEL_FORMAT_32BPP_RGBA: Guid = Guid {
        data1: 0xF5C7_AD2D,
        data2: 0x6A8D,
        data3: 0x43DD,
        data4: [0xA7, 0xA8, 0xA2, 0x99, 0x35, 0x26, 0x1A, 0xE9],
    };

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    #[repr(C)]
    struct ComObj<V> {
        vtbl: *const V,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IUnknownReleaseOnly {
        QueryInterface: *const c_void,
        AddRef: *const c_void,
        Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IWICImagingFactoryVtbl {
        QueryInterface: *const c_void,
        AddRef: *const c_void,
        Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        CreateDecoderFromFilename: unsafe extern "system" fn(
            this: *mut c_void,
            wz_filename: *const u16,
            pguid_vendor: *const Guid,
            dw_desired_access: u32,
            metadata_options: u32,
            ppi_decoder: *mut *mut c_void,
        ) -> i32,
        CreateDecoderFromStream: *const c_void,
        CreateDecoderFromFileHandle: *const c_void,
        CreateComponentInfo: *const c_void,
        CreateDecoder: *const c_void,
        CreateEncoder: *const c_void,
        CreatePalette: *const c_void,
        CreateFormatConverter: unsafe extern "system" fn(
            this: *mut c_void,
            ppi_format_converter: *mut *mut c_void,
        ) -> i32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IWICBitmapDecoderVtbl {
        QueryInterface: *const c_void,
        AddRef: *const c_void,
        Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        QueryCapability: *const c_void,
        Initialize: *const c_void,
        GetContainerFormat: *const c_void,
        GetDecoderInfo: *const c_void,
        CopyPalette: *const c_void,
        GetMetadataQueryReader: *const c_void,
        GetPreview: *const c_void,
        GetColorContexts: *const c_void,
        GetThumbnail: *const c_void,
        GetFrameCount: unsafe extern "system" fn(this: *mut c_void, p_count: *mut u32) -> i32,
        GetFrame: unsafe extern "system" fn(
            this: *mut c_void,
            index: u32,
            ppi_bitmap_frame: *mut *mut c_void,
        ) -> i32,
    }

    #[repr(C)]
    #[allow(non_snake_case)]
    struct IWICFormatConverterVtbl {
        QueryInterface: *const c_void,
        AddRef: *const c_void,
        Release: unsafe extern "system" fn(this: *mut c_void) -> u32,
        GetSize: unsafe extern "system" fn(
            this: *mut c_void,
            pui_width: *mut u32,
            pui_height: *mut u32,
        ) -> i32,
        GetPixelFormat: *const c_void,
        GetResolution: *const c_void,
        CopyPalette: *const c_void,
        CopyPixels: unsafe extern "system" fn(
            this: *mut c_void,
            prc: *const c_void,
            cb_stride: u32,
            cb_buffer_size: u32,
            pb_buffer: *mut u8,
        ) -> i32,
        Initialize: unsafe extern "system" fn(
            this: *mut c_void,
            pi_source: *mut c_void,
            dst_format: *const Guid,
            dither: u32,
            pi_palette: *mut c_void,
            alpha_threshold_percent: f64,
            palette_translate: u32,
        ) -> i32,
    }

    struct ScopedCom {
        need_uninit: bool,
    }

    impl ScopedCom {
        fn enter() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
            match hr {
                S_OK | S_FALSE => Ok(Self { need_uninit: true }),
                RPC_E_CHANGED_MODE => Ok(Self { need_uninit: false }),
                err => Err(format!("falha ao inicializar COM para WIC (0x{err:08X})")),
            }
        }
    }

    impl Drop for ScopedCom {
        fn drop(&mut self) {
            if self.need_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ComGuard(*mut c_void);

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let obj = self.0.cast::<ComObj<IUnknownReleaseOnly>>();
                    ((*(*obj).vtbl).Release)(self.0);
                }
            }
        }
    }

    pub fn decode_heif(path: &Path) -> Result<Built, String> {
        let wide_path: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let _com = ScopedCom::enter()?;

        let mut factory_raw: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_WIC_IMAGING_FACTORY1,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IWIC_IMAGING_FACTORY,
                &mut factory_raw,
            )
        };
        if hr < 0 || factory_raw.is_null() {
            return Err(format!(
                "não foi possível criar fábrica WIC do Windows (HRESULT 0x{hr:08X})"
            ));
        }
        let _factory_guard = ComGuard(factory_raw);
        let factory = factory_raw.cast::<ComObj<IWICImagingFactoryVtbl>>();

        let mut decoder_raw: *mut c_void = null_mut();
        let hr = unsafe {
            ((*(*factory).vtbl).CreateDecoderFromFilename)(
                factory_raw,
                wide_path.as_ptr(),
                ptr::null(),
                GENERIC_READ,
                WIC_DECODE_METADATA_CACHE_ON_DEMAND,
                &mut decoder_raw,
            )
        };
        if hr < 0 || decoder_raw.is_null() {
            if hr == WINCODEC_ERR_COMPONENTNOTFOUND {
                return Err(
                    "este Windows não possui o codec HEIF/HEVC instalado; instale a Extensão de Imagem HEIF da Microsoft Store ou o ImageMagick no PATH"
                        .to_owned(),
                );
            }
            return Err(format!(
                "não foi possível decodificar HEIC/HEIF via WIC (HRESULT 0x{hr:08X})"
            ));
        }
        let _decoder_guard = ComGuard(decoder_raw);
        let decoder = decoder_raw.cast::<ComObj<IWICBitmapDecoderVtbl>>();

        let mut frame_count: u32 = 0;
        let hr = unsafe { ((*(*decoder).vtbl).GetFrameCount)(decoder_raw, &mut frame_count) };
        if hr < 0 || frame_count == 0 {
            return Err("arquivo HEIC/HEIF sem quadros legíveis".to_owned());
        }

        let mut frame_raw: *mut c_void = null_mut();
        let hr = unsafe { ((*(*decoder).vtbl).GetFrame)(decoder_raw, 0, &mut frame_raw) };
        if hr < 0 || frame_raw.is_null() {
            return Err(format!("falha ao ler quadro HEIC/HEIF (HRESULT 0x{hr:08X})"));
        }
        let _frame_guard = ComGuard(frame_raw);

        let mut converter_raw: *mut c_void = null_mut();
        let hr = unsafe {
            ((*(*factory).vtbl).CreateFormatConverter)(factory_raw, &mut converter_raw)
        };
        if hr < 0 || converter_raw.is_null() {
            return Err(format!(
                "falha ao criar conversor de pixels WIC (HRESULT 0x{hr:08X})"
            ));
        }
        let _converter_guard = ComGuard(converter_raw);
        let converter = converter_raw.cast::<ComObj<IWICFormatConverterVtbl>>();

        let hr = unsafe {
            ((*(*converter).vtbl).Initialize)(
                converter_raw,
                frame_raw,
                &GUID_WIC_PIXEL_FORMAT_32BPP_RGBA,
                WIC_BITMAP_DITHER_TYPE_NONE,
                null_mut(),
                0.0,
                WIC_BITMAP_PALETTE_TYPE_CUSTOM,
            )
        };
        if hr < 0 {
            return Err(format!(
                "falha ao converter HEIC/HEIF para RGBA (HRESULT 0x{hr:08X})"
            ));
        }

        let mut width: u32 = 0;
        let mut height: u32 = 0;
        let hr = unsafe {
            ((*(*converter).vtbl).GetSize)(converter_raw, &mut width, &mut height)
        };
        if hr < 0 {
            return Err("falha ao consultar dimensões do quadro HEIC/HEIF".to_owned());
        }
        check_dims(width, height)?;

        let stride = width
            .checked_mul(4)
            .ok_or_else(|| "estouro de largura em HEIC/HEIF".to_owned())?;
        let total_bytes = stride
            .checked_mul(height)
            .ok_or_else(|| "estouro de buffer em HEIC/HEIF".to_owned())?;
        let mut rgba = vec![0u8; total_bytes as usize];

        let hr = unsafe {
            ((*(*converter).vtbl).CopyPixels)(
                converter_raw,
                ptr::null(),
                stride,
                total_bytes,
                rgba.as_mut_ptr(),
            )
        };
        if hr < 0 {
            return Err(format!(
                "falha ao copiar pixels HEIC/HEIF (HRESULT 0x{hr:08X})"
            ));
        }

        Ok(Built {
            frames: vec![Frame {
                rgba,
                width,
                height,
                delay_ms: 0,
            }],
            bit_depth: 8,
            color: "RGBA".to_owned(),
            mipmaps: 1,
            notes: vec![format!(
                "HEIC/HEIF decodificado via Windows Imaging Component ({width}×{height})"
            )],
            id: "heif",
            loop_forever: false,
        })
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::*;

    pub fn decode_heif(_path: &Path) -> Result<Built, String> {
        Err("HEIC/HEIF requer Windows Imaging Component ou ImageMagick".to_owned())
    }
}

pub use imp::decode_heif;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_decode_heif_nonexistent_returns_error_gracefully() {
        let Err(err) = decode_heif(Path::new("C:\\nao_existe_visor_heic_12345.heic")) else {
            panic!("esperava erro para arquivo HEIC inexistente");
        };
        assert!(!err.is_empty());
    }
}
