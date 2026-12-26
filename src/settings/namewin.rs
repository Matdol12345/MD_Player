// 재생 목록 이름 입력 창
use super::*;

const W: i32 = 360;

thread_local! {
    static TITLE: RefCell<String> = RefCell::new(String::new());
    static SRC: Cell<bool> = const { Cell::new(false) };
    static FOLDER: Cell<bool> = const { Cell::new(false) };
    static HOVER: Cell<Option<usize>> = const { Cell::new(None) };
    static DOWN: Cell<Option<usize>> = const { Cell::new(None) };
    static DONE: Cell<i32> = const { Cell::new(0) }; // 1 확인, 2 취소
    static BRUSH: Cell<usize> = const { Cell::new(0) };
}

fn height() -> i32 {
    (if SRC.get() { 202 } else { 106 }) + CF_FOOT_H
}

fn field(d: u32) -> RECT {
    rect(sc(CF_PAD, d), sc(66, d), sc(W - CF_PAD, d), sc(66 + IN_LINE_H, d))
}

fn radio(i: i32, d: u32) -> RECT {
    let y = 126 + i * 36;
    rect(sc(CF_PAD, d), sc(y, d), sc(W - CF_PAD, d), sc(y + 32, d))
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// 라디오 버튼: 지름을 글자 크기에 맞추고, 크게 그린 뒤 줄여서 가장자리를 부드럽게 한다
unsafe fn draw_radio(hdc: HDC, left: i32, cy: i32, size: i32, on: bool, bg: COLORREF, p: &Pal) {
    let (top, m) = (cy - size / 2, 2);
    let k = AA_K;
    aa_box(hdc, rect(left - m, top - m, left + size + m, top + size + m), bg, |mem| {
        let circle = |inset: i32, c: COLORREF| {
            let (a, b) = (m * k + inset, (m + size) * k - inset);
            fill_round(mem, a, a, b - 1, b - 1, (b - a) / 2, c);
        };
        if on {
            circle(0, p.accent);
            circle(size * k * 3 / 10, bg);
        } else {
            circle(0, p.off);
            circle(size * k / 10, bg);
        }
    });
}

unsafe fn paint(hwnd: HWND) {
    paint_buffered(hwnd, |hdc, rc| {
        let dark = app_dark();
        let p = pal(dark);
        let d = GetDpiForWindow(hwnd).max(96);
        let (cw, ch) = (rc.right, rc.bottom);
        let body = cf_body(dark);
        fill_rect(hdc, &rc, body);
        let mf = sc(12, d);
        let (f_title, f_body) = (mkfont((mf * 115 + 50) / 100, 600), mkfont(mf, 400));
        let pad = sc(CF_PAD, d);
        let fl = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        TITLE.with(|t| draw_text(hdc, f_title, &t.borrow(), &rect(pad, sc(CF_TITLE_TOP, d), in_close_btn(cw, d).left, sc(CF_TITLE_TOP + CF_TITLE_H, d)), p.text, fl));
        draw_text(hdc, f_body, "이름", &rect(pad, sc(44, d), cw - pad, sc(62, d)), p.sub, fl);
        draw_button(hdc, &field(d), p.field, body, &p, d);
        if SRC.get() {
            draw_text(hdc, f_body, "시작 내용", &rect(pad, sc(102, d), cw - pad, sc(122, d)), p.sub, fl);
            for (i, label) in ["빈 목록", "폴더에서 불러오기"].iter().enumerate() {
                let r = radio(i as i32, d);
                let on = FOLDER.get() == (i == 1);
                let fill = if on { p.sel } else { p.card };
                draw_button(hdc, &r, fill, body, &p, d);
                draw_radio(hdc, r.left + sc(12, d), (r.top + r.bottom) / 2, sc(12, d), on, fill, &p);
                draw_text(hdc, f_body, label, &rect(r.left + sc(32, d), r.top, r.right, r.bottom), p.text, fl);
            }
        }
        cf_footer(hdc, cw, ch, d, dark, f_body, &["확인", "취소"], 0, HOVER.get(), DOWN.get(), None, &[CF_BTN_W; 2]);
        let pressed = DOWN.get() == Some(CF_CLOSE) && HOVER.get() == Some(CF_CLOSE);
        let hot = HOVER.get() == Some(CF_CLOSE) && DOWN.get().is_none();
        in_draw_close(hdc, &in_close_btn(cw, d), hot, pressed, body, p.text, d);
        let _ = DeleteObject(HGDIOBJ(f_title.0));
        let _ = DeleteObject(HGDIOBJ(f_body.0));
    });
}

unsafe extern "system" fn name_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let redraw = || {
        let _ = InvalidateRect(hwnd, None, false);
    };
    let d = GetDpiForWindow(hwnd).max(96);
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let p = pal(app_dark());
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, p.text);
            SetBkColor(hdc, p.field);
            LRESULT(BRUSH.get() as isize)
        }
        WM_NCHITTEST => {
            let (x, y) = mouse_xy(lparam);
            let mut pt = POINT { x, y };
            let _ = ScreenToClient(hwnd, &mut pt);
            let used = cf_hit(hwnd, &[CF_BTN_W; 2], pt.x, pt.y).is_some() || inside(&field(d), pt.x, pt.y) || (SRC.get() && (0..2).any(|i| inside(&radio(i, d), pt.x, pt.y)));
            LRESULT(if used { 1 } else { 2 })
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let hit = cf_hit(hwnd, &[CF_BTN_W; 2], x, y);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if hit != HOVER.get() {
                HOVER.set(hit);
                redraw();
            }
            LRESULT(0)
        }
        0x02A3 => {
            HOVER.set(None);
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            if let Some(i) = cf_hit(hwnd, &[CF_BTN_W; 2], x, y) {
                DOWN.set(Some(i));
                HOVER.set(Some(i));
                SetCapture(hwnd);
            } else if SRC.get() {
                if let Some(i) = (0..2).find(|&i| inside(&radio(i, d), x, y)) {
                    FOLDER.set(i == 1);
                }
            }
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = DOWN.take();
            let _ = ReleaseCapture();
            if down.is_some() && down == cf_hit(hwnd, &[CF_BTN_W; 2], x, y) {
                DONE.set(if down == Some(0) { 1 } else { 2 });
                let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            }
            redraw();
            LRESULT(0)
        }
        WM_CLOSE => {
            DONE.set(2);
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// with_src 이면 시작 내용(빈 목록/폴더)도 고른다
pub(super) unsafe fn open(owner: HWND, title: &str, init: &str, with_src: bool) -> Option<(String, bool)> {
    let hinst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
    register(hinst, w!("MpvPlayerName"), Some(name_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), HICON::default());
    TITLE.with(|t| *t.borrow_mut() = title.to_string());
    SRC.set(with_src);
    FOLDER.set(false);
    HOVER.set(None);
    DOWN.set(None);
    DONE.set(0);
    let (work, mx, my) = cf_place(owner);
    let ex = if (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let hwnd = CreateWindowExW(ex, w!("MpvPlayerName"), &HSTRING::from(title), WS_POPUP | WS_CLIPCHILDREN, mx, my, 0, 0, owner, None, hinst, None).ok()?;
    let d = GetDpiForWindow(hwnd).max(96);
    let (cw, ch) = (sc(W, d), sc(height(), d));
    let x = (mx - cw / 2).min(work.right - cw).max(work.left);
    let y = (my - ch / 2).min(work.bottom - ch).max(work.top);
    let _ = SetWindowPos(hwnd, None, x, y, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
    let f = field(d);
    let font = mkfont(sc(12, d), 400);
    let brush = CreateSolidBrush(pal(app_dark()).field);
    BRUSH.set(brush.0 as usize);
    let eh = sc(16, d);
    let Ok(edit) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(init), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x80), f.left + sc(8, d), (f.top + f.bottom - eh) / 2, f.right - f.left - sc(16, d), eh, hwnd, None, hinst, None) else {
        let _ = DestroyWindow(hwnd);
        return None;
    };
    SendMessageW(edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    SendMessageW(edit, 0x00C5, WPARAM(40), LPARAM(0));
    cf_frame(hwnd, app_dark());
    let _ = EnableWindow(owner, false);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(edit);
    SendMessageW(edit, 0x00B1, WPARAM(0), LPARAM(-1));
    let mut m = MSG::default();
    let mut result = None;
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let key = if m.message == WM_KEYDOWN && (m.hwnd == hwnd || m.hwnd == edit) { m.wParam.0 as u32 } else { 0 };
        if key == VK_RETURN.0 as u32 || key == VK_ESCAPE.0 as u32 {
            DONE.set(if key == VK_RETURN.0 as u32 { 1 } else { 2 });
        } else if with_src && (key == VK_UP.0 as u32 || key == VK_DOWN.0 as u32) {
            FOLDER.set(key == VK_DOWN.0 as u32);
            let _ = InvalidateRect(hwnd, None, false);
        } else {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if DONE.get() == 1 {
            let mut buf = [0u16; 64];
            let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
            let name = String::from_utf16_lossy(&buf[..n]).trim().to_string();
            if name.is_empty() {
                DONE.set(0);
                continue;
            }
            result = Some((name, FOLDER.get()));
        }
        if DONE.get() != 0 {
            break;
        }
    }
    let _ = EnableWindow(owner, true);
    let _ = DestroyWindow(hwnd);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteObject(HGDIOBJ(brush.0));
    let _ = SetForegroundWindow(owner);
    result
}
