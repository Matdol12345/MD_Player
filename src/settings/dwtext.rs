// 설정창 계열 창의 글자를 DirectWrite 로 그린다

use std::cell::OnceCell;
use std::ffi::c_void;
use windows::core::{s, w, Interface, GUID, HRESULT, PCSTR, PCWSTR};
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

struct Dw {
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

thread_local! {
    static DW: OnceCell<Option<Dw>> = const { OnceCell::new() };
}

unsafe fn proc_of(dll: PCWSTR, name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    let module = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
    GetProcAddress(module, name)
}

unsafe fn create() -> Option<Dw> {
    type D2dCreate = unsafe extern "system" fn(D2D1_FACTORY_TYPE, *const GUID, *const D2D1_FACTORY_OPTIONS, *mut *mut c_void) -> HRESULT;
    type DwCreate = unsafe extern "system" fn(DWRITE_FACTORY_TYPE, *const GUID, *mut *mut c_void) -> HRESULT;

    let d2d_create: D2dCreate = std::mem::transmute(proc_of(w!("d2d1.dll"), s!("D2D1CreateFactory"))?);
    let dw_create: DwCreate = std::mem::transmute(proc_of(w!("dwrite.dll"), s!("DWriteCreateFactory"))?);

    let mut raw = std::ptr::null_mut();
    d2d_create(D2D1_FACTORY_TYPE_SINGLE_THREADED, &ID2D1Factory::IID, std::ptr::null(), &mut raw).ok().ok()?;
    let d2d = ID2D1Factory::from_raw(raw);
    let mut raw = std::ptr::null_mut();
    dw_create(DWRITE_FACTORY_TYPE_SHARED, &IDWriteFactory::IID, &mut raw).ok().ok()?;
    let write = IDWriteFactory::from_raw(raw);

    // 좌표를 실제 픽셀로 쓰도록 96 DPI. 소프트웨어 렌더링이라 그래픽 드라이버가 없어도 된다
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let target = d2d.CreateDCRenderTarget(&props).ok()?;
    let black = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    let brush = target.CreateSolidColorBrush(&black, None).ok()?;
    target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
    Some(Dw { write, target, brush })
}

/// 주어진 폭에서 줄 바꿈한 글의 높이(픽셀)
pub(super) unsafe fn text_height(hdc: HDC, font: HFONT, s: &str, width: i32) -> Option<i32> {
    DW.with(|cell| {
        let dw = cell.get_or_init(|| create()).as_ref()?;
        let (format, tm) = text_format(dw, hdc, font)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
        let text: Vec<u16> = s.encode_utf16().collect();
        let layout = pixel_layout(dw, &text, &format, width.max(1) as f32, 100_000.0)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m).ok()?;
        Some(m.lineCount as i32 * tm.tmHeight)
    })
}

/// 한 줄 글자의 실제 폭(픽셀, 끝 공백 포함). 그릴 때와 같은 배치로 잰다
pub(super) unsafe fn text_width(hdc: HDC, font: HFONT, s: &str) -> Option<i32> {
    DW.with(|cell| {
        let dw = cell.get_or_init(|| create()).as_ref()?;
        let (format, _) = text_format(dw, hdc, font)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
        let text: Vec<u16> = s.encode_utf16().collect();
        let layout = pixel_layout(dw, &text, &format, 100_000.0, 100_000.0)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m).ok()?;
        Some(m.widthIncludingTrailingWhitespace.ceil() as i32)
    })
}

/// 글자 위치를 정수 픽셀에 맞추는 배치
unsafe fn pixel_layout(dw: &Dw, text: &[u16], format: &IDWriteTextFormat, width: f32, height: f32) -> Option<IDWriteTextLayout> {
    dw.write.CreateGdiCompatibleTextLayout(text, format, width, height, 1.0, None, true).ok()
}

/// HFONT 와 같은 글꼴·크기·굵기의 DirectWrite 형식
unsafe fn text_format(dw: &Dw, hdc: HDC, font: HFONT) -> Option<(IDWriteTextFormat, TEXTMETRICW)> {
    let mut lf = LOGFONTW::default();
    let size = std::mem::size_of::<LOGFONTW>() as i32;
    if GetObjectW(HGDIOBJ(font.0), size, Some(&mut lf as *mut _ as *mut c_void)) == 0 || lf.lfHeight >= 0 {
        return None;
    }
    let mut tm = TEXTMETRICW::default();
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = GetTextMetricsW(hdc, &mut tm);
    SelectObject(hdc, old);

    let face: Vec<u16> = lf.lfFaceName.iter().copied().take_while(|&c| c != 0).chain(Some(0)).collect();
    let format = dw
        .write
        .CreateTextFormat(
            PCWSTR(face.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT(lf.lfWeight.max(100)),
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            -lf.lfHeight as f32,
            w!("ko-kr"),
        )
        .ok()?;
    format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, tm.tmHeight as f32, tm.tmAscent as f32).ok()?;
    Some((format, tm))
}

/// main.rs 의 draw_text 와 같은 인수
pub(super) unsafe fn draw_text(hdc: HDC, font: HFONT, s: &str, rc: &RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    if crate::SKIP_TEXT.with(|f| f.get()) || s.is_empty() || rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let done = DW.with(|cell| match cell.get_or_init(|| create()) {
        Some(dw) => draw(dw, hdc, font, s, rc, color, flags).is_some(),
        None => false,
    });
    if !done {
        crate::draw_text(hdc, font, s, rc, color, flags);
    }
}

unsafe fn draw(dw: &Dw, hdc: HDC, font: HFONT, s: &str, rc: &RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) -> Option<()> {
    let has = |f: DRAW_TEXT_FORMAT| flags.0 & f.0 != 0;

    let (format, tm) = text_format(dw, hdc, font)?;

    let mut buf: Vec<u16> = s.encode_utf16().collect();
    let mut n = buf.len();
    buf.resize(n + 8, 0);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    if has(DT_PATH_ELLIPSIS) {
        let mut r = *rc;
        DrawTextW(hdc, &mut buf[..n], &mut r, flags | DT_MODIFYSTRING | DT_CALCRECT);
        n = buf.iter().position(|&c| c == 0).unwrap_or(n);
    }
    SelectObject(hdc, old);

    let mut clip = RECT::default();
    if GetClipBox(hdc, &mut clip).0 == 0 {
        return None;
    }
    let bound = RECT {
        left: rc.left.max(clip.left),
        top: rc.top.max(clip.top),
        right: rc.right.min(clip.right),
        bottom: rc.bottom.min(clip.bottom),
    };
    if bound.right <= bound.left || bound.bottom <= bound.top {
        return Some(());
    }

    let single = has(DT_SINGLELINE);
    format.SetWordWrapping(if single { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP }).ok()?;
    let align = if single || !(has(DT_CENTER) || has(DT_RIGHT)) {
        DWRITE_TEXT_ALIGNMENT_LEADING
    } else if has(DT_CENTER) {
        DWRITE_TEXT_ALIGNMENT_CENTER
    } else {
        DWRITE_TEXT_ALIGNMENT_TRAILING
    };
    format.SetTextAlignment(align).ok()?;
    if has(DT_END_ELLIPSIS) || has(DT_PATH_ELLIPSIS) {
        let sign = dw.write.CreateEllipsisTrimmingSign(&format).ok()?;
        let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
        format.SetTrimming(&trim, &sign).ok()?;
    }

    let (width, height) = ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32);
    let layout = pixel_layout(dw, &buf[..n], &format, width, height)?;
    if !single {
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m).ok()?;
        if m.height > height + 1.0 {
            return None;
        }
    }
    let top = if single && has(DT_VCENTER) { rc.top + (rc.bottom - rc.top - tm.tmHeight) / 2 } else { rc.top };

    let mut shift = 0;
    if single && (has(DT_CENTER) || has(DT_RIGHT)) {
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m).ok()?;
        let space = (width - m.width).max(0.0);
        shift = if has(DT_CENTER) { (space / 2.0).floor() as i32 } else { space.floor() as i32 };
    }

    let c = color.0;
    let rgb = D2D1_COLOR_F {
        r: (c & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: ((c >> 16) & 0xFF) as f32 / 255.0,
        a: 1.0,
    };
    dw.target.BindDC(hdc, &bound).ok()?;
    dw.target.BeginDraw();
    dw.brush.SetColor(&rgb);
    let origin = D2D_POINT_2F { x: (rc.left + shift - bound.left) as f32, y: (top - bound.top) as f32 };
    dw.target.DrawTextLayout(origin, &layout, &dw.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    dw.target.EndDraw(None, None).ok()
}
