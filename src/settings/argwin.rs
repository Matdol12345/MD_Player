// "Whisper 추가 인수" 창과 "mpv 옵션" 창: 자주 쓰는 인수·옵션을 스위치로 켜고 끈다

use super::*;

const W: i32 = 620;
const M: i32 = 20;
const LIST_Y: i32 = 50;
const FOOT_H: i32 = 76;
const BTN_W: i32 = 96;
const BTN_H: i32 = 28;

/// 값이 있는 인수: (처음 켤 때 값, 최소, 최대, −/+ 한 번에 바뀌는 양)
type Range = (i32, i32, i32, i32);

struct Opt {
    short: &'static str,
    long: &'static str,
    name: &'static str,
    desc: &'static str,
    value: Option<Range>,
    /// 값이 늘 같은 인수
    fixed: Option<&'static str>,
}

const OPTS: [Opt; 7] = [
    Opt { short: "-mc", long: "--max-context", name: "이전 문장 참고 끄기", desc: "같은 자막이 반복되는 현상을 줄입니다.", value: None, fixed: Some("0") },
    Opt { short: "-bs", long: "--beam-size", name: "탐색 폭", desc: "크면 더 꼼꼼하지만 느립니다. (끄면 엔진 기본값)", value: Some((8, 1, 8, 1)), fixed: None },
    Opt { short: "-nf", long: "--no-fallback", name: "재시도 끄기", desc: "빨라지지만 어려운 구간의 정확도가 떨어질 수 있습니다.", value: None, fixed: None },
    Opt { short: "-ml", long: "--max-len", name: "자막 길이 제한", desc: "긴 자막을 나눕니다. 한글 · 일본어는 한 글자를 약 3으로 셉니다.", value: Some((60, 20, 200, 10)), fixed: None },
    Opt { short: "-sow", long: "--split-on-word", name: "단어 단위로 나누기", desc: "길이를 제한할 때 단어 중간이 잘리지 않게 합니다.", value: None, fixed: None },
    Opt { short: "-tr", long: "--translate", name: "영어로 번역", desc: "영어 자막을 만듭니다. turbo 모델은 번역이 잘 안 됩니다.", value: None, fixed: None },
    Opt { short: "-ng", long: "--no-gpu", name: "그래픽 카드 끄기", desc: "GPU 오류가 날 때 CPU로 처리합니다. (느림)", value: None, fixed: None },
];

/// mpv 옵션: short 는 옵션 이름, fixed 는 켰을 때의 값
const MPV_OPTS: [Opt; 6] = [
    Opt { short: "icc-profile-auto", long: "", name: "모니터 색 프로필 적용", desc: "모니터의 ICC 프로필에 맞춰 색을 보정합니다.", value: None, fixed: Some("yes") },
    Opt { short: "temporal-dither", long: "", name: "시간 방향 디더링", desc: "색 띠를 줄입니다. 화면에 따라 깜박일 수 있습니다.", value: None, fixed: Some("yes") },
    Opt { short: "sub-fix-timing", long: "", name: "자막 시간 틈 보정", desc: "자막 사이의 짧은 틈이나 겹침을 정리합니다.", value: None, fixed: Some("yes") },
    Opt { short: "stretch-image-subs-to-screen", long: "", name: "이미지 자막을 화면에 맞춤", desc: "DVD · 블루레이 자막이 검은 여백까지 사용합니다.", value: None, fixed: Some("yes") },
    Opt { short: "video-latency-hacks", long: "", name: "지연 줄이기", desc: "화면 반응이 빨라지지만 끊길 수 있습니다. (문제 해결용)", value: None, fixed: Some("yes") },
    Opt { short: "d3d11-flip", long: "", name: "플립 모드 끄기", desc: "일부 그래픽 환경의 화면 문제를 확인할 때 씁니다. (문제 해결용)", value: None, fixed: Some("no") },
];

/// 직접 입력한 옵션에서 이 이름의 값이 켰을 때의 값인가(같은 이름이 여러 번이면 마지막 줄)
fn mpv_on(text: &str, o: &Opt) -> bool {
    parse_extra(text).0.iter().rev().find(|(k, _)| k == o.short).is_some_and(|(_, v)| Some(v.as_str()) == o.fixed)
}

/// 옵션 하나를 켜거나 끈 새 글
fn mpv_with(text: &str, o: &Opt, on: bool) -> String {
    let mut out: Vec<String> = text.lines().filter(|l| !parse_extra(l).0.iter().any(|(k, _)| k == o.short)).map(String::from).collect();
    if on {
        out.push(format!("{}={}", o.short, o.fixed.unwrap_or("yes")));
    }
    out.join("\n")
}

/// 지금 창의 항목들
fn opts() -> &'static [Opt] {
    if MPV.get() { &MPV_OPTS } else { &OPTS }
}

fn title() -> &'static str {
    if MPV.get() { "mpv 옵션" } else { "Whisper 추가 인수" }
}

/// 스위치 상태: 켜져 있으면 Some(값)
fn current(o: &Opt) -> Option<String> {
    if MPV.get() { mpv_on(&extra_opts(), o).then(String::new) } else { lookup(&subgen::settings().args, o) }
}

/// mpv 옵션을 지금 재생기에 적용한다
unsafe fn mpv_apply(hwnd: HWND, o: &Opt, on: bool) {
    let r = crate::with_mpv_r(|m| {
        let v = if on {
            o.fixed.unwrap_or("yes").to_string()
        } else {
            m.get_property::<String>(&format!("option-info/{}/default-value", o.short))?
        };
        m.set_property(o.short, v.as_str())
    });
    if let Some(Err(e)) = r {
        notify(hwnd, "mpv 옵션", &format!("{}: {}", o.short, explain_mpv_err(&format!("{e:?}"))));
    }
}

fn is_opt(t: &str, o: &Opt) -> bool {
    t == o.short || t == o.long
}

fn has_arg(o: &Opt) -> bool {
    o.value.is_some() || o.fixed.is_some()
}

/// 켜져 있으면 Some(값)
fn lookup(args: &str, o: &Opt) -> Option<String> {
    let t: Vec<&str> = args.split_whitespace().collect();
    let i = t.iter().rposition(|x| is_opt(x, o))?;
    Some(if has_arg(o) { t.get(i + 1).copied().unwrap_or("").to_string() } else { String::new() })
}

/// 인수 하나를 바꾼 새 문자열
fn with_opt(args: &str, o: &Opt, value: Option<&str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut t = args.split_whitespace();
    while let Some(x) = t.next() {
        if is_opt(x, o) {
            if has_arg(o) {
                t.next();
            }
        } else {
            out.push(x);
        }
    }
    if let Some(v) = value {
        out.push(o.short);
        if !v.is_empty() {
            out.push(v);
        }
    }
    out.join(" ")
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Switch(usize),
    Minus(usize),
    Plus(usize),
    Field(usize),
    Clear,
    Direct,
    Close,
}

thread_local! {
    /// 지금 열린 창이 mpv 옵션 창인가
    static MPV: Cell<bool> = const { Cell::new(false) };
    static WIN: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static HOVER: Cell<Option<Act>> = const { Cell::new(None) };
    static DOWN: Cell<Option<Act>> = const { Cell::new(None) };
    /// 직접 입력 중인 입력 박스: (EDIT 창, 항목 번호)
    static EDIT: Cell<Option<(HWND, usize)>> = const { Cell::new(None) };
    static OLD_PROC: Cell<isize> = const { Cell::new(0) };
    static BRUSH: Cell<usize> = const { Cell::new(0) };
    static FONT: Cell<usize> = const { Cell::new(0) };
}

/// 설명의 오른쪽 끝(96 DPI 기준)
fn desc_right(o: &Opt) -> i32 {
    if o.value.is_some() { W - M - 222 } else { W - M - 80 }
}

/// 띄어쓰기에서 줄 바꿈한 설명: (글, 줄 수, 한 줄 높이)
fn wrapped(o: &Opt) -> (String, i32, i32) {
    wrap_desc(o.desc, desc_right(o) - (M + 16))
}

/// 설명이 두 줄 이상이면 그만큼 높은 카드
fn card_h(o: &Opt) -> i32 {
    let (_, n, line_h) = wrapped(o);
    if n > 1 { ROW_H.max(27 + n * line_h + 8) } else { ROW_H }
}

fn height() -> i32 {
    LIST_Y + opts().iter().map(|o| card_h(o) + GAP).sum::<i32>() + FOOT_H
}

fn card_y(i: usize) -> i32 {
    LIST_Y + opts()[..i].iter().map(|o| card_h(o) + GAP).sum::<i32>()
}

fn card_rect(i: usize, d: u32) -> RECT {
    rect(sc(M, d), sc(card_y(i), d), sc(W - M, d), sc(card_y(i) + card_h(&opts()[i]), d))
}

/// 설정창의 숫자 항목과 같은 배치: [−] 30, 값 칸 72, [+] 30 (높이 30, 간격 4)
fn step_rects(i: usize, d: u32) -> (RECT, RECT, RECT) {
    let h = sc(30, d);
    let c = card_rect(i, d);
    let top = c.top + ((c.bottom - c.top) - h) / 2;
    let right = sc(W - M - 72, d);
    let (bw, fw, gap) = (sc(30, d), sc(72, d), sc(4, d));
    let plus = rect(right - bw, top, right, top + h);
    let field = rect(plus.left - gap - fw, top, plus.left - gap, top + h);
    let minus = rect(field.left - gap - bw, top, field.left - gap, top + h);
    (minus, field, plus)
}

/// 누를 수 있는 곳: (자리, 동작)
fn layout(d: u32) -> Vec<(RECT, Act)> {
    let s = |v| sc(v, d);
    let mut out = Vec::new();
    for (i, o) in opts().iter().enumerate() {
        out.push((switch_rect(&card_rect(i, d), d), Act::Switch(i)));
        if o.value.is_some() && current(o).is_some() {
            let (minus, field, plus) = step_rects(i, d);
            out.push((minus, Act::Minus(i)));
            out.push((field, Act::Field(i)));
            out.push((plus, Act::Plus(i)));
        }
    }
    let y = height() - 14 - BTN_H;
    out.push((rect(s(M), s(y), s(M + BTN_W), s(y + BTN_H)), Act::Direct));
    out.push((rect(s(M + BTN_W + 6), s(y), s(M + 2 * BTN_W + 6), s(y + BTN_H)), Act::Clear));
    out.push((rect(s(W - M - BTN_W), s(y), s(W - M), s(y + BTN_H)), Act::Close));
    out
}

unsafe fn paint(hwnd: HWND) {
    paint_buffered(hwnd, |hdc, rc| {
        let d = GetDpiForWindow(hwnd).max(96);
        let s = |v| sc(v, d);
        let p = pal(app_dark());
        fill_rect(hdc, &rc, p.bg);
        let mf = s(12);
        let f_title = mkfont((mf * 115 + 50) / 100, 600);
        let f_name = mkfont(mf, 400);
        let f = mkfont((mf * 9 + 5) / 10, 400);
        let line = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
        let mid = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        draw_text(hdc, f_title, title(), &rect(s(M), s(14), s(W - M), s(40)), p.text, line);

        let args = if MPV.get() { extra_opts().replace('\n', ",  ") } else { subgen::settings().args };
        let items = layout(d);
        let button = |r: &RECT, act: Act, label: &str, back: COLORREF| {
            let hot = HOVER.get() == Some(act) && (DOWN.get().is_none() || DOWN.get() == Some(act));
            let fill = if hot && DOWN.get() == Some(act) { p.btn_down } else if hot { p.btn_hot } else { p.btn };
            cf_shape(hdc, r, fill, p.btn_line, None, back, d);
            draw_text(hdc, f_name, label, r, p.text, mid);
        };
        for (i, o) in opts().iter().enumerate() {
            let card = card_rect(i, d);
            compwin::card_shape(hdc, &card, p.card, p.line, p.bg, d);
            let y = card_y(i);
            let cur = current(o);
            let right = s(desc_right(o));
            let arg = match o.fixed {
                Some(v) => format!("{}{}{v}", o.short, if MPV.get() { "=" } else { " " }),
                None => o.short.to_string(),
            };
            draw_text(hdc, f_name, &format!("{}  ({arg})", o.name), &rect(s(M + 16), s(y + 7), right, s(y + 27)), p.text, line);
            let desc = wrapped(o).0;
            draw_text(hdc, f, &desc, &rect(s(M + 16), s(y + 27), right, s(y + card_h(o) - 7)), p.sub, desc_flags(&desc));
            draw_switch(hdc, &switch_rect(&card, d), cur.is_some(), p.card, &p, d);
            if let (Some((_, min, max, _)), Some(v)) = (o.value, &cur) {
                let (mi, fi, pi) = step_rects(i, d);
                let n = v.parse::<i32>().ok();
                let editing = EDIT.get().is_some_and(|(_, k)| k == i);
                for (r, act, label, enabled) in [(mi, Act::Minus(i), "−", n.is_none_or(|n| n > min)), (pi, Act::Plus(i), "+", n.is_none_or(|n| n < max))] {
                    let hot = enabled && HOVER.get() == Some(act);
                    let fill = if hot && DOWN.get() == Some(act) { p.btn_down } else if hot { p.btn_hot } else { p.btn };
                    draw_button(hdc, &r, fill, p.card, &p, d);
                    draw_text(hdc, f_name, label, &r, if enabled { p.text } else { p.dis }, mid);
                }
                draw_field(hdc, &fi, p.field, p.card, &p, d, editing);
                if !editing {
                    draw_text(hdc, f_name, v, &fi, p.text, mid);
                }
            }
        }

        let shown = if args.is_empty() { "적용할 항목: 없음".to_string() } else { format!("적용할 항목: {args}") };
        let top = height() - FOOT_H + 2;
        draw_text(hdc, f, &shown, &rect(s(M), s(top), s(W - M), s(top + 22)), p.sub, line);
        for (r, act) in &items {
            match act {
                Act::Direct => button(r, *act, "직접 입력", p.bg),
                Act::Clear => button(r, *act, "모두 지우기", p.bg),
                Act::Close => button(r, *act, "닫기", p.bg),
                _ => {}
            }
        }
        for h in [f_title, f_name, f] {
            let _ = DeleteObject(HGDIOBJ(h.0));
        }
    });
}

unsafe fn hit(hwnd: HWND, x: i32, y: i32) -> Option<Act> {
    let d = GetDpiForWindow(hwnd).max(96);
    layout(d).into_iter().find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(_, a)| a)
}

unsafe fn redraw(hwnd: HWND) {
    let _ = InvalidateRect(hwnd, None, false);
}

fn store(args: &str) {
    subgen::set_args(args);
    apply(|_| {});
}

unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_KEYDOWN if wparam.0 as u32 == VK_RETURN.0 as u32 || wparam.0 as u32 == VK_ESCAPE.0 as u32 => {
            let parent = WIN.get();
            edit_end(parent, wparam.0 as u32 == VK_RETURN.0 as u32);
            let _ = SetFocus(parent);
            return LRESULT(0);
        }
        // Enter / Esc 가 소리(삑)를 내지 않게 삼킨다
        WM_CHAR if wparam.0 == 13 || wparam.0 == 27 => return LRESULT(0),
        _ => {}
    }
    CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(OLD_PROC.get()), h, msg, wparam, lparam)
}

/// 값 칸 자리에 입력 박스를 만들고 글자를 모두 선택해 둔다
unsafe fn edit_begin(hwnd: HWND, i: usize) {
    let Some(text) = lookup(&subgen::settings().args, &OPTS[i]) else { return };
    let d = GetDpiForWindow(hwnd).max(96);
    let (_, fi, _) = step_rects(i, d);
    let font = mkfont(sc(12, d), 400);
    let hdc = GetDC(hwnd);
    let old_font = SelectObject(hdc, HGDIOBJ(font.0));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut tm);
    SelectObject(hdc, old_font);
    ReleaseDC(hwnd, hdc);
    let lh = tm.tmHeight.max(1);
    let pad = sc(4, d);
    let hinst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER_ | ES_AUTOHSCROLL_ | ES_NUMBER_);
    let y = (fi.top + fi.bottom - lh) / 2;
    let Ok(e) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(text.as_str()), style, fi.left + pad, y, fi.right - fi.left - 2 * pad, lh, hwnd, None, hinst, None) else {
        let _ = DeleteObject(HGDIOBJ(font.0));
        return;
    };
    FONT.set(font.0 as usize);
    BRUSH.set(CreateSolidBrush(pal(app_dark()).field).0 as usize);
    SendMessageW(e, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    SendMessageW(e, EM_SETLIMITTEXT_, WPARAM(6), LPARAM(0));
    OLD_PROC.set(SetWindowLongPtrW(e, GWLP_WNDPROC, edit_proc as *const () as usize as isize));
    EDIT.set(Some((e, i)));
    let _ = SetFocus(e);
    SendMessageW(e, EM_SETSEL_, WPARAM(0), LPARAM(-1));
    redraw(hwnd);
}

/// 입력 박스를 없앤다
unsafe fn edit_end(hwnd: HWND, commit: bool) {
    // 상태를 먼저 비워, 창을 없앨 때 들어오는 EN_KILLFOCUS 는 지나가게 한다
    let Some((e, i)) = EDIT.take() else { return };
    let mut val = None;
    if commit {
        let mut buf = [0u16; 16];
        let n = GetWindowTextW(e, &mut buf).max(0) as usize;
        val = String::from_utf16_lossy(&buf[..n]).trim().parse::<i32>().ok();
    }
    let _ = DestroyWindow(e);
    let f = FONT.replace(0);
    if f != 0 {
        let _ = DeleteObject(HGDIOBJ(f as *mut _));
    }
    let b = BRUSH.replace(0);
    if b != 0 {
        let _ = DeleteObject(HGDIOBJ(b as *mut _));
    }
    let o = &OPTS[i];
    if let (Some(v), Some((_, min, max, _))) = (val, o.value) {
        store(&with_opt(&subgen::settings().args, o, Some(v.clamp(min, max).to_string().as_str())));
    }
    redraw(hwnd);
}

unsafe fn run(hwnd: HWND, act: Act) {
    if MPV.get() {
        match act {
            Act::Switch(i) => {
                let o = &MPV_OPTS[i];
                let on = !mpv_on(&extra_opts(), o);
                set_extra_opts(&mpv_with(&extra_opts(), o, on));
                apply(|_| {});
                mpv_apply(hwnd, o, on);
                redraw(hwnd);
                return;
            }
            Act::Clear => {
                if !extra_opts().is_empty() && confirm(hwnd, title(), "직접 입력한 것까지 모든 옵션을 지울까요?\n(직접 적은 옵션은 다음 실행부터 풀립니다)", "지우기", "취소") {
                    let on: Vec<&Opt> = MPV_OPTS.iter().filter(|o| mpv_on(&extra_opts(), o)).collect();
                    set_extra_opts("");
                    apply(|_| {});
                    for o in on {
                        mpv_apply(hwnd, o, false);
                    }
                }
                redraw(hwnd);
                return;
            }
            Act::Direct => {
                run_edit_extra(hwnd);
                redraw(hwnd);
                return;
            }
            _ => {}
        }
    }
    let args = subgen::settings().args;
    match act {
        Act::Switch(i) => {
            let o = &OPTS[i];
            let on = lookup(&args, o).is_none();
            let v = o.value.map(|r| r.0.to_string()).or_else(|| o.fixed.map(String::from)).unwrap_or_default();
            store(&with_opt(&args, o, if on { Some(v.as_str()) } else { None }));
        }
        Act::Minus(i) | Act::Plus(i) => {
            let o = &OPTS[i];
            let Some((def, min, max, step)) = o.value else { return };
            let cur = lookup(&args, o).and_then(|v| v.parse::<i32>().ok()).unwrap_or(def);
            let step = if matches!(act, Act::Plus(_)) { step } else { -step };
            store(&with_opt(&args, o, Some(cur.saturating_add(step).clamp(min, max).to_string().as_str())));
        }
        Act::Field(i) => edit_begin(hwnd, i),
        Act::Clear => {
            if !args.is_empty() && confirm(hwnd, "Whisper 추가 인수", "직접 입력한 것까지 모든 인수를 지울까요?", "지우기", "취소") {
                store("");
            }
        }
        Act::Direct => run_type_whisper_args(hwnd),
        Act::Close => {
            let _ = DestroyWindow(hwnd);
            return;
        }
    }
    redraw(hwnd);
}

unsafe extern "system" fn arg_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let h = hit(hwnd, x, y);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if h != HOVER.get() {
                HOVER.set(h);
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            HOVER.set(None);
            redraw(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            if ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_KILLFOCUS_ && EDIT.get().is_some_and(|(e, _)| e.0 as isize == lparam.0) {
                edit_end(hwnd, true);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLOREDIT => {
            let p = pal(app_dark());
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, p.text);
            SetBkColor(hdc, p.field);
            LRESULT(BRUSH.get() as isize)
        }
        WM_CLOSE => {
            edit_end(hwnd, true);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            if EDIT.get().is_some() {
                edit_end(hwnd, true);
                let _ = SetFocus(hwnd);
            }
            let (x, y) = mouse_xy(lparam);
            if let Some(a) = hit(hwnd, x, y) {
                DOWN.set(Some(a));
                HOVER.set(Some(a));
                SetCapture(hwnd);
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = DOWN.take();
            let _ = ReleaseCapture();
            redraw(hwnd);
            if let Some(a) = down {
                if hit(hwnd, x, y) == Some(a) {
                    run(hwnd, a);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            DOWN.set(None);
            redraw(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == VK_ESCAPE.0 as u32 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            apply_dark_title(hwnd, app_dark());
            redraw(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            edit_end(hwnd, true);
            let r = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            WIN.set(HWND::default());
            HOVER.set(None);
            DOWN.set(None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 창을 연다(이미 있으면 앞으로)
pub(super) unsafe fn open(owner: HWND, mpv: bool) {
    let cur = WIN.get();
    if !cur.0.is_null() && IsWindow(cur).as_bool() {
        if MPV.get() == mpv {
            let _ = SetForegroundWindow(cur);
            return;
        }
        edit_end(cur, true);
        let _ = DestroyWindow(cur);
    }
    MPV.set(mpv);
    let Ok(module) = GetModuleHandleW(None) else { return };
    let hinst: HINSTANCE = module.into();
    let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
    register(hinst, w!("MpvPlayerArgs"), Some(arg_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), icon);
    let dpi = GetDpiForWindow(owner).max(96);
    // 다시 그릴 때 입력 박스를 덮지 않게 한다
    let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let topmost = (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0;
    let ex = if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let mut rc = rect(0, 0, sc(W, dpi), sc(height(), dpi));
    let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, dpi);
    let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
    let (work, mx, my) = cf_place(owner);
    let x = (mx - ww / 2).min(work.right - ww).max(work.left);
    let y = (my - wh / 2).min(work.bottom - wh).max(work.top);
    let Ok(hwnd) = CreateWindowExW(ex, w!("MpvPlayerArgs"), &HSTRING::from(title()), style, x, y, ww, wh, owner, None, hinst, None) else { return };
    WIN.set(hwnd);
    apply_dark_title(hwnd, app_dark());
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_mpv() {
        let flip = &MPV_OPTS[5];
        assert!(!mpv_on("d3d11-flip=yes", flip));
        assert!(mpv_on("no-d3d11-flip", flip));
        assert_eq!(mpv_with("# 설명\nno-d3d11-flip\nvolume=50", flip, false), "# 설명\nvolume=50");
        assert_eq!(mpv_with("", flip, true), "d3d11-flip=no");
    }

    #[test]
    fn edit_args() {
        let (mc, bs, nf) = (&OPTS[0], &OPTS[1], &OPTS[2]);
        assert_eq!(lookup("--beam-size 3 -nf", bs), Some("3".into()));
        assert_eq!(lookup("-nf", bs), None);
        assert_eq!(with_opt("--prompt abc -bs 3", bs, Some("4")), "--prompt abc -bs 4");
        assert_eq!(with_opt("-mc 0 -nf", mc, None), "-nf");
        assert_eq!(with_opt("", nf, Some("")), "-nf");
    }
}
