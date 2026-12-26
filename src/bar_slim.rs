//! 플랫 바: 창 아래에 꽉 붙는 납작한 컨트롤 바
use super::*;

/// 플랫 바 전체 배율(%)
const ZOOM: u32 = 150;
fn z(dpi: u32) -> u32 {
    dpi * ZOOM / 100
}

// 96 DPI, 배율 100% 기준 치수
const BAR_H: i32 = 47;
const PAD: i32 = 10; // 좌우 여백
const SEEK_Y: i32 = 6; // 진행 바의 세로 중심
const SEEK_H: i32 = 11; // 진행 바를 누를 수 있는 높이
const BTN: i32 = 20; // 버튼 폭
const BTN_HALF: i32 = 9; // 버튼 높이의 절반
const GAP: i32 = 2;
const SPEED_W: i32 = 28; // 배속·원본 글자 버튼 폭
const ROW_HALF: i32 = 13; // 시간 글자와 볼륨 슬라이더 높이의 절반
/// 볼륨 슬라이더 폭
const VOL_W: i32 = 79;
const TIME_W: i32 = 115;
/// 버튼 바에서 설정 칸과 그 왼쪽 버튼들(볼륨 슬라이더부터) 사이에 더 두는 간격
const CELL_SPACE: i32 = 8;
/// 버튼 아이콘과 시간·배속 글자의 크기(%)
const CONTENT: i32 = 70;

const LEFT: [Item; 7] = [Item::Play, Item::Stop, Item::Prev, Item::Rewind, Item::Forward, Item::Next, Item::OpenIco];

/// 지금 "버튼 바" 디자인인가
fn boxed() -> bool {
    skin::current() == skin::Skin::Button
}

/// 버튼 바에서 구분선이 있는 사각 칸으로 그리는 버튼: 왼쪽 재생 조작 버튼, 재생 목록, 설정
fn is_cell(it: Item) -> bool {
    LEFT.contains(&it) || matches!(it, Item::List | Item::Settings)
}

/// 디자인마다 다른 치수(96 DPI, 배율 100% 기준)
struct Dim {
    bar_h: i32, // 바 전체 높이
    seek_y: i32, // 진행 바의 세로 중심
    seek_h: i32, // 진행 바를 누를 수 있는 높이
    pad: i32, // 왼쪽 버튼 묶음의 여백
    row_y: i32, // 버튼 줄의 세로 중심
    btn: i32, // 버튼 폭
    btn_half: i32, // 버튼 높이의 절반
    gap: i32, // 버튼 사이 간격
}

fn metrics() -> Dim {
    if boxed() {
        // 버튼 칸이 여백 없이 붙고, 진행 바 아래부터 바 바닥까지 채운다
        Dim { bar_h: 47, seek_y: 6, seek_h: 11, pad: 0, row_y: 29, btn: 32, btn_half: 18, gap: 0 }
    } else {
        Dim { bar_h: BAR_H, seek_y: SEEK_Y, seek_h: SEEK_H, pad: PAD, row_y: 29, btn: BTN, btn_half: BTN_HALF, gap: GAP }
    }
}

pub fn bar_rect(video: RECT, cd: u32) -> RECT {
    rect(video.left, video.bottom - sc(metrics().bar_h, z(cd)), video.right, video.bottom)
}

pub fn seek_track(w: i32, dpi: u32) -> (i32, i32, i32) {
    let dpi = z(dpi);
    let pad = sc(PAD, dpi);
    (pad, (w - pad).max(pad + sc(40, dpi)), sc(metrics().seek_y, dpi))
}

/// 왼쪽 버튼 묶음의 오른쪽 끝 (dpi 는 배율을 곱한 값)
fn left_end(dpi: u32) -> i32 {
    let d = metrics();
    sc(d.pad, dpi) + LEFT.len() as i32 * (sc(d.btn, dpi) + sc(d.gap, dpi))
}

pub fn ctl_items(w: i32, dpi: u32) -> Vec<(Item, RECT)> {
    items(w, dpi)
}

/// dpi 는 배율을 곱하기 전 값
fn items(w: i32, dpi: u32) -> Vec<(Item, RECT)> {
    let vol_w = sc(VOL_W, dpi);
    let dpi = z(dpi);
    let s = |v: i32| sc(v, dpi);
    let d = metrics();
    let cy = s(d.row_y);
    let rh = s(ROW_HALF);
    let mut v: Vec<(Item, RECT)> = vec![(Item::Seek, rect(0, 0, w, s(d.seek_h)))];

    let (lib, lih) = (s(d.btn), s(d.btn_half));
    let mut x = s(d.pad);
    for it in LEFT {
        if x + lib > w - s(d.pad) {
            break;
        }
        v.push((it, rect(x, cy - lih, x + lib, cy + lih)));
        x += lib + s(d.gap);
    }
    let (ih, ib, gap, pad) = (s(BTN_HALF), s(BTN), s(GAP), s(PAD));
    let lend = left_end(dpi);

    let mut right: Vec<(Item, i32, bool)> = vec![
        (Item::List, ib, true),
        (Item::Settings, ib, true),
        (Item::Vol, vol_w, true),
        (Item::Mute, ib, true),
        (Item::Cc, ib, false),
        (Item::Skin, ib, false),
        (Item::Aspect, ib, false),
        (Item::Speed, s(SPEED_W), false),
    ];
    if vs_active() {
        right.push((Item::SizeReset, s(SPEED_W), false));
    }
    let mut x = w - if boxed() { s(d.pad) } else { pad };
    for (it, wd, keep) in right {
        let cell = boxed() && is_cell(it);
        let wd = if cell { lib } else { wd };
        let limit = if keep { lend } else { lend + s(TIME_W) };
        if x - wd < limit {
            break;
        }
        let half = if cell {
            lih
        } else if it == Item::Vol {
            rh
        } else {
            ih
        };
        v.push((it, rect(x - wd, cy - half, x, cy + half)));
        x -= wd + match it {
            Item::List if cell => 0,
            Item::Settings if cell => gap + s(CELL_SPACE),
            _ => gap,
        };
    }
    v
}

/// "현재 / 전체" 시간 글자 영역: 왼쪽 버튼 묶음 바로 오른쪽
pub fn time_rect(w: i32, dpi: u32) -> RECT {
    let base = dpi;
    let dpi = z(dpi);
    let s = |v: i32| sc(v, dpi);
    let l = left_end(dpi) + s(8);
    let first_right = items(w, base)
        .iter()
        .filter(|(i, _)| *i != Item::Seek && !LEFT.contains(i))
        .map(|(_, r)| r.left)
        .min()
        .unwrap_or(w - s(PAD));
    let r = (l + s(TIME_W)).min(first_right - s(4)).max(l);
    let r = if r - l < s(63) { l } else { r };
    let row_y = metrics().row_y;
    rect(l, s(row_y - ROW_HALF), r, s(row_y + ROW_HALF))
}

/// 왼쪽 묶음과 오른쪽의 꼭 필요한 버튼(음소거 · 볼륨 · 설정 · 목록)이 모두 보이는 최소 폭
pub fn min_w(dpi: u32) -> i32 {
    let base = cdpi(dpi);
    let d = z(base);
    let s = |v: i32| sc(v, d);
    if boxed() {
        return left_end(d) + s(BTN) + s(GAP) + sc(VOL_W, base) + s(GAP) + s(CELL_SPACE) + 2 * s(metrics().btn);
    }
    left_end(d) + 3 * (s(BTN) + s(GAP)) + sc(VOL_W, base) + s(GAP) + s(PAD)
}

/// 창 모드의 둥근 창 모서리에 맞춰 아래쪽 두 모서리를 깎는다(미리 곱한 알파 그림)
pub fn round_bottom_corners(dst: &mut [u32], w: i32, h: i32, r: i32) {
    if dst.len() < (w.max(0) as usize) * (h.max(0) as usize) {
        return;
    }
    for y in 0..r.min(h) {
        for x in 0..r.min(w / 2) {
            let (dx, dy) = (r as f32 - x as f32 - 0.5, r as f32 - y as f32 - 0.5);
            let cov = (r as f32 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if cov < 1.0 {
                for px in [x, w - 1 - x] {
                    let i = ((h - 1 - y) * w + px) as usize;
                    let p = dst[i];
                    dst[i] = (0..4).fold(0u32, |o, c| {
                        let v = ((p >> (c * 8)) & 0xFF) as f32 * cov;
                        o | ((v.round() as u32) << (c * 8))
                    });
                }
            }
        }
    }
}

/// 그리기
pub unsafe fn paint(hdc: HDC, rc: RECT, s: &St, ss: i32) {
    let base = cdpi(s.dpi);
    let big = z(base);
    let dpi = big * ss as u32;
    let w = (rc.right - rc.left) / ss;
    let th = bar_theme(s.dark);
    let sx = |v: i32| sc(v, dpi);
    let up = |r: RECT| rect(r.left * ss, r.top * ss, r.right * ss, r.bottom * ss);
    fill_rect(hdc, &rc, pbg(th.bg));

    let (x0, x1, cy) = seek_track(w, base);
    let total = s.dur.max(0.0);
    let seeking = s.drag == Item::Seek;
    let frac = if seeking {
        s.drag_frac
    } else if total > 0.0 {
        (s.pos / total).clamp(0.0, 1.0)
    } else {
        0.0
    };
    // 선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
    if ss == 1 {
        let bar = SeekBar {
            x0,
            x1,
            cy,
            tk_ref: sc(2, big * 3), // 플랫 바와 버튼 바의 진행 바 두께
            knob_ref: sc(4, big * 3),
            round: false,
            glow: None,
            track: th.track,
            fill: th.accent,
        };
        draw_seek_bar(hdc, s, bar, frac, big, th.text);
    }

    if ss == 1 {
        let tr = time_rect(w, base);
        if tr.right > tr.left {
            let cur_t = if seeking { s.drag_frac * total } else { s.pos };
            let head = format!("{} / ", fmt_time(cur_t));
            let tail = if TIME_REMAIN.with(|c| c.get()) { format!("- {}", fmt_time((total - cur_t).max(0.0))) } else { fmt_time(total) };
            let font = mkfont((sc(13, big) * CONTENT / 100).max(sc(10, s.dpi)), 400);
            let old = SelectObject(hdc, HGDIOBJ(font.0));
            let mut size = windows::Win32::Foundation::SIZE::default();
            let a: Vec<u16> = head.encode_utf16().collect();
            let _ = GetTextExtentPoint32W(hdc, &a, &mut size);
            SelectObject(hdc, old);
            let mid = (tr.left + size.cx).min(tr.right);
            let fl = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
            draw_text(hdc, font, &head, &rect(tr.left, tr.top, mid, tr.bottom), th.text, fl);
            draw_time_tail(hdc, font, &tail, &rect(mid, tr.top, tr.right, tr.bottom), th.sub, fl | DT_END_ELLIPSIS);
            TOTAL_HIT.with(|c| c.set(rect(mid, tr.top, tr.right, tr.bottom)));
            let _ = DeleteObject(HGDIOBJ(font.0));
        } else {
            TOTAL_HIT.with(|c| c.set(rect(0, 0, 0, 0)));
        }
    }

    let ic = th.icon_thin;
    let dim = rgb(105, 105, 105);
    let f_btn = mkfont((sc(13, dpi) * CONTENT / 100).max(sc(10, s.dpi * ss as u32)), 400);
    let u = sx(8) * CONTENT / 100;
    let f = |k: f64| -> i32 { (u as f64 * k).round() as i32 };
    let text_fl = DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    let boxed = boxed();
    let items = ctl_items(w, base);
    let d = metrics();
    let row_top = (sc(d.row_y, big) - sc(d.btn_half, big)) * ss;
    for &(item, r) in &items {
        if item == Item::Seek {
            continue;
        }
        let r = up(r);
        let hot = s.hover_ctl == item;
        let (cx, cyy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        if hot && item != Item::Vol {
            let col = if s.pressed == item { th.press } else { th.hover };
            if boxed && is_cell(item) {
                fill_rect(hdc, &rect(r.left, r.top, r.right, rc.bottom), col);
            } else {
                fill_round(hdc, r.left, r.top, r.right, r.bottom, sx(3), col);
            }
        }
        let listed = if s.plcount > 1 { ic } else { dim };
        let playing = if s.idle { dim } else { ic };
        match item {
            // 직접 그리는 아이콘: 직선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Play | Item::Stop | Item::Prev | Item::Next | Item::Rewind | Item::Forward | Item::OpenIco | Item::Cc | Item::Settings if ss == 1 => {
                let (k, c) = match item {
                    Item::Play => (3.4, th.text),
                    Item::Stop => (2.6, th.text),
                    Item::Rewind | Item::Forward => (3.2, playing),
                    Item::OpenIco => (3.2, ic),
                    Item::Cc => (2.7, ic),
                    Item::Settings => (2.9, ic),
                    _ => (3.2, listed),
                };
                let mut side = ((sc(8, big * 3) * CONTENT / 100) as f64 * k / 3.0).round() as i32;
                if item == Item::Cc {
                    side = cc_icon_side(f(2.2));
                }
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_vector_icon(hdc, item, s.paused || s.idle, cx, cyy, side, c);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Play | Item::Stop | Item::Prev | Item::Next | Item::Rewind | Item::Forward | Item::OpenIco | Item::Cc | Item::Settings => {}
            // 가는 테두리가 한쪽만 흐려지지 않게, 3배로 그려 줄이지 않고 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Skin if ss == 1 => {
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_skin_icon(hdc, r, f(2.7), f(2.2), ic);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Skin => {}
            Item::Aspect if ss == 1 => {
                let c = if cfg().pic[Q_ASPECT] > 0 { th.accent } else { ic };
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_aspect_icon(hdc, r, f(2.7), f(2.2), c);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Aspect => {}
            Item::Speed => draw_text(hdc, f_btn, &speed_label(s.speed), &r, th.text, text_fl),
            Item::SizeReset => draw_text(hdc, f_btn, "원본", &r, th.accent, text_fl),
            // 직선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Mute if ss == 1 => {
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_volume_icon(hdc, s.mute, s.vol, cx, cyy, f(3.4), ic);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Mute => {}
            // 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Vol if ss == 1 => {
                let (vx0, vx1) = (r.left + skin::vol_inset_left(base), r.right - skin::vol_inset(base));
                let vs = |v: i32| sc(v, base);
                let knob = if hot || s.drag == Item::Vol { vs(6) } else { vs(5) };
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_volume_bar(hdc, vx0, vx1, cyy, vs(3), knob, s);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Vol => {}
            // 직선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::List if ss == 1 => {
                let c = if s.list_open { th.accent } else { ic };
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_list_icon(hdc, cx, cyy, sc(20, big) * CONTENT / 100, c);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            _ => {}
        }
    }
    let _ = DeleteObject(HGDIOBJ(f_btn.0));

    if boxed {
        let line = rgb(0, 0, 0);
        let light = rgb(60, 60, 60);
        fill_rect(hdc, &rect(rc.left, row_top + ss, rc.right, row_top + 2 * ss), light);
        for &(item, r) in &items {
            if LEFT.contains(&item) {
                fill_rect(hdc, &rect(r.left * ss, row_top + ss, r.left * ss + ss, rc.bottom), light);
                let x = r.right * ss - ss;
                fill_rect(hdc, &rect(x, row_top, x + ss, rc.bottom), line);
                if item == Item::OpenIco {
                    fill_rect(hdc, &rect(x + ss, row_top + ss, x + 2 * ss, rc.bottom), light);
                }
            } else if item == Item::List || item == Item::Settings {
                let x = r.left * ss - ss;
                fill_rect(hdc, &rect(x + ss, row_top + ss, x + 2 * ss, rc.bottom), light);
                fill_rect(hdc, &rect(x, row_top, x + ss, rc.bottom), line);
            }
        }
        fill_rect(hdc, &rect(rc.left, row_top, rc.right, row_top + ss), line);
    }
}
