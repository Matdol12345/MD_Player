//! 재생 목록 탭
use super::*;

pub struct Tab {
    pub name: String,
    pub files: Vec<String>,
}

thread_local! {
    pub static TABS: RefCell<Vec<Tab>> = RefCell::new(vec![Tab { name: "기본".into(), files: Vec::new() }]);
    pub static PLAY: Cell<usize> = const { Cell::new(0) };
    pub static VIEW: Cell<usize> = const { Cell::new(0) };
    pub static FIRST: Cell<usize> = const { Cell::new(0) };
    /// mpv 에 PLAY 탭의 목록이 올라와 있는가(그 전에는 저장된 목록을 덮어쓰지 않는다)
    pub static LOADED: Cell<bool> = const { Cell::new(false) };
}

pub fn viewing_play() -> bool {
    VIEW.get() == PLAY.get()
}

pub fn view_files() -> Vec<String> {
    if viewing_play() {
        playlist_paths()
    } else {
        TABS.with(|t| t.borrow()[VIEW.get()].files.clone())
    }
}

/// 보고 있는 탭에 목록 명령을 적용한다
pub fn cmd(name: &str, args: &[&str]) {
    if viewing_play() {
        mpv_cmd(name, args);
        return;
    }
    let num = |i: usize| args.get(i).and_then(|a| a.parse::<usize>().ok());
    TABS.with(|t| {
        let f = &mut t.borrow_mut()[VIEW.get()].files;
        match name {
            "loadfile" => f.push(args[0].to_string()),
            "playlist-remove" => {
                if let Some(i) = num(0).filter(|&i| i < f.len()) {
                    f.remove(i);
                }
            }
            "playlist-move" => {
                if let (Some(a), Some(b)) = (num(0).filter(|&a| a < f.len()), num(1)) {
                    let v = f.remove(a);
                    let to = if a < b { b - 1 } else { b };
                    f.insert(to.min(f.len()), v);
                }
            }
            _ => {}
        }
    });
}

/// 보고 있는 탭의 목록 비우기
pub fn clear_view() {
    if viewing_play() {
        mpv_cmd("stop", &[]);
    } else {
        TABS.with(|t| t.borrow_mut()[VIEW.get()].files.clear());
    }
}

fn load_into_mpv(i: usize) {
    PLAY.set(i);
    LOADED.set(true);
    mpv_cmd("stop", &[]);
    for f in TABS.with(|t| t.borrow()[i].files.clone()) {
        mpv_cmd("loadfile", &[f.as_str(), "append"]);
    }
}

/// 목록에서 더블클릭: 보고 있는 탭이 재생 탭이 된다
pub fn play(i: usize) {
    if !viewing_play() {
        save_playlist();
        load_into_mpv(VIEW.get());
        save_cfg(&cfg());
    }
    mpv_cmd("set", &["pause", "no"]);
    mpv_cmd("playlist-play-index", &[&i.to_string()]);
}

/// 탐색기·열기 창에서 연 파일은 항상 첫 번째(기본) 탭에 넣는다
pub fn to_default() {
    if LOADED.get() {
        save_playlist();
    }
    PLAY.set(0);
    VIEW.set(0);
    LOADED.set(true);
    changed();
}

fn changed() {
    LIST_SEL.with(|c| c.set(-1));
    LIST_SCROLL.with(|c| c.set(0));
    LIST_DIRTY.with(|c| c.set(true));
    LIST_FOLLOW.with(|c| c.set(true));
    poke();
}

pub fn select(i: usize) {
    save_playlist();
    VIEW.set(i);
    changed();
    save_cfg(&cfg());
}

/// 탭 버튼 사이 간격
fn tab_gap(dpi: u32) -> i32 {
    sc(3, dpi)
}

/// 탭마다 이름 길이에 맞춘 버튼 폭
fn tab_widths(dpi: u32) -> Vec<i32> {
    let names: Vec<String> = TABS.with(|t| t.borrow().iter().map(|t| t.name.clone()).collect());
    unsafe {
        let font = mkfont(sc(12, dpi), 400);
        let hdc = GetDC(HWND::default());
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let text_w = |text: &str| {
            let buf: Vec<u16> = text.encode_utf16().collect();
            let mut sz = windows::Win32::Foundation::SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, &buf, &mut sz);
            sz.cx
        };
        // 글자 양옆 여백(5 + 5)과, 반올림 때문에 잘리지 않도록 1
        let extra = 2 * sc(5, dpi) + 1;
        let (min, max) = (sc(36, dpi), text_w("가가가가가가가가") + extra);
        let v = names.iter().map(|n| (text_w(n) + extra).clamp(min, max.max(min))).collect();
        SelectObject(hdc, old);
        ReleaseDC(HWND::default(), hdc);
        let _ = DeleteObject(HGDIOBJ(font.0));
        v
    }
}

/// 탭 줄의 배치
struct Strip {
    widths: Vec<i32>,
    x0: i32, // 첫 탭의 x
    room: i32, // 탭을 놓을 수 있는 폭
    over: bool, // 넘침 여부
    max_first: usize, // 마지막 탭까지 보이는 가장 앞의 첫 탭
}

fn strip(w: i32, dpi: u32) -> Strip {
    let widths = tab_widths(dpi);
    let gap = tab_gap(dpi);
    let total: i32 = widths.iter().map(|&t| t + gap).sum();
    let (x0, room) = (sc(8, dpi), w - sc(36, dpi) - sc(8, dpi));
    if total - gap <= room {
        return Strip { widths, x0, room, over: false, max_first: 0 };
    }
    let (x0, room) = (sc(26, dpi), w - sc(56, dpi) - sc(26, dpi));
    let mut max_first = widths.len().saturating_sub(1);
    let mut used = widths.last().copied().unwrap_or(0);
    while max_first > 0 && used + gap + widths[max_first - 1] <= room {
        max_first -= 1;
        used += gap + widths[max_first];
    }
    Strip { widths, x0, room, over: true, max_first }
}

/// 보이는 탭들과 + 버튼의 위치
pub fn rects(w: i32, dpi: u32) -> (Vec<(usize, RECT)>, RECT) {
    let st = strip(w, dpi);
    let first = FIRST.get().min(st.max_first);
    let (y0, y1) = (sc(36, dpi), sc(60, dpi));
    let mut v: Vec<(usize, RECT)> = Vec::new();
    let mut x = st.x0;
    for (i, &tw) in st.widths.iter().enumerate().skip(first) {
        if !v.is_empty() && x + tw > st.x0 + st.room {
            break;
        }
        v.push((i, rect(x, y0, x + tw, y1)));
        x += tw + tab_gap(dpi);
    }
    let px = w - sc(32, dpi);
    (v, rect(px, y0 + sc(2, dpi), px + sc(20, dpi), y1 - sc(2, dpi)))
}

/// 좌우 이동 버튼 [(왼쪽, 누를 수 있는지), (오른쪽, 누를 수 있는지)]. 탭이 모두 보이면 None
pub fn arrows(w: i32, dpi: u32) -> Option<[(RECT, bool); 2]> {
    let st = strip(w, dpi);
    if !st.over {
        return None;
    }
    let first = FIRST.get().min(st.max_first);
    let (y0, y1) = (sc(36, dpi), sc(60, dpi));
    let left = rect(sc(8, dpi), y0, sc(24, dpi), y1);
    let right = rect(w - sc(54, dpi), y0, w - sc(38, dpi), y1);
    Some([(left, first > 0), (right, first < st.max_first)])
}

pub fn wheel(up: bool, w: i32, dpi: u32) {
    let max = strip(w, dpi).max_first;
    let f = FIRST.get().min(max);
    FIRST.set(if up { f.saturating_sub(1) } else { (f + 1).min(max) });
}

fn modal<R>(f: impl FnOnce() -> R) -> R {
    st(|s| s.modal = true);
    let r = f();
    st(|s| s.modal = false);
    poke();
    r
}

pub fn add() {
    let Some((name, folder)) = modal(|| unsafe { settings::ask_name(get().main, "새 재생 목록", "", true) }) else { return };
    let mut files = Vec::new();
    if folder {
        if let Some(d) = modal(|| unsafe { pick_list_folder(get().main) }) {
            files = list_videos(Path::new(&d));
        }
    }
    save_playlist();
    let i = TABS.with(|t| {
        let mut t = t.borrow_mut();
        t.push(Tab { name, files });
        t.len() - 1
    });
    FIRST.set(i);
    select(i);
}

pub fn rename(i: usize) {
    let old = TABS.with(|t| t.borrow()[i].name.clone());
    if let Some((name, _)) = modal(|| unsafe { settings::ask_name(get().main, "재생 목록 이름 변경", &old, false) }) {
        TABS.with(|t| t.borrow_mut()[i].name = name);
        save_cfg(&cfg());
        let st = get();
        if !st.list.0.is_null() {
            unsafe { list_present(st.list) };
        }
    }
}

fn remove(i: usize) {
    if i == 0 {
        return;
    }
    let name = TABS.with(|t| t.borrow()[i].name.clone());
    let text = format!("\"{name}\" 재생 목록을 삭제할까요?\n실제 파일은 삭제되지 않습니다.");
    if !unsafe { settings::confirm(get().main, "재생 목록 삭제", &text, "삭제", "취소") } {
        return;
    }
    save_playlist();
    let (play, view) = (PLAY.get(), VIEW.get());
    TABS.with(|t| {
        t.borrow_mut().remove(i);
    });
    let shift = |v: usize| if v == i { 0 } else if v > i { v - 1 } else { v };
    VIEW.set(shift(view));
    if play == i {
        load_into_mpv(0); // 재생 중이던 탭을 지우면 재생을 멈춘다
    } else {
        PLAY.set(shift(play));
    }
    changed();
    save_cfg(&cfg());
}

pub unsafe fn menu(i: usize) {
    let main = get().main;
    let Ok(m) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(m, MF_STRING, 1, w!("이름 변경"));
    let _ = AppendMenuW(m, if i == 0 { MF_STRING | MF_GRAYED } else { MF_STRING }, 2, w!("삭제"));
    st(|s| s.menu_open = true);
    let _ = SetForegroundWindow(main);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let c = TrackPopupMenu(m, TPM_RETURNCMD, pt.x, pt.y, 0, main, None).0;
    st(|s| s.menu_open = false);
    let _ = DestroyMenu(m);
    poke();
    match c {
        1 => rename(i),
        2 => remove(i),
        _ => {}
    }
}
