// 구성 요소 창 두 개: 다운로드, 선택, 삭제, 진행률 - "자막 생성·번역 구성 요소": 윗줄 분류, 아랫줄 탭

use super::*;
use crate::comp::{self, Fit, Item, Kind, State, ITEMS};
use crate::translate;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL};

const W: i32 = 680;
const H: i32 = 640;
const M: i32 = 20;
const TAB_Y: i32 = 50;
const TAB_H: i32 = 30;
/// 탭 버튼 사이 간격(설정창 하위 탭과 같음)
const TAB_GAP: i32 = 4;
/// 윗줄(분류)과 아랫줄(엔진·모델·FFmpeg)의 높이 위치
const GROUP_Y: i32 = 44;
/// 윗줄과 아랫줄을 나누는 가로 구분선
const LINE_Y: i32 = 80;
const SUB_Y: i32 = 86;
/// 항목 카드: 8개(Whisper 모델 탭)가 창 높이를 늘리지 않고 들어가도록 설정창 카드보다 조금 낮게
const CARD_H: i32 = ROW_H - 2;
const ITEM_H: i32 = CARD_H + 6;
const FOOT_H: i32 = 76;
const BTN_W: i32 = 84;
const BTN_H: i32 = 28;
const TIMER: usize = 1;
/// 분류: Transcribe 생성(권장), Whisper 생성, 자막 번역
const GROUPS: [&str; 3] = ["자막 생성 · Transcribe (권장)", "자막 생성 · Whisper", "자막 번역"];
const GRP_T2: usize = 0;
const GRP_WHISPER: usize = 1;
const GRP_TR: usize = 2;
/// 분류마다 같은 아랫줄 탭
const SUBS: [&str; 3] = ["엔진", "모델", "FFmpeg"];
const SUB_ENGINE: usize = 0;
const SUB_MODEL: usize = 1;
const SUB_FFMPEG: usize = 2;
const TAB_YT: usize = 9;
/// 창 종류(GWLP_USERDATA 와 상태 배열의 번호)
const WIN_SUB: usize = 0;
const WIN_YT: usize = 1;
const FFMPEG_SITE: &str = "https://www.gyan.dev/ffmpeg/builds/";
/// 탭별 다운로드 사이트(탭 번호 순서, 마지막은 YouTube 창)
const SITES: [&str; 10] = [
    "https://github.com/CrispStrobe/CrispASR/releases",
    "https://huggingface.co/cstr/cohere-transcribe-2.0-GGUF",
    FFMPEG_SITE,
    "https://github.com/ggml-org/whisper.cpp/releases",
    "https://huggingface.co/ggerganov/whisper.cpp/tree/main",
    FFMPEG_SITE,
    "https://github.com/ggml-org/llama.cpp/releases",
    "https://huggingface.co/collections/tencent/hy-mt3",
    FFMPEG_SITE,
    "https://github.com/yt-dlp/yt-dlp/releases",
];

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Group(usize),
    Tab(usize),
    Get(usize),
    Cancel(usize),
    Use(usize),
    Delete(usize),
    Folder,
    Site,
    Close,
}

#[derive(Clone, Copy)]
struct Comp {
    hwnd: HWND,
    tab: usize,
    hover: Option<Act>,
    /// 마우스가 올라가 있는 항목 카드(위에서부터의 순서)
    row: Option<usize>,
    down: Option<Act>,
    tracking: bool,
}

const EMPTY: Comp = Comp { hwnd: HWND(std::ptr::null_mut()), tab: 0, hover: None, row: None, down: None, tracking: false };

thread_local! {
    static COMPS: [Cell<Comp>; 2] = const { [Cell::new(EMPTY), Cell::new(EMPTY)] };
    /// 창마다 마지막으로 그린 상태(바뀌었을 때만 다시 그린다)
    static SEEN: RefCell<[String; 2]> = RefCell::new(Default::default());
}

fn get_c(w: usize) -> Comp {
    COMPS.with(|c| c[w].get())
}

fn set_c(w: usize, f: impl FnOnce(&mut Comp)) {
    COMPS.with(|c| {
        let mut v = c[w].get();
        f(&mut v);
        c[w].set(v);
    });
}

/// 항목 카드가 시작하는 높이(YouTube 창은 탭이 없다)
fn list_y(tab: usize) -> i32 {
    if tab == TAB_YT { TAB_Y } else { SUB_Y + TAB_H + 4 }
}

/// 창 너비: YouTube 구성 요소 창은 자막 구성 요소 창보다 10%씩 두 번 줄인 81%
fn width(tab: usize) -> i32 {
    if tab == TAB_YT { W * 81 / 100 } else { W }
}

/// 창 내용 높이(YouTube 창은 항목 수에 맞춘다)
fn height(tab: usize) -> i32 {
    if tab == TAB_YT { list_y(tab) + tab_items(tab).count() as i32 * ITEM_H + FOOT_H + 8 } else { H }
}

/// 이 창의 종류
unsafe fn win_of(hwnd: HWND) -> usize {
    (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize).min(WIN_YT)
}

/// 이 항목을 그 탭에 보여 주는가
fn in_tab(k: Kind, tab: usize) -> bool {
    let at = |group: usize, sub: usize| tab == group * 3 + sub;
    match k {
        Kind::T2Engine => at(GRP_T2, SUB_ENGINE),
        Kind::T2Model => at(GRP_T2, SUB_MODEL),
        Kind::Engine => at(GRP_WHISPER, SUB_ENGINE),
        Kind::Model | Kind::Vad => at(GRP_WHISPER, SUB_MODEL),
        Kind::LlmEngine | Kind::LlmRuntime => at(GRP_TR, SUB_ENGINE),
        Kind::LlmModel => at(GRP_TR, SUB_MODEL),
        Kind::Ffmpeg => tab != TAB_YT && tab % 3 == SUB_FFMPEG,
        Kind::Ytdlp | Kind::Deno => tab == TAB_YT,
    }
}

/// 지금 자막 생성에 실제로 쓰이는 항목인가
fn in_use(it: &Item) -> bool {
    match it.kind {
        Kind::Engine => subgen::whisper_path().is_some_and(|p| p == comp::target(it)),
        Kind::Model => subgen::selected_file().is_some_and(|f| f.eq_ignore_ascii_case(it.key)),
        Kind::Vad => subgen::settings().vad,
        Kind::Ffmpeg => subgen::ffmpeg_path().is_some_and(|p| p == comp::target(it)),
        Kind::Ytdlp | Kind::Deno => false,
        Kind::LlmEngine => translate::engine().is_some_and(|x| x.key == it.key),
        Kind::LlmModel => translate::model().is_some_and(|x| x.key == it.key),
        Kind::LlmRuntime => translate::engine().is_some_and(|x| x.key == "cuda"),
        Kind::T2Engine => subgen::t2_engine_path().is_some_and(|p| p == comp::target(it)),
        Kind::T2Model => subgen::t2_selected(it.kind).is_some_and(|x| x.key == it.key),
    }
}

/// 설치되어 있는가(모델은 이전에 쓰던 폴더에 있는 것도 인정)
fn present(it: &Item) -> bool {
    comp::installed(it) || (it.kind == Kind::Model && subgen::list_models().iter().any(|m| m.file.eq_ignore_ascii_case(it.key)))
}

fn mb(b: u64) -> String {
    let m = b as f64 / 1_048_576.0;
    if m < 10.0 { format!("{m:.1} MB") } else { format!("{m:.0} MB") }
}

/// 항목의 둘째 줄: (글, 강조: 0 보통 / 1 진행·사용 / 2 오류)
fn status(i: usize, it: &Item) -> (String, u8) {
    match comp::state(i) {
        State::Loading(got, total, speed) => {
            let pct = if total > 0 { got * 100 / total } else { 0 };
            let mut t = format!("{pct}%  ·  {} / {}", mb(got), mb(total));
            if speed > 0 {
                let left = total.saturating_sub(got) / speed;
                t += &format!("  ·  {}/초  ·  약 {}", mb(speed), if left >= 60 { format!("{}분 {}초", left / 60, left % 60) } else { format!("{left}초") });
            }
            (t, 1)
        }
        State::Verifying(p) => (format!("받은 파일 검사 중 {p}%"), 1),
        State::Extracting => ("압축 푸는 중…".to_string(), 1),
        State::Failed(e) => (e, 2),
        State::Idle => {
            let mut base = format!("{}  ·  {}", it.desc, mb(it.bytes));
            let mut tone = 0;
            if it.kind == Kind::LlmModel {
                let (label, t) = match comp::model_fit(it) {
                    Fit::Best => ("내 PC 권장", 1),
                    Fit::Light => ("가벼움", 0),
                    Fit::Shared => ("일반 메모리 함께 사용 (느림)", 0),
                    Fit::No => ("메모리 부족으로 실행 어려움", 2),
                };
                base = format!("{label}  ·  {base}");
                tone = t;
            }
            if present(it) {
                let used = in_use(it);
                (format!("{}  ·  {base}", if used { "사용 중" } else { "설치됨" }), u8::from(used))
            } else if it.kind == Kind::Ffmpeg && subgen::ffmpeg_path().is_some() {
                (format!("다른 위치의 ffmpeg 사용 중  ·  {base}"), 1)
            } else {
                (base, tone)
            }
        }
    }
}

/// 항목의 버튼(왼쪽부터)
fn buttons(i: usize, it: &Item) -> Vec<(Act, &'static str, bool)> {
    match comp::state(i) {
        s if s.busy() => vec![(Act::Cancel(i), "취소", false)],
        State::Failed(_) => vec![(Act::Get(i), "다시 받기", true)],
        _ => {
            if !present(it) {
                return vec![(Act::Get(i), "다운로드", true)];
            }
            let mut v = Vec::new();
            if matches!(it.kind, Kind::Engine | Kind::Model | Kind::LlmEngine | Kind::LlmModel | Kind::T2Engine | Kind::T2Model) && !in_use(it) {
                v.push((Act::Use(i), "사용", false));
            }
            if matches!(it.kind, Kind::Ytdlp | Kind::Deno) && comp::installed(it) {
                v.push((Act::Get(i), "업데이트", false));
            }
            if comp::installed(it) {
                v.push((Act::Delete(i), "삭제", false));
            }
            v
        }
    }
}

fn tab_items(tab: usize) -> impl Iterator<Item = (usize, &'static Item)> {
    ITEMS.iter().enumerate().filter(move |(_, it)| in_tab(it.kind, tab))
}

/// 탭 버튼의 (왼쪽, 오른쪽) 위치
fn tab_span(k: usize) -> (i32, i32) {
    let usable = W - 2 * M + TAB_GAP;
    let at = |i: usize| M + usable * i as i32 / 3;
    (at(k), at(k + 1) - TAB_GAP)
}

/// 이 창의 글꼴
unsafe fn comp_font(px: i32, weight: i32) -> HFONT {
    CreateFontW(
        -px, 0, 0, 0, weight, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        0,
        w!("Segoe UI"),
    )
}

/// 누를 수 있는 곳 전부: (위치, 동작, 글자, 강조색)
fn layout(tab: usize, d: u32) -> Vec<(RECT, Act, &'static str, bool)> {
    let s = |v| sc(v, d);
    let mut out = Vec::new();
    let h = height(tab);
    if tab != TAB_YT {
        for (k, name) in GROUPS.iter().enumerate() {
            let (l, r) = tab_span(k);
            out.push((rect(s(l), s(GROUP_Y), s(r), s(GROUP_Y + TAB_H)), Act::Group(k), *name, k == tab / 3));
        }
        for (k, name) in SUBS.iter().enumerate() {
            let (l, r) = tab_span(k);
            let t = tab / 3 * 3 + k;
            out.push((rect(s(l), s(SUB_Y), s(r), s(SUB_Y + TAB_H)), Act::Tab(t), *name, t == tab));
        }
    }
    for (row, (i, it)) in tab_items(tab).enumerate() {
        let y = list_y(tab) + row as i32 * ITEM_H + (CARD_H - BTN_H) / 2;
        let mut right = width(tab) - M - 16;
        for (act, label, primary) in buttons(i, it).into_iter().rev() {
            out.push((rect(s(right - BTN_W), s(y), s(right), s(y + BTN_H)), act, label, primary));
            right -= BTN_W + 6;
        }
    }
    let y = h - 14 - BTN_H;
    out.push((rect(s(width(tab) - M - BTN_W), s(y), s(width(tab) - M), s(y + BTN_H)), Act::Close, "닫기", false));
    out.push((rect(s(width(tab) - M - 2 * BTN_W - 26), s(y), s(width(tab) - M - BTN_W - 6), s(y + BTN_H)), Act::Folder, "폴더 열기", false));
    out.push((rect(s(width(tab) - M - 3 * BTN_W - 32), s(y), s(width(tab) - M - 2 * BTN_W - 32), s(y + BTN_H)), Act::Site, "사이트 열기", false));
    out
}

fn card_rect(tab: usize, row: usize, d: u32) -> RECT {
    let y = list_y(tab) + row as i32 * ITEM_H;
    rect(sc(M, d), sc(y, d), sc(width(tab) - M, d), sc(y + CARD_H, d))
}

/// 설정창의 옵션 카드와 같은 모양: 둥근 모서리(반지름 6) + 1px 테두리
pub(super) unsafe fn card_shape(hdc: HDC, b: &RECT, fill: COLORREF, line: COLORREF, bg: COLORREF, dpi: u32) {
    let dst = rect(b.left - 1, b.top - 1, b.right + 1, b.bottom + 1);
    let k = AA_K;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (k, k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 6 * dpi as i32 * k / 96;
        fill_round(mem, l, t, r - 1, bt - 1, rad, line);
        fill_round(mem, l + k, t + k, r - 1 - k, bt - 1 - k, rad - k, fill);
    });
}

/// 윗줄 분류 버튼: 일반 버튼과 같은 모양(모서리 4 + 1px 테두리)
unsafe fn group_shape(hdc: HDC, b: &RECT, fill: COLORREF, line: COLORREF, bg: COLORREF, dpi: u32) {
    let dst = rect(b.left - 1, b.top - 1, b.right + 1, b.bottom + 1);
    let k = AA_K;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (k, k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 4 * dpi as i32 * k / 96;
        fill_round(mem, l, t, r - 1, bt - 1, rad, line);
        fill_round(mem, l + k, t + k, r - 1 - k, bt - 1 - k, rad - k, fill);
    });
}

/// 창 아래쪽의 준비 상태
fn summary(tab: usize) -> (String, bool) {
    let mut miss = Vec::new();
    if tab != TAB_YT && tab / 3 == GRP_TR {
        let has = |k: Kind, key: Option<&str>| ITEMS.iter().any(|x| x.kind == k && key.is_none_or(|v| x.key == v) && comp::installed(x));
        let cuda = has(Kind::LlmEngine, Some("cuda")) && has(Kind::LlmRuntime, None);
        if !cuda && !has(Kind::LlmEngine, Some("vulkan")) {
            miss.push(if has(Kind::LlmEngine, Some("cuda")) { "CUDA 런타임" } else { "번역 엔진" });
        }
        if !has(Kind::LlmModel, None) {
            miss.push("번역 모델");
        }
        return if miss.is_empty() {
            ("준비 완료: 생성한 자막을 번역할 수 있습니다.".to_string(), false)
        } else {
            (format!("아직 필요한 항목: {}", miss.join(", ")), true)
        };
    }
    if tab != TAB_YT && tab / 3 == GRP_T2 {
        if subgen::t2_engine_path().is_none() {
            miss.push("엔진");
        }
        if subgen::t2_selected(Kind::T2Model).is_none() {
            miss.push("모델");
        }
        if subgen::ffmpeg_path().is_none() {
            miss.push("ffmpeg");
        }
        return if miss.is_empty() {
            ("준비 완료: 자막을 생성할 수 있습니다.".to_string(), false)
        } else {
            (format!("아직 필요한 항목: {}", miss.join(", ")), true)
        };
    }
    if tab == TAB_YT {
        if !crate::ytdl::has_ytdlp() {
            miss.push("yt-dlp");
        }
        if !crate::ytdl::has_deno() {
            miss.push("deno");
        }
        return if miss.is_empty() {
            ("준비 완료: YouTube 주소를 열 수 있습니다.".to_string(), false)
        } else {
            (format!("아직 필요한 항목: {}", miss.join(", ")), true)
        };
    }
    if subgen::whisper_path().is_none() {
        miss.push("엔진");
    }
    if subgen::selected_file().is_none() {
        miss.push("모델");
    }
    if subgen::ffmpeg_path().is_none() {
        miss.push("ffmpeg");
    }
    if miss.is_empty() {
        ("준비 완료: 자막을 생성할 수 있습니다.".to_string(), false)
    } else {
        (format!("아직 필요한 항목: {}", miss.join(", ")), true)
    }
}

/// whisper 공식 빌드가 필요로 하는 Visual C++ 런타임이 있는가
fn vc_runtime_ok() -> bool {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let sys = std::path::Path::new(&root).join("System32");
    ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll", "vcomp140.dll"].iter().all(|f| sys.join(f).is_file())
}

fn snapshot() -> String {
    let states: Vec<String> = (0..ITEMS.len()).map(|i| format!("{:?}{}", comp::state(i), comp::installed(&ITEMS[i]))).collect();
    let s = subgen::settings();
    format!("{}|{}|{}|{}|{}|{}|{}|{}|{:?}", states.join(","), s.engine, s.model, s.whisper, s.vad, s.t2_engine, s.t2_model, translate::ini_lines(), subgen::t2_engine_path())
}

fn base_title(w: usize) -> &'static str {
    if w == WIN_YT { "YouTube 구성 요소" } else { "구성 요소 관리" }
}

/// 창 하나가 지금 알릴 진행 상황
#[derive(Clone, Copy)]
enum Progress {
    /// 받는 중(받은 크기, 전체 크기)
    Loading(u64, u64),
    Verifying(u8),
    Extracting,
    Failed,
}

fn progress(w: usize) -> Option<Progress> {
    let (mut got, mut total) = (0u64, 0u64);
    let (mut verify, mut extract, mut failed) = (None, false, false);
    for (i, _) in ITEMS.iter().enumerate().filter(|(_, it)| matches!(it.kind, Kind::Ytdlp | Kind::Deno) == (w == WIN_YT)) {
        match comp::state(i) {
            State::Loading(g, t, _) => {
                got += g;
                total += t;
            }
            State::Verifying(p) => verify = Some(p),
            State::Extracting => extract = true,
            State::Failed(_) => failed = true,
            State::Idle => {}
        }
    }
    if total > 0 {
        Some(Progress::Loading(got.min(total), total))
    } else if let Some(p) = verify {
        Some(Progress::Verifying(p))
    } else if extract {
        Some(Progress::Extracting)
    } else {
        failed.then_some(Progress::Failed)
    }
}

/// 최소화한 동안 제목에 붙일 글
fn progress_text(p: Progress) -> String {
    match p {
        Progress::Loading(got, total) => format!("{}%", got * 100 / total),
        Progress::Verifying(p) => format!("검사 중 {p}%"),
        Progress::Extracting => "압축 푸는 중".to_string(),
        Progress::Failed => "다운로드 실패".to_string(),
    }
}

/// 작업 표시줄 아이콘의 진행 막대(MD 플레이어와 하나로 묶여 있어도 보인다)
unsafe fn update_taskbar(hwnd: HWND, w: usize) {
    thread_local! {
        static LIST: std::cell::OnceCell<Option<ITaskbarList3>> = const { std::cell::OnceCell::new() };
    }
    let list = LIST.with(|c| {
        c.get_or_init(|| {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
            list.HrInit().ok()?;
            Some(list)
        })
        .clone()
    });
    let Some(list) = list else { return };
    let (state, value) = match progress(w) {
        Some(Progress::Loading(got, total)) => (TBPF_NORMAL, Some((got, total))),
        Some(Progress::Verifying(p)) => (TBPF_NORMAL, Some((u64::from(p), 100))),
        Some(Progress::Extracting) => (TBPF_INDETERMINATE, None),
        // 빨간 막대는 값이 있어야 보인다
        Some(Progress::Failed) => (TBPF_ERROR, Some((1, 1))),
        None => (TBPF_NOPROGRESS, None),
    };
    let _ = list.SetProgressState(hwnd, state);
    if let Some((done, all)) = value {
        let _ = list.SetProgressValue(hwnd, done, all);
    }
}

/// 제목 표시줄(작업 표시줄) 글자를 맞춘다
unsafe fn update_title(hwnd: HWND, w: usize) {
    let title = match progress(w).filter(|_| IsIconic(hwnd).as_bool()) {
        Some(p) => format!("{} - {}", progress_text(p), base_title(w)),
        None => base_title(w).to_string(),
    };
    let mut now = [0u16; 128];
    let n = GetWindowTextW(hwnd, &mut now).max(0) as usize;
    if String::from_utf16_lossy(&now[..n]) != title {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(title));
    }
}

unsafe fn paint(hwnd: HWND) {
    let c = get_c(win_of(hwnd));
    paint_buffered(hwnd, |hdc, rc| {
        let d = GetDpiForWindow(hwnd).max(96);
        let s = |v| sc(v, d);
        let p = pal(app_dark());
        let warn = if app_dark() { rgb(255, 153, 164) } else { rgb(196, 43, 28) };
        fill_rect(hdc, &rc, p.bg);
        let mf = s(12);
        let f_title = comp_font((mf * 115 + 50) / 100, 600);
        let f_name = comp_font(mf, 400);
        let f = comp_font((mf * 9 + 5) / 10, 400);
        let line = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
        draw_text(hdc, f_title, if c.tab == TAB_YT { "YouTube 구성 요소" } else { "자막 생성 · 번역 구성 요소" }, &rect(s(M), s(14), s(width(c.tab) - M), s(40)), p.text, line);

        if c.tab != TAB_YT {
            let note = match c.tab / 3 {
                GRP_T2 => "한국어·영어 등 14개 언어를 지원합니다.",
                GRP_WHISPER => "Transcribe가 지원하지 않는 언어를 인식할 때 씁니다.",
                _ => "만든 자막이나 영상의 자막을 번역합니다.",
            };
            draw_text(hdc, f, note, &rect(s(270), s(18), s(W - M), s(38)), p.sub, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        }

        if c.tab != TAB_YT {
            fill_rect(hdc, &rect(s(M), s(LINE_Y), s(W - M), s(LINE_Y) + s(1).max(1)), p.line);
        }

        let items = layout(c.tab, d);
        for (row, (i, it)) in tab_items(c.tab).enumerate() {
            let y = list_y(c.tab) + row as i32 * ITEM_H;
            let card = card_rect(c.tab, row, d);
            card_shape(hdc, &card, if c.row == Some(row) { p.card_hot } else { p.card }, p.line, p.bg, d);
            let left = items.iter().filter(|(r, ..)| r.top >= card.top && r.bottom <= card.bottom).map(|(r, ..)| r.left).min().unwrap_or(card.right);
            let right = left - s(8);
            let (text, tone) = status(i, it);
            draw_text(hdc, f_name, it.name, &rect(s(M + 16), s(y + 6), right, s(y + 26)), p.text, line);
            let color = match tone {
                1 => p.accent,
                2 => warn,
                _ => p.sub,
            };
            draw_text(hdc, f, &text, &rect(s(M + 16), s(y + 26), right, s(y + 44)), color, line);
            let ratio = match comp::state(i) {
                State::Loading(got, total, _) if total > 0 => Some(got as f64 / total as f64),
                State::Verifying(v) => Some(f64::from(v) / 100.0),
                _ => None,
            };
            if let Some(q) = ratio {
                let bar = rect(s(M + 16), s(y + 45), right, s(y + 48));
                fill_rect(hdc, &bar, p.line);
                let w = (f64::from(bar.right - bar.left) * q.clamp(0.0, 1.0)) as i32;
                fill_rect(hdc, &rect(bar.left, bar.top, bar.left + w, bar.bottom), p.accent);
            }
        }

        if c.tab != TAB_YT && c.tab % 3 == SUB_FFMPEG {
            let y = list_y(c.tab) + ITEM_H + 4;
            draw_text(hdc, f, "자막 생성과 번역에서 함께 쓰이며 받거나 지우면 세 분류에 모두 반영됩니다.", &rect(s(M), s(y), s(W - M), s(y + 18)), p.sub, line);
            let need = if c.tab / 3 == GRP_TR {
                "영상안에 포함되어 있는 자막을 번역시 필요합니다."
            } else {
                "영상에서 소리를 뽑는 데 반드시 필요합니다."
            };
            draw_text(hdc, f, need, &rect(s(M), s(y + 20), s(W - M), s(y + 38)), p.sub, line);
        }

        let foot = height(c.tab) - FOOT_H;
        let (text, missing) = summary(c.tab);
        draw_text(hdc, f_name, &text, &rect(s(M), s(foot), s(width(c.tab) - M), s(foot + 22)), if missing { warn } else { p.accent }, line);
        if c.tab != TAB_YT && !vc_runtime_ok() {
            draw_text(hdc, f, "Microsoft Visual C++ 재배포 가능 패키지(x64)를 설치해야 엔진이 실행됩니다.", &rect(s(M), s(foot + 16), s(width(c.tab) - M), s(foot + 32)), warn, line);
        }
        let place = if c.tab == TAB_YT {
            "설치 위치: 프로그램 폴더의 ytdl 폴더".to_string()
        } else if c.tab % 3 == SUB_FFMPEG {
            "설치 위치: 프로그램 폴더의 whisper\\ffmpeg 폴더".to_string()
        } else if c.tab == GRP_TR * 3 + SUB_MODEL {
            let gb = |b: u64| if b == 0 { "알 수 없음".to_string() } else { format!("{:.0}GB", b as f64 / 1_073_741_824.0) };
            let (vram, ram) = comp::hardware();
            format!("내 PC: 그래픽 메모리 {} · 일반 메모리 {}", gb(vram), gb(ram))
        } else {
            let folder = match c.tab / 3 {
                GRP_T2 => "transcribe",
                GRP_WHISPER => "whisper",
                _ => "translate",
            };
            format!("설치 위치: 프로그램 폴더의 {folder} 폴더")
        };
        draw_text(hdc, f, &place, &rect(s(M), s(height(c.tab) - 14 - BTN_H), s(width(c.tab) - M - 3 * BTN_W - 42), s(height(c.tab) - 14)), p.sub, line);

        for (r, act, label, primary) in &items {
            if let Act::Group(_) = act {
                let hot = c.hover == Some(*act) && (c.down.is_none() || c.down == c.hover);
                let pressed = hot && c.down == Some(*act);
                let (fill, border) = if *primary {
                    let blue = if app_dark() { rgb(75, 143, 250) } else { rgb(47, 111, 224) };
                    (sub_tab_fill(true, hot, app_dark()), blue)
                } else {
                    (if pressed { p.btn_down } else if hot { p.btn_hot } else { p.btn }, p.btn_line)
                };
                group_shape(hdc, r, fill, border, p.bg, d);
                draw_text(hdc, f_name, label, r, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                continue;
            }
            if let Act::Tab(_) = act {
                draw_sub_tab(hdc, r, false, *primary || c.hover == Some(*act), app_dark(), d);
                draw_text(hdc, f_name, label, r, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                continue;
            }
            let hot = c.hover == Some(*act) && (c.down.is_none() || c.down == c.hover);
            let pressed = hot && c.down == Some(*act);
            let (fill, border, color) = if *primary {
                let a = if pressed { cf_mix(p.accent, p.bg, 20) } else if hot { cf_mix(p.accent, p.bg, 10) } else { p.accent };
                (a, a, p.on_accent)
            } else {
                (if pressed { p.btn_down } else if hot { p.btn_hot } else { p.btn }, p.btn_line, p.text)
            };
            let back = if matches!(act, Act::Get(_) | Act::Cancel(_) | Act::Use(_) | Act::Delete(_)) {
                let hot_card = c.row.is_some_and(|n| {
                    let cr = card_rect(c.tab, n, d);
                    r.top >= cr.top && r.bottom <= cr.bottom
                });
                if hot_card { p.card_hot } else { p.card }
            } else {
                p.bg
            };
            cf_shape(hdc, r, fill, border, None, back, d);
            draw_text(hdc, f_name, label, r, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
        for h in [f_title, f_name, f] {
            let _ = DeleteObject(HGDIOBJ(h.0));
        }
    });
}

unsafe fn hit(hwnd: HWND, x: i32, y: i32) -> Option<Act> {
    let d = GetDpiForWindow(hwnd).max(96);
    layout(get_c(win_of(hwnd)).tab, d).into_iter().find(|(r, ..)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(_, a, ..)| a)
}

unsafe fn row_at(hwnd: HWND, x: i32, y: i32) -> Option<usize> {
    let d = GetDpiForWindow(hwnd).max(96);
    let tab = get_c(win_of(hwnd)).tab;
    (0..tab_items(tab).count()).find(|&n| {
        let r = card_rect(tab, n, d);
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    })
}

unsafe fn redraw(hwnd: HWND) {
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe fn run(hwnd: HWND, act: Act) {
    let w = win_of(hwnd);
    match act {
        Act::Group(g) => set_c(w, |c| {
            c.tab = g * 3 + c.tab % 3;
            c.row = None;
        }),
        Act::Tab(t) => set_c(w, |c| {
            c.tab = t;
            c.row = None;
        }),
        Act::Get(i) => comp::start(i),
        Act::Cancel(i) => comp::cancel(i),
        Act::Use(i) => {
            let it = &ITEMS[i];
            match it.kind {
                Kind::Engine => subgen::set_engine(it.key),
                Kind::Model => subgen::set_model(it.key),
                Kind::LlmEngine | Kind::LlmModel => translate::choose(it),
                Kind::T2Engine | Kind::T2Model => subgen::set_t2(it),
                _ => {}
            }
            apply(|_| {});
        }
        Act::Delete(i) => {
            let it = &ITEMS[i];
            if subgen::progress_percent().is_some() {
                notify(hwnd, "구성 요소", "자막을 생성하는 중에는 지울 수 없습니다.");
            } else if translate::running() {
                notify(hwnd, "구성 요소", "자막을 번역하는 중에는 지울 수 없습니다.");
            } else if confirm(hwnd, "구성 요소", &format!("{} 을(를) 지울까요?", it.name), "삭제", "취소") {
                if let Err(e) = comp::remove(it) {
                    notify(hwnd, "구성 요소", &e);
                }
            }
        }
        Act::Folder => {
            let tab = get_c(w).tab;
            let dir = if tab == TAB_YT {
                crate::ytdl::dir()
            } else if tab % 3 == SUB_FFMPEG {
                comp::root()
            } else {
                match tab / 3 {
                    GRP_T2 => comp::t2_root(),
                    GRP_WHISPER => comp::root(),
                    _ => comp::llm_root(),
                }
            };
            let _ = std::fs::create_dir_all(&dir);
            let _ = windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(dir.to_string_lossy().as_ref()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
        Act::Site => {
            let url = HSTRING::from(SITES[get_c(w).tab.min(SITES.len() - 1)]);
            let _ = windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &url, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
        Act::Close => {
            let _ = DestroyWindow(hwnd);
            return;
        }
    }
    redraw(hwnd);
}

unsafe extern "system" fn comp_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let w = win_of(hwnd);
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            update_title(hwnd, w);
            LRESULT(0)
        }
        WM_TIMER => {
            update_title(hwnd, w);
            update_taskbar(hwnd, w);
            let now = snapshot();
            let changed = SEEN.with(|s| {
                let changed = s.borrow()[w] != now;
                if changed {
                    s.borrow_mut()[w] = now;
                }
                changed
            });
            if changed {
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let h = hit(hwnd, x, y);
            if !get_c(w).tracking {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                set_c(w, |c| c.tracking = true);
            }
            let row = row_at(hwnd, x, y);
            if h != get_c(w).hover || row != get_c(w).row {
                set_c(w, |c| {
                    c.hover = h;
                    c.row = row;
                });
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            set_c(w, |c| {
                c.tracking = false;
                c.hover = None;
                c.row = None;
            });
            redraw(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            let h = hit(hwnd, x, y);
            if h.is_some() {
                set_c(w, |c| {
                    c.down = h;
                    c.hover = h;
                });
                SetCapture(hwnd);
                redraw(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = get_c(w).down;
            let _ = ReleaseCapture();
            set_c(w, |c| c.down = None);
            redraw(hwnd);
            if let Some(a) = down {
                if hit(hwnd, x, y) == Some(a) {
                    run(hwnd, a);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            set_c(w, |c| c.down = None);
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
            let r = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER);
            set_c(w, |c| {
                c.hwnd = HWND::default();
                c.hover = None;
                c.row = None;
                c.down = None;
                c.tracking = false;
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// "YouTube 구성 요소" 창을 연다(이미 있으면 앞으로)
pub(crate) unsafe fn open_youtube(owner: HWND) {
    open_window(owner, WIN_YT, None);
}

/// "자막 자동 생성 구성 요소" 창을 연다(이미 있으면 앞으로)
pub(crate) unsafe fn open(owner: HWND) {
    open_window(owner, WIN_SUB, None);
}

/// 자막을 만들다가 파일이 없을 때: 쓰려던 인식 엔진의 분류를 연다
pub(crate) unsafe fn open_recog(owner: HWND, t2: bool) {
    open_window(owner, WIN_SUB, Some(if t2 { GRP_T2 } else { GRP_WHISPER }));
}

/// 번역에 필요한 파일이 없을 때: 번역 분류를 연다
pub(crate) unsafe fn open_translate(owner: HWND) {
    open_window(owner, WIN_SUB, Some(GRP_TR));
}

/// 분류를 처음 열 때 보여 줄 탭: 빠진 것이 있는 첫 탭
fn first_tab(group: usize) -> usize {
    let (engine, model, ffmpeg) = match group {
        GRP_T2 => (subgen::t2_engine_path().is_some(), subgen::t2_selected(Kind::T2Model).is_some(), subgen::ffmpeg_path().is_some()),
        GRP_WHISPER => (subgen::whisper_path().is_some(), subgen::selected_file().is_some(), subgen::ffmpeg_path().is_some()),
        // 번역에서 FFmpeg 는 필요할 때만 쓰므로 먼저 보여 주지 않는다
        _ => (translate::engine().is_some(), translate::model().is_some(), true),
    };
    let sub = if !engine {
        SUB_ENGINE
    } else if !model {
        SUB_MODEL
    } else if !ffmpeg {
        SUB_FFMPEG
    } else {
        SUB_ENGINE
    };
    group * 3 + sub
}

unsafe fn open_window(owner: HWND, w: usize, group: Option<usize>) {
    let cur = get_c(w).hwnd;
    if !cur.0.is_null() && IsWindow(cur).as_bool() {
        if let Some(g) = group {
            set_c(w, |c| {
                c.tab = first_tab(g);
                c.row = None;
            });
            redraw(cur);
        }
        let _ = ShowWindow(cur, SW_RESTORE);
        let _ = SetForegroundWindow(cur);
        return;
    }
    let Ok(module) = GetModuleHandleW(None) else { return };
    let hinst: HINSTANCE = module.into();
    let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
    register(hinst, w!("MpvPlayerComp"), Some(comp_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), icon);
    let dpi = GetDpiForWindow(owner).max(96);
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let topmost = (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0;
    let ex = if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let tab = if w == WIN_YT {
        TAB_YT
    } else {
        first_tab(group.unwrap_or(if subgen::settings().t2 { GRP_T2 } else { GRP_WHISPER }))
    };
    let mut rc = rect(0, 0, sc(width(tab), dpi), sc(height(tab), dpi));
    let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, dpi);
    let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
    let (work, mx, my) = cf_place(owner);
    let x = (mx - ww / 2).min(work.right - ww).max(work.left);
    let y = (my - wh / 2).min(work.bottom - wh).max(work.top);
    set_c(w, |c| c.tab = tab);
    let title = HSTRING::from(base_title(w));
    let Ok(hwnd) = CreateWindowExW(ex, w!("MpvPlayerComp"), &title, style, x, y, ww, wh, HWND::default(), None, hinst, None) else { return };
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, w as isize);
    set_c(w, |c| c.hwnd = hwnd);
    apply_dark_title(hwnd, app_dark());
    SetTimer(hwnd, TIMER, 200, None);
    show_without_flash(hwnd);
}
