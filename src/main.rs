#![windows_subsystem = "windows"]

mod logo;
mod comp;
mod explorer;
mod release;
mod settings;
mod snapshot;
mod subgen;
mod t2;
mod translate;
mod ytdl;
mod prefetch;
mod tabs;
mod skin;
mod bar_slim;
use skin::{ctl_bar_rect, ctl_items, ctl_min_w, paint_ctl_pass, seek_track, time_rect};

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use libmpv2::Mpv;
use windows::core::{w, HSTRING, PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmFlush, DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS, DwmIsCompositionEnabled, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_DWORD,
};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, SHChangeNotify, ShellExecuteW, HDROP, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::*;

// --- 상태

#[derive(Clone, Copy, PartialEq)]
enum Item {
    None,
    Seek,
    OpenIco,
    Play,
    Stop,
    Rewind,
    Forward,
    Prev,
    Next,
    Mute,
    Vol,
    Speed,
    Skin,
    List,
    Aspect,
    SizeReset,
    Cc,
    Settings,
    Full,
    Min,
    Max,
    Close,
    Drag,
}

#[derive(Clone, Copy, Default)]
struct Lay {
    client: RECT, // 화면 좌표
    top: RECT,
    ctl: RECT,
    video: RECT, // 영상이 나오는 영역
    list: RECT, // 재생 목록 카드(화면 좌표)
    list_ext: bool, // true: 창 오른쪽 바깥에 떨어져 뜸 / false: 공간이 부족해 창 안(영상 위)에 겹쳐 뜸
}

type Sig = (i64, i64, u8, i32, i32, u8, u8, i32, u8, u32, i64);

#[derive(Clone, Copy)]
struct St {
    main: HWND,
    shield: HWND,
    // 타이틀 바/컨트롤 바 창
    top: HWND,
    ctl: HWND,
    video: HWND, // mpv 가 영상을 그리는 자식 창(바 사이 영역에만 놓인다)
    list: HWND, // 재생 목록 패널(메인 창 안의 자식 창, 창 오른쪽에 붙는다)
    list_open: bool,
    list_grew: i32, // 패널을 열 때 창을 실제로 넓힌 폭(픽셀)
    lay: Lay,
    dpi: u32,

    dark: bool,
    fullscreen: bool,
    topmost: bool,
    modal: bool,
    menu_open: bool,

    // 재생 상태(주기적으로 mpv에서 읽어 옴)
    pos: f64,
    dur: f64,
    paused: bool,
    idle: bool,
    vol: f64,
    mute: bool,
    speed: f64,

    // 컨트롤 표시
    alpha: f32,
    applied: u8,
    talpha: f32, // 상단 타이틀 바 투명도(전체 화면에서는 컨트롤 바와 따로 움직인다)
    applied_top: u8,
    list_alpha: f32, // 재생 목록 창의 페이드(자동 숨김을 쓰지 않으면 늘 1)
    list_seen: Instant, // 재생 목록 창을 열었거나 그 위에 마우스가 마지막으로 있던 때
    ctl_shown: bool,
    top_shown: bool,
    last_move: Instant,
    last_cur: POINT,
    bar_seen: Instant, // 전체 화면에서 마우스가 컨트롤 바 영역에 마지막으로 있던 때(벗어난 뒤 자동 숨김 시간이 지나야 숨긴다)
    top_seen: Instant, // 전체 화면에서 마우스가 타이틀 바 영역에 마지막으로 있던 때
    mouse_at: Instant, // 창 위에서 마우스가 마지막으로 움직인 때(창 모드/최대화의 바 표시용
    sizing: bool, // 창을 끌어 옮기거나 크기를 조절하는 중
    cursor_hidden: bool,

    // 마우스 상호작용
    hover_top: Item,
    hover_ctl: Item,
    hover_x: i32,
    pressed: Item,
    drag: Item,
    drag_frac: f64,
    last_seek: Instant,

    // 영상 영역(보호 창) 클릭 처리
    shield_down: bool,
    shield_moved: bool,
    down_x: i32,
    down_y: i32,

    title_ver: u32,
    sig: Sig,
    tick: u32,

    // 재생 목록 / 구간 반복 / 이어보기
    plcount: i64,
    ab_a: f64,
    ab_b: f64,
    pending: f64,

    // 시크바 썸네일 창
    thumb: HWND,
    tip: HWND, // 버튼 설명(툴팁) 창
    thumb_key: i64,
    thumb_shown: bool,
    thumb_seen: u64,
}

impl St {
    fn new() -> Self {
        let null = HWND(std::ptr::null_mut());
        St {
            main: null,
            shield: null,
            top: null,
            ctl: null,
            video: null,
            list: null,
            list_open: false,
            list_grew: 0,
            lay: Lay::default(),
            dpi: 96,
            dark: true,
            fullscreen: false,
            topmost: false,
            modal: false,
            menu_open: false,
            pos: 0.0,
            dur: 0.0,
            paused: false,
            idle: true,
            vol: 100.0,
            mute: false,
            speed: 1.0,
            alpha: 0.0,
            applied: 0,
            talpha: 0.0,
            applied_top: 0,
            list_alpha: 1.0,
            list_seen: Instant::now(),
            ctl_shown: false,
            top_shown: false,
            last_move: Instant::now(),
            last_cur: POINT::default(),
            bar_seen: Instant::now().checked_sub(Duration::from_secs(3600)).unwrap_or_else(Instant::now),
            top_seen: Instant::now().checked_sub(Duration::from_secs(3600)).unwrap_or_else(Instant::now),
            mouse_at: Instant::now(),
            sizing: false,
            cursor_hidden: false,
            hover_top: Item::None,
            hover_ctl: Item::None,
            hover_x: 0,
            pressed: Item::None,
            drag: Item::None,
            drag_frac: 0.0,
            last_seek: Instant::now(),
            shield_down: false,
            shield_moved: false,
            down_x: 0,
            down_y: 0,
            title_ver: 0,
            sig: (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
            tick: 0,
            plcount: 0,
            ab_a: -1.0,
            ab_b: -1.0,
            pending: -1.0,
            thumb: null,
            tip: null,
            thumb_key: -1,
            thumb_shown: false,
            thumb_seen: 0,
        }
    }
}

thread_local! {
    static S: Cell<St> = Cell::new(St::new());
    static PLAYER: RefCell<Option<Mpv>> = RefCell::new(None);
    static SAVED_PLACEMENT: Cell<Option<WINDOWPLACEMENT>> = Cell::new(None);
    static TITLE: RefCell<String> = RefCell::new(String::from("MD_Player"));
    /// 타이틀 바 배지 글자(예: "4K HDR • 60fps")
    static VINFO: RefCell<String> = RefCell::new(String::new());
    /// 현재 영상의 챕터 시작 시간(초)
    static CHAPTERS: RefCell<Vec<f64>> = RefCell::new(Vec::new());
    static CFG: Cell<Cfg> = Cell::new(Cfg::default_cfg());
    static CUR_PATH: RefCell<String> = RefCell::new(String::new());
    static RESUME: RefCell<Vec<(String, f64)>> = RefCell::new(Vec::new());
    static PENDING_OPEN: RefCell<Vec<String>> = RefCell::new(Vec::new());
    /// 정지 버튼으로 멈춘 파일 경로
    static STOPPED_PATH: RefCell<String> = RefCell::new(String::new());
    /// 영상 크기를 알게 되면 창 크기를 맞춰야 하는 상태
    static FIT_PENDING: Cell<bool> = const { Cell::new(false) };
}

// --- 설정 파일·이어보기 기록·재생 목록(모두 MD_Player.ini) — 실행 파일 옆에 저장(포터블)

/// 재생 탭 설정
#[derive(Clone, Copy)]
struct Play {
    vol_remember: bool, // 마지막 볼륨 기억
    start_vol: i32, // 기억을 끄면 쓰는 시작 볼륨
    start_speed: u8, // SPEEDS 번호 (실행할 때의 배속)
    start_paused: bool, // 파일을 열면 멈춰 둠
    seek_key: i32, // ← → 키 이동 간격(초)
    skip_sec: i32, // 되감기·빨리 감기 버튼의 이동 간격(초)
    vol_step: i32, // 볼륨 단계(%)
    keep_open: bool, // 끝나면 마지막 화면 유지
    hr_seek: u8, // 0 자동, 1 정확하게, 2 빠르게
    loop_mode: u8, // 0 안 함, 1 한 파일, 2 목록 전체
    alang: u8, // 선호 오디오 언어 1순위: LANG_CODES 번호 (0 자동)
    slang: u8, // 선호 자막 언어 1순위
    alang2: u8, // 2·3순위 (0 없음)
    alang3: u8,
    slang2: u8,
    slang3: u8,
    sub_auto: u8, // 0 안 함, 1 같은 이름, 2 비슷한 이름, 3 모두
    audio_auto: u8,
}

impl Play {
    fn default_play() -> Play {
        Play {
            vol_remember: true,
            start_vol: 100,
            start_speed: 3,
            start_paused: false,
            seek_key: 5,
            skip_sec: 10,
            vol_step: 5,
            keep_open: true,
            hr_seek: 0,
            loop_mode: 0,
            alang: 0,
            slang: 0,
            alang2: 0,
            alang3: 0,
            slang2: 0,
            slang3: 0,
            sub_auto: 2,
            audio_auto: 0,
        }
    }
}

/// 영상 탭 설정(디코딩·렌더러)
#[derive(Clone, Copy)]
struct Video {
    hwdec_mode: u8, // HWDEC_MODES 번호 (하드웨어 디코딩을 켰을 때 쓰는 방식)
    vo: u8, // VO_NAMES 번호
    gpu_api: u8, // GPU_APIS 번호
    gpu_ctx: u8, // GPU_CTXS 번호
    profile: u8, // PROFILES 번호
    threads: u8, // THREADS 번호
    framedrop: u8, // FRAMEDROPS 번호
    fast: bool, // 빠른 디코딩(vd-lavc-fast)
    skip_loop: u8, // SKIP_LOOP 번호
}

impl Video {
    fn default_video() -> Video {
        Video { hwdec_mode: 0, vo: 0, gpu_api: 0, gpu_ctx: 0, profile: 0, threads: 0, framedrop: 0, fast: false, skip_loop: 0 }
    }
}

const HWDEC_MODES: [&str; 7] = ["auto-safe", "auto", "d3d11va", "d3d11va-copy", "nvdec", "nvdec-copy", "dxva2-copy"];
const VO_NAMES: [&str; 3] = ["", "gpu", "gpu-next"];
const GPU_APIS: [&str; 4] = ["", "d3d11", "vulkan", "opengl"];
const GPU_CTXS: [&str; 5] = ["", "d3d11", "winvk", "win", "angle"];
const PROFILES: [&str; 3] = ["", "fast", "high-quality"];
const THREADS: [i64; 9] = [0, 1, 2, 3, 4, 6, 8, 12, 16];
const FRAMEDROPS: [&str; 4] = ["vo", "no", "decoder", "decoder+vo"];
const SKIP_LOOP: [&str; 6] = ["default", "none", "nonref", "bidir", "nonkey", "all"];

// --- 화질·색 탭 설정 표 — 항목 하나를 한 줄로 등록한다
const K_VALS: u8 = 0; // vals[번호]를 mpv 값으로 쓴다
const K_FLAG: u8 = 1; // 0/1 -> no/yes
const K_INT: u8 = 2; // 숫자 그대로
const K_ZOOM: u8 = 3; // 100% = 0.0, 200% = 1.0 (log2)
const K_PCT: u8 = 4; // 퍼센트 -> 0.0~1.0
const K_NONE: u8 = 5; // 별도 처리(반전, 오디오 필터)
const K_MSEC: u8 = 6; // 밀리초 -> 초

struct QDef {
    key: &'static str,
    mpv: &'static str,
    def: i32,
    min: i32,
    max: i32,
    kind: u8,
    vals: &'static [&'static str],
}

const Q_SCALE: usize = 0;
const Q_CSCALE: usize = 1;
const Q_DSCALE: usize = 2;
const Q_TSCALE: usize = 3;
const Q_CORRECT_DS: usize = 4;
const Q_SIGMOID: usize = 5;
const Q_DEBAND: usize = 6;
const Q_DITHER: usize = 7;
const Q_DEINT: usize = 8;
const Q_VSYNC: usize = 9;
const Q_INTERP: usize = 10;
const Q_BRIGHT: usize = 11;
const Q_CONTRAST: usize = 12;
const Q_SAT: usize = 13;
const Q_GAMMA: usize = 14;
const Q_HUE: usize = 15;
const Q_LEVELS: usize = 16;
const Q_ASPECT: usize = 17;
const Q_ROTATE: usize = 18;
const Q_ZOOM: usize = 19;
const Q_PANSCAN: usize = 20;
const Q_HFLIP: usize = 21;
const Q_VFLIP: usize = 22;
const Q_PEAK_COMP: usize = 23;
const Q_TARGET_PEAK: usize = 24;
const Q_CS_HINT: usize = 25;
const Q_PIC_END: usize = 26; // 화질·색 탭 항목은 0..Q_PIC_END, 오디오 탭 항목은 Q_PIC_END..Q_COUNT
const Q_EXCL: usize = 26;
const Q_CHANNELS: usize = 27;
const Q_SAMPLERATE: usize = 28;
const Q_SPDIF: usize = 29;
const Q_AFALLBACK: usize = 30;
const Q_DOWNMIX: usize = 31;
const Q_VOLMAX: usize = 32;
const Q_ANORM: usize = 33;
const Q_COMP: usize = 34;
const Q_RGAIN: usize = 35;
const Q_EQ: usize = 36;
const Q_ADELAY: usize = 37;
const Q_PITCH: usize = 38;
const Q_GAPLESS: usize = 39;
const Q_ADISPLAY: usize = 40;
const Q_AUDIO_END: usize = 41; // 오디오 탭 항목은 Q_PIC_END..Q_AUDIO_END, 자막 탭 항목은 Q_AUDIO_END..Q_COUNT
const Q_SUB_VIS: usize = 41;
const Q_SUB_DELAY: usize = 42;
const Q_SEC_SUB: usize = 43;
const Q_SEC_POS: usize = 44;
const Q_SFONT: usize = 45;
const Q_SFSIZE: usize = 46;
const Q_SBOLD: usize = 47;
const Q_SITALIC: usize = 48;
const Q_SCOLOR: usize = 49;
const Q_SBCOLOR: usize = 50;
const Q_SBSIZE: usize = 51;
const Q_SSHADOW: usize = 52;
const Q_SBLUR: usize = 53;
const Q_SPOS: usize = 54;
const Q_SMARGIN_Y: usize = 55;
const Q_SMARGIN_X: usize = 56;
const Q_SSCALE: usize = 57;
const Q_SBYWIN: usize = 58;
const Q_SALIGN: usize = 59;
const Q_SJUSTIFY: usize = 60;
const Q_SASS: usize = 61;
const Q_SCODEPAGE: usize = 62;
const Q_SSDH: usize = 63;
const Q_SUB_END: usize = 64; // 자막 탭 항목은 Q_AUDIO_END..Q_SUB_END, 컨트롤 바·화면 탭 항목은 Q_SUB_END..Q_COUNT
const Q_CTL_PCT: usize = 64;
const Q_CTL_OPACITY: usize = 65;
const Q_CTL_HIDE: usize = 66;
const Q_CTL_PAUSE: usize = 67;
const Q_CLICK: usize = 68;
const Q_DBLCLICK: usize = 69;
const Q_WHEEL: usize = 70;
const Q_THEME: usize = 71;
const Q_SAVER: usize = 72;
const Q_CTL_END: usize = 73; // 컨트롤 바·화면 탭 항목은 Q_SUB_END..Q_CTL_END, 스크린샷 탭은 Q_CTL_END..Q_SHOT_END, 캐시·네트워크 탭은 Q_SHOT_END..Q_COUNT
const Q_SHOT_FMT: usize = 73;
const Q_SHOT_JPGQ: usize = 74;
const Q_SHOT_PNGC: usize = 75;
const Q_SHOT_MODE: usize = 76;
const Q_SHOT_TPL: usize = 77;
const Q_SHOT_HBD: usize = 78;
const Q_SHOT_END: usize = 79;
const Q_CACHE: usize = 79;
const Q_CACHE_SECS: usize = 80;
const Q_DMX_BYTES: usize = 81;
const Q_DMX_BACK: usize = 82;
const Q_DMX_AHEAD: usize = 83;
const Q_CACHE_PAUSE: usize = 84;
const Q_CACHE_DISK: usize = 85;
const Q_NET_TIMEOUT: usize = 86;
const Q_UA: usize = 87;
const Q_NET_END: usize = 88;
const Q_OSD_TIME: usize = 88;
const Q_OSD_FONT: usize = 89;
const Q_OSD_SIZE: usize = 90;
const Q_OSD_BOLD: usize = 91;
const Q_OSD_COLOR: usize = 92;
const Q_OSD_BCOLOR: usize = 93;
const Q_OSD_BSIZE: usize = 94;
const Q_OSD_END: usize = 95; // OSD 메시지 탭 항목은 Q_NET_END..Q_OSD_END, 고급 탭 항목은 Q_OSD_END..Q_COUNT
const Q_START_MODE: usize = 95; // 시작할 때 창 크기: 0 기본 창 크기, 1 이전 크기, 2 최대화, 3 전체 화면, 4 사용자 지정
/// 기본 창 크기(실제 픽셀)
const DEFAULT_WIN: (i32, i32) = (746, 497);
const Q_START_W: usize = 96; // 사용자 지정 창 가로(픽셀)
const Q_START_H: usize = 97; // 사용자 지정 창 세로(픽셀)
const Q_START_END: usize = 98; // 일반 탭의 시작 창 크기 항목은 Q_OSD_END..Q_START_END, 고급 탭 항목은 Q_START_END..Q_COUNT
const Q_LOG: usize = 98;
const Q_SCRIPTS: usize = 99;
const Q_ESC: usize = 100; // 일반 탭: 일반·최대화 창에서 Esc (0 동작 없음, 1 일시 정지 후 최소화)
const Q_YT_QUALITY: usize = 101; // YouTube 탭: 최대 화질
// 나중에 추가한 자막 탭 항목: 앞 번호를 밀지 않도록 끝에 둔다
const Q_SBLEND: usize = 102; // 자막을 영상에 합성
const Q_SINSIDE: usize = 103; // 자막을 영상 안쪽에 표시 (켬 = sub-use-margins=no)
const Q_LIST_POS: usize = 104; // 일반 탭: 재생 목록 위치 (0 자동, 1 항상 창 오른쪽, 2 항상 창 안)
const Q_LIST_HIDE: usize = 105; // 일반 탭: 창 안에 뜬 재생 목록 창 자동 숨김
const Q_SKIN: usize = 106; // 일반 탭 > 테마: 컨트롤 바 디자인 (0 플로팅 바, 1 플랫 바, 2 버튼 바)
const Q_WIN_FIX: usize = 107; // 컨트롤 바 탭: 창 모드·최대화에서 타이틀 바·컨트롤 바 고정(영상은 그 사이에 나온다)
const Q_COUNT: usize = 108;
/// 우클릭 "영상" 메뉴 선택 항목의 명령 번호 시작값(항목마다 20개씩)
const VIDEO_MENU_ID: usize = 100;
/// 우클릭 "오디오" 메뉴 설정 항목의 명령 번호 시작값(항목마다 100개씩)
const AUDIO_MENU_ID: usize = 20000;
/// 우클릭 "일반" 메뉴: 34000 + 일반 탭 행 번호 * 100 + 선택지 번호
const GENERAL_MENU_ID: usize = 34000;
/// 우클릭 "자막" 메뉴의 언어·표시 항목: 40000 + 자막 탭 행 번호 * 100 + 선택지 번호
const SUB_PREF_MENU_ID: usize = 40000;
/// 우클릭 "자막" -> "인식 언어" 메뉴: 50000 + subgen::LANGS 순서 번호
const WLANG_MENU_ID: usize = 50000;
/// 인식 언어 중 메뉴에 바로 보이는 앞쪽 항목 수(자동 감지·한국어·영어·일본어·중국어)
const WLANG_COMMON: usize = 5;
/// "그 외 언어" 메뉴의 묶음: (이름, 첫 초성 번호, 끝 초성 번호)
const WLANG_GROUPS: [(&str, u32, u32); 7] = [
    ("ㄱ ~ ㄷ", 0, 4), ("ㄹ ~ ㅁ", 5, 6), ("ㅂ", 7, 8), ("ㅅ", 9, 10), ("ㅇ", 11, 11), ("ㅈ ~ ㅌ", 12, 16), ("ㅍ ~ ㅎ", 17, 18),
];

/// 첫 글자의 한글 초성 번호(한글이 아니면 u32::MAX)
fn initial_index(text: &str) -> u32 {
    match text.chars().next() {
        Some(ch @ '가'..='힣') => (ch as u32 - '가' as u32) / 588,
        _ => u32::MAX,
    }
}

/// 스크린샷에 자막/OSD를 넣는 방식(mpv screenshot 명령 인자)
const SHOT_MODES: [&str; 3] = ["subtitles", "video", "window"];

/// 컨트롤 바가 자동으로 사라지기까지의 시간(밀리초)
const CTL_HIDE_MS: [u64; 7] = [1000, 1500, 2500, 4000, 6000, 10000, 500];

/// OSD 메시지가 화면에 머무는 시간(밀리초)
const OSD_MS: [i32; 7] = [500, 1000, 1500, 2000, 3000, 5000, 10000];

static Q_DEFS: [QDef; Q_COUNT] = [
    QDef { key: "q_scale", mpv: "scale", def: 0, min: 0, max: 4, kind: K_VALS, vals: &["bilinear", "spline36", "lanczos", "ewa_lanczos", "ewa_lanczossharp"] },
    QDef { key: "q_cscale", mpv: "cscale", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["bilinear", "spline36", "lanczos", "ewa_lanczos"] },
    QDef { key: "q_dscale", mpv: "dscale", def: 0, min: 0, max: 4, kind: K_VALS, vals: &["", "bilinear", "mitchell", "catmull_rom", "lanczos"] },
    QDef { key: "q_tscale", mpv: "tscale", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["oversample", "linear", "mitchell", "catmull_rom"] },
    QDef { key: "q_correct_ds", mpv: "correct-downscaling", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_sigmoid", mpv: "sigmoid-upscaling", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_deband", mpv: "deband", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_dither", mpv: "dither-depth", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["no", "auto", "8"] },
    QDef { key: "q_deint", mpv: "deinterlace", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_vsync", mpv: "video-sync", def: 0, min: 0, max: 1, kind: K_VALS, vals: &["audio", "display-resample"] },
    QDef { key: "q_interp", mpv: "interpolation", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_bright", mpv: "brightness", def: 0, min: -100, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_contrast", mpv: "contrast", def: 0, min: -100, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_sat", mpv: "saturation", def: 0, min: -100, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_gamma", mpv: "gamma", def: 0, min: -100, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_hue", mpv: "hue", def: 0, min: -100, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_levels", mpv: "video-output-levels", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["auto", "limited", "full"] },
    QDef { key: "q_aspect", mpv: "video-aspect-override", def: 0, min: 0, max: 5, kind: K_VALS, vals: &["-1", "16:9", "4:3", "21:9", "1:1", "2.35:1"] },
    QDef { key: "q_rotate", mpv: "video-rotate", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["0", "90", "180", "270"] },
    QDef { key: "q_zoom", mpv: "video-zoom", def: 100, min: 50, max: 300, kind: K_ZOOM, vals: &[] },
    QDef { key: "q_panscan", mpv: "panscan", def: 0, min: 0, max: 100, kind: K_PCT, vals: &[] },
    QDef { key: "q_hflip", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_vflip", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_peak_comp", mpv: "hdr-compute-peak", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["auto", "yes", "no"] },
    QDef { key: "q_target_peak", mpv: "target-peak", def: 0, min: 0, max: 5, kind: K_VALS, vals: &["auto", "100", "203", "400", "600", "1000"] },
    QDef { key: "q_cs_hint", mpv: "target-colorspace-hint", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["auto", "no", "yes"] },
    // ---- 오디오 탭 ----
    QDef { key: "q_excl", mpv: "audio-exclusive", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_channels", mpv: "audio-channels", def: 1, min: 0, max: 3, kind: K_VALS, vals: &["auto-safe", "stereo", "5.1", "7.1"] },
    QDef { key: "q_samplerate", mpv: "audio-samplerate", def: 0, min: 0, max: 4, kind: K_VALS, vals: &["0", "44100", "48000", "96000", "192000"] },
    QDef { key: "q_spdif", mpv: "audio-spdif", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["", "ac3,dts", "ac3,dts,eac3,dts-hd,truehd"] },
    QDef { key: "q_afallback", mpv: "audio-fallback-to-null", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_downmix", mpv: "audio-normalize-downmix", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_vmax", mpv: "volume-max", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["100", "130", "150", "200"] },
    QDef { key: "q_anorm", mpv: "", def: 2, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_comp", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_rgain", mpv: "replaygain", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["no", "track", "album"] },
    QDef { key: "q_eq", mpv: "", def: 0, min: 0, max: 4, kind: K_NONE, vals: &[] },
    QDef { key: "q_adelay", mpv: "audio-delay", def: 0, min: -2000, max: 2000, kind: K_MSEC, vals: &[] },
    QDef { key: "q_pitch", mpv: "audio-pitch-correction", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_gapless", mpv: "gapless-audio", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["weak", "yes", "no"] },
    QDef { key: "q_adisplay", mpv: "audio-display", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["embedded-first", "external-first", "no"] },
    // --- 자막 탭 ----
    QDef { key: "q_sub_vis", mpv: "sub-visibility", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_sub_delay", mpv: "sub-delay", def: 0, min: -5000, max: 5000, kind: K_MSEC, vals: &[] },
    QDef { key: "q_sec_sub", mpv: "secondary-sid", def: 0, min: 0, max: 1, kind: K_VALS, vals: &["no", "auto"] },
    QDef { key: "q_sec_pos", mpv: "secondary-sub-pos", def: 0, min: 0, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_sfont", mpv: "sub-font", def: 0, min: 0, max: 6, kind: K_VALS, vals: &["Malgun Gothic", "Gulim", "Dotum", "Batang", "NanumGothic", "Segoe UI", "Arial"] },
    QDef { key: "q_sfsize2", mpv: "sub-font-size", def: 38, min: 20, max: 120, kind: K_INT, vals: &[] },
    QDef { key: "q_sbold", mpv: "sub-bold", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_sitalic", mpv: "sub-italic", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_scolor", mpv: "sub-color", def: 0, min: 0, max: COLOR_CUSTOM_MAX, kind: K_VALS, vals: &["#FFFFFF", "#FFFF00", "#00FF00", "#00FFFF", "#CCCCCC"] },
    QDef { key: "q_sbcolor", mpv: "sub-border-color", def: 0, min: 0, max: COLOR_CUSTOM_MAX, kind: K_VALS, vals: &["#000000", "#333333", "#FFFFFF", "#102060"] },
    QDef { key: "q_sbsize2", mpv: "sub-border-size", def: 2, min: 0, max: 10, kind: K_INT, vals: &[] },
    QDef { key: "q_sshadow", mpv: "sub-shadow-offset", def: 0, min: 0, max: 10, kind: K_INT, vals: &[] },
    QDef { key: "q_sblur", mpv: "sub-blur", def: 0, min: 0, max: 10, kind: K_INT, vals: &[] },
    QDef { key: "q_spos", mpv: "sub-pos", def: 100, min: 0, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_smargin_y", mpv: "sub-margin-y", def: 22, min: 0, max: 200, kind: K_INT, vals: &[] },
    QDef { key: "q_smargin_x2", mpv: "sub-margin-x", def: 19, min: 0, max: 200, kind: K_INT, vals: &[] },
    QDef { key: "q_sscale", mpv: "sub-scale", def: 100, min: 30, max: 300, kind: K_PCT, vals: &[] },
    QDef { key: "q_sbywin", mpv: "sub-scale-by-window", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_salign", mpv: "sub-align-x", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["center", "left", "right"] },
    QDef { key: "q_sjustify", mpv: "sub-justify", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["auto", "left", "center", "right"] },
    QDef { key: "q_sass", mpv: "sub-ass-override", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["scale", "force", "strip"] },
    QDef { key: "q_scodepage", mpv: "sub-codepage", def: 0, min: 0, max: 5, kind: K_VALS, vals: &["cp949", "utf-8", "shift_jis", "gbk", "big5", "cp1252"] },
    QDef { key: "q_ssdh", mpv: "sub-filter-sdh", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    // ---- 컨트롤 바·화면 탭 ---- 키 이름을 바꿨다: 예전 q_ctl_pct 값(예: 85)은 기준이 달라 읽지 않는다
    QDef { key: "q_ctl_size", mpv: "", def: 100, min: 50, max: 176, kind: K_NONE, vals: &[] },
    QDef { key: "q_ctl_opacity", mpv: "", def: 85, min: 30, max: 100, kind: K_NONE, vals: &[] },
    QDef { key: "q_ctl_hide", mpv: "", def: 0, min: 0, max: 6, kind: K_NONE, vals: &[] },
    QDef { key: "q_ctl_pause", mpv: "", def: 1, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_click", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_dblclick", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_wheel", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_theme", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_saver", mpv: "stop-screensaver", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    // ---- 스크린샷 탭 ----
    QDef { key: "q_shot_fmt", mpv: "screenshot-format", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["png", "jpg", "webp"] },
    QDef { key: "q_shot_jpgq", mpv: "screenshot-jpeg-quality", def: 90, min: 10, max: 100, kind: K_INT, vals: &[] },
    QDef { key: "q_shot_pngc", mpv: "screenshot-png-compression", def: 7, min: 0, max: 9, kind: K_INT, vals: &[] },
    QDef { key: "q_shot_mode", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_shot_tpl", mpv: "screenshot-template", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["%F_%P", "%F_%P_%n", "%F_%n", "shot_%tY%tm%td_%tH%tM%tS_%n"] },
    QDef { key: "q_shot_hbd", mpv: "screenshot-high-bit-depth", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    // ---- 캐시·네트워크 탭 ----
    QDef { key: "q_cache", mpv: "cache", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["auto", "yes", "no"] },
    QDef { key: "q_cache_secs", mpv: "cache-secs", def: 0, min: 0, max: 4, kind: K_VALS, vals: &["1000000000", "10", "30", "60", "300"] },
    QDef { key: "q_dmx_bytes", mpv: "demuxer-max-bytes", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["150MiB", "300MiB", "500MiB", "1GiB"] },
    QDef { key: "q_dmx_back", mpv: "demuxer-max-back-bytes", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["150MiB", "50MiB", "300MiB", "500MiB"] },
    QDef { key: "q_dmx_ahead", mpv: "demuxer-readahead-secs", def: 0, min: 0, max: 3, kind: K_VALS, vals: &["1", "10", "30", "60"] },
    QDef { key: "q_cache_pause", mpv: "cache-pause", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_cache_disk", mpv: "cache-on-disk", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_net_timeout", mpv: "network-timeout", def: 60, min: 1, max: 300, kind: K_INT, vals: &[] },
    QDef { key: "q_ua", mpv: "user-agent", def: 0, min: 0, max: 2, kind: K_VALS, vals: &["libmpv", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36", "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:125.0) Gecko/20100101 Firefox/125.0"] },
    // ---- OSD 메시지 탭 ----
    QDef { key: "q_osd_time", mpv: "", def: 2, min: 0, max: 6, kind: K_NONE, vals: &[] },
    QDef { key: "q_osd_font", mpv: "osd-font", def: 0, min: 0, max: 6, kind: K_VALS, vals: &["Malgun Gothic", "Gulim", "Dotum", "Batang", "NanumGothic", "Segoe UI", "Arial"] },
    QDef { key: "q_osd_size", mpv: "osd-font-size", def: 25, min: 20, max: 120, kind: K_INT, vals: &[] },
    QDef { key: "q_osd_bold", mpv: "osd-bold", def: 1, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_osd_color", mpv: "osd-color", def: 1, min: 0, max: COLOR_CUSTOM_MAX, kind: K_VALS, vals: &["#FFFFFF", "#FFFF00", "#00FF00", "#00FFFF", "#FFA500", "#FF80C0", "#FF4040", "#CCCCCC", "#4080FF"] },
    QDef { key: "q_osd_bcolor", mpv: "osd-border-color", def: 0, min: 0, max: COLOR_CUSTOM_MAX, kind: K_VALS, vals: &["#000000", "#333333", "#FFFFFF", "#102060"] },
    QDef { key: "q_osd_bsize", mpv: "osd-border-size", def: 2, min: 0, max: 10, kind: K_INT, vals: &[] },
    // ---- 일반 탭: 시작할 때 창 크기 ----
    QDef { key: "q_start_mode", mpv: "", def: 0, min: 0, max: 4, kind: K_NONE, vals: &[] },
    QDef { key: "q_start_w", mpv: "", def: 1280, min: 610, max: 7680, kind: K_NONE, vals: &[] },
    QDef { key: "q_start_h", mpv: "", def: 720, min: 270, max: 4320, kind: K_NONE, vals: &[] },
    QDef { key: "q_log", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_scripts", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_esc_mode", mpv: "", def: 1, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_yt_quality", mpv: "", def: 0, min: 0, max: 6, kind: K_NONE, vals: &[] },
    // --- 자막 탭
    QDef { key: "q_sblend", mpv: "blend-subtitles", def: 0, min: 0, max: 1, kind: K_FLAG, vals: &[] },
    QDef { key: "q_sinside", mpv: "sub-use-margins", def: 0, min: 0, max: 1, kind: K_VALS, vals: &["yes", "no"] },
    // ---- 일반 탭
    QDef { key: "q_list_pos", mpv: "", def: 0, min: 0, max: 2, kind: K_NONE, vals: &[] },
    QDef { key: "q_list_hide", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
    QDef { key: "q_skin", mpv: "", def: 1, min: 0, max: 2, kind: K_NONE, vals: &[] },
    // ---- 컨트롤 바 탭
    QDef { key: "q_win_fix", mpv: "", def: 0, min: 0, max: 1, kind: K_NONE, vals: &[] },
];

/// 볼륨 슬라이더와 볼륨 키가 쓰는 최대 볼륨(%)
const VOL_MAXS: [i32; 4] = [100, 130, 150, 200];

fn vol_max_of(c: &Cfg) -> i32 {
    VOL_MAXS[(c.pic[Q_VOLMAX].max(0) as usize).min(VOL_MAXS.len() - 1)]
}

fn vol_max() -> f64 {
    vol_max_of(&cfg()) as f64
}

thread_local! {
    /// 선택한 오디오 출력 장치 이름(비어 있으면 자동)
    static AUDIO_DEV: RefCell<String> = RefCell::new(String::new());
    /// 설치된 글꼴 목록에서 직접 고른 자막 글꼴 이름(비어 있으면 q_sfont 번호를 쓴다)
    static SUB_FONT: RefCell<String> = RefCell::new(String::new());
}

thread_local! {
    /// 스크린샷 저장 폴더(비어 있으면 사진\MD_Player)
    static SHOT_DIR: RefCell<String> = RefCell::new(String::new());
}

fn shot_dir() -> String {
    SHOT_DIR.with(|a| a.borrow().clone())
}

fn set_shot_dir(p: &str) {
    SHOT_DIR.with(|a| *a.borrow_mut() = p.to_string());
}

thread_local! {
    /// 전체 장면 스냅샷의 글꼴 이름(비어 있으면 맑은 고딕)
    static SNAP_FONT: RefCell<String> = RefCell::new(String::new());
}

fn snap_font() -> String {
    SNAP_FONT.with(|a| a.borrow().clone())
}

fn set_snap_font(name: &str) {
    SNAP_FONT.with(|a| *a.borrow_mut() = name.to_string());
}

/// 기본 스크린샷 폴더: 사진\MD_Player (만들 수 없으면 프로그램 폴더의 Screenshots)
fn default_shot_dir() -> PathBuf {
    let mut shots = std::env::var("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Pictures").join("MD_Player"))
        .unwrap_or_else(|_| exe_dir().join("Screenshots"));
    if std::fs::create_dir_all(&shots).is_err() {
        shots = exe_dir().join("Screenshots");
        let _ = std::fs::create_dir_all(&shots);
    }
    shots
}

/// 지금 쓸 스크린샷 폴더
fn shot_dir_path() -> String {
    let c = shot_dir();
    if !c.is_empty() && std::fs::create_dir_all(&c).is_ok() {
        return c;
    }
    default_shot_dir().to_string_lossy().into_owned()
}

thread_local! {
    /// 설정창 "고급" 탭에서 적은 mpv 옵션(한 줄에 `이름=값` 하나)
    static EXTRA_OPTS: RefCell<String> = RefCell::new(String::new());
}

fn extra_opts() -> String {
    EXTRA_OPTS.with(|a| a.borrow().clone())
}

/// 줄 끝 공백과 빈 줄을 정리해서 저장한다
fn set_extra_opts(text: &str) {
    let t: Vec<&str> = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    EXTRA_OPTS.with(|a| *a.borrow_mut() = t.join("\n"));
}

fn is_opt_name(k: &str) -> bool {
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' || c == '.')
}

/// 옵션 목록을 (이름, 값)으로 나눈다
fn parse_extra(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        match l.split_once('=') {
            Some((k, v)) => {
                let (k, v) = (k.trim(), v.trim());
                if is_opt_name(k) && !v.is_empty() {
                    ok.push((k.to_string(), v.to_string()));
                } else {
                    bad.push(format!("{l}  →  이름 또는 값이 올바르지 않습니다"));
                }
            }
            None => {
                if is_opt_name(l) {
                    match l.strip_prefix("no-") {
                        Some(n) if !n.is_empty() => ok.push((n.to_string(), String::from("no"))),
                        _ => ok.push((l.to_string(), String::from("yes"))),
                    }
                } else {
                    bad.push(format!("{l}  →  '이름=값' 형식이 아닙니다"));
                }
            }
        }
    }
    (ok, bad)
}

fn explain_mpv_err(dbg: &str) -> &'static str {
    if dbg.contains("-8") || dbg.contains("-5") {
        "그런 옵션 이름이 없습니다"
    } else if dbg.contains("-6") || dbg.contains("-7") || dbg.contains("-9") {
        "값이 올바르지 않습니다"
    } else if dbg.contains("-10") || dbg.contains("-11") {
        "실행 중에는 바꿀 수 없습니다 (다음 실행부터 적용될 수 있음)"
    } else {
        "적용하지 못했습니다"
    }
}

/// 적어 둔 옵션을 지금 실행 중인 mpv에 적용하고, 적용하지 못한 줄의 설명을 돌려준다
fn apply_extra_runtime() -> Vec<String> {
    let (ok, mut errs) = parse_extra(&extra_opts());
    for (k, v) in ok {
        if let Some(Err(e)) = with_mpv_r(|m| m.set_property(k.as_str(), v.as_str())) {
            errs.push(format!("{k}={v}  →  {}", explain_mpv_err(&format!("{e:?}"))));
        }
    }
    errs
}

/// YouTube 탭의 "최대 화질"을 mpv 에 적용한다(다음에 여는 주소부터)
fn apply_yt_quality(restore: bool) {
    let format = match ytdl::quality_format(cfg().pic[Q_YT_QUALITY]) {
        Some(f) => f,
        None if restore => parse_extra(&extra_opts()).0.into_iter().rev().find(|(k, _)| k == "ytdl-format").map(|(_, v)| v).unwrap_or_default(),
        None => return,
    };
    with_mpv(|m| {
        let _ = m.set_property("ytdl-format", format.as_str());
    });
}

/// 프로그램 폴더의 scripts 폴더에 있는 .lua / .js 파일 목록(mpv scripts 옵션 형식)
fn script_list() -> String {
    let mut v: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(exe_dir().join("scripts")) {
        for e in rd.flatten() {
            let p = e.path();
            let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if p.is_file() && (ext == "lua" || ext == "js") {
                v.push(p.to_string_lossy().into_owned());
            }
        }
    }
    v.sort();
    v.join(";")
}

fn audio_dev() -> String {
    AUDIO_DEV.with(|a| a.borrow().clone())
}

fn sub_font() -> String {
    SUB_FONT.with(|a| a.borrow().clone())
}

fn set_sub_font(name: &str) {
    SUB_FONT.with(|a| *a.borrow_mut() = name.to_string());
}

fn set_audio_dev(name: &str) {
    AUDIO_DEV.with(|a| *a.borrow_mut() = name.to_string());
}

struct AudioDev {
    name: String,
    desc: String,
}

/// JSON 문자열 값 하나를 읽는다
fn json_str_after(s: &str, key: &str, from: usize) -> Option<(String, usize)> {
    let pat = format!("\"{}\":\"", key);
    let start = s.get(from..)?.find(&pat)? + from + pat.len();
    let mut out = String::new();
    let mut it = s[start..].char_indices();
    while let Some((i, ch)) = it.next() {
        match ch {
            '"' => return Some((out, start + i + 1)),
            '\\' => match it.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, 'u')) => {
                    let mut hex = String::new();
                    for _ in 0..4 {
                        if let Some((_, h)) = it.next() {
                            hex.push(h);
                        }
                    }
                    out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('?'));
                }
                Some((_, c)) => out.push(c),
                None => return None,
            },
            c => out.push(c),
        }
    }
    None
}

/// mpv 의 audio-device-list(JSON)에서 장치 이름과 설명을 뽑는다
fn parse_audio_devices(json: &str) -> Vec<AudioDev> {
    let mut v = Vec::new();
    let mut pos = 0;
    while let Some((name, p1)) = json_str_after(json, "name", pos) {
        let (desc, p2) = json_str_after(json, "description", p1).unwrap_or((name.clone(), p1));
        v.push(AudioDev { name, desc });
        pos = p2;
    }
    v
}

fn audio_devices() -> Vec<AudioDev> {
    let json = with_mpv_r(|m| m.get_property::<String>("audio-device-list").unwrap_or_default()).unwrap_or_default();
    parse_audio_devices(&json)
}

/// 저장해 둔 출력 장치를 적용한다
fn apply_audio_device_startup() {
    let want = audio_dev();
    if want.is_empty() {
        return;
    }
    if audio_devices().iter().any(|d| d.name == want) {
        mpv_cmd("set", &["audio-device", want.as_str()]);
    }
}

/// 이퀄라이저, 컴프레서, 음량 평준화를 하나의 오디오 필터(af)로 묶어 적용한다
fn apply_af() {
    let p = cfg().pic;
    let mut f: Vec<&str> = Vec::new();
    match p[Q_EQ] {
        1 => f.push("bass=g=6:f=100"),
        2 => f.push("treble=g=5:f=3000"),
        3 => f.push("equalizer=f=2500:t=q:w=1:g=4"),
        4 => {
            f.push("bass=g=5:f=100");
            f.push("treble=g=4:f=4000");
        }
        _ => {}
    }
    if p[Q_COMP] != 0 {
        f.push("acompressor=threshold=0.125:ratio=3:attack=20:release=250");
    }
    match p[Q_ANORM] {
        1 => f.push("loudnorm=I=-16:TP=-1.5:LRA=11"),
        2 => f.push("dynaudnorm=f=150:g=15"),
        _ => {}
    }
    let af = if f.is_empty() { String::new() } else { format!("lavfi=[{}]", f.join(",")) };
    mpv_cmd("set", &["af", af.as_str()]);
}

fn q_defaults() -> [i32; Q_COUNT] {
    let mut a = [0i32; Q_COUNT];
    for (i, d) in Q_DEFS.iter().enumerate() {
        a[i] = d.def;
    }
    a
}

/// 색 항목에서 직접 고른 색은 이 표시 비트 + 0xRRGGBB 로 저장한다(그보다 작으면 목록의 번호)
const COLOR_CUSTOM: i32 = 0x0100_0000;
const COLOR_CUSTOM_MAX: i32 = COLOR_CUSTOM | 0x00FF_FFFF;

fn q_value(d: &QDef, v: i32) -> String {
    if d.kind == K_VALS && d.max == COLOR_CUSTOM_MAX && v >= COLOR_CUSTOM {
        return format!("#{:06X}", v & 0x00FF_FFFF);
    }
    match d.kind {
        K_VALS => d.vals[(v.max(0) as usize).min(d.vals.len() - 1)].to_string(),
        K_FLAG => (if v != 0 { "yes" } else { "no" }).to_string(),
        K_ZOOM => format!("{:.4}", (v.max(10) as f64 / 100.0).log2()),
        K_PCT => format!("{:.2}", v as f64 / 100.0),
        K_MSEC => format!("{:.3}", v as f64 / 1000.0),
        _ => v.to_string(),
    }
}

/// 좌우/상하 반전은 영상 필터(vf)로 처리한다
fn apply_flip() {
    let p = cfg().pic;
    let mut v: Vec<&str> = Vec::new();
    if p[Q_HFLIP] != 0 {
        v.push("hflip");
    }
    if p[Q_VFLIP] != 0 {
        v.push("vflip");
    }
    let vf = v.join(",");
    mpv_cmd("set", &["vf", vf.as_str()]);
}

/// 화질·색 설정 한 항목을 mpv에 적용한다
fn q_apply(i: usize) {
    if i == Q_HFLIP || i == Q_VFLIP {
        apply_flip();
        return;
    }
    if i == Q_ANORM || i == Q_COMP || i == Q_EQ {
        apply_af();
        return;
    }
    if matches!(i, Q_ASPECT | Q_ZOOM | Q_ROTATE) {
        vs_clear_state(); // 직접 비율/확대/회전을 바꾸면 폭/높이 조절은 해제
    }
    let d = &Q_DEFS[i];
    if d.mpv.is_empty() {
        return;
    }
    let mut val = q_value(d, cfg().pic[i]);
    if i == Q_SFONT && !sub_font().is_empty() {
        val = sub_font();
    }
    mpv_cmd("set", &[d.mpv, val.as_str()]);
}

/// a..b 번 항목을 적용한다
fn q_apply_range(a: usize, b: usize, force: bool) {
    let p = cfg().pic;
    let (mut flip, mut af) = (false, false);
    for i in a..b.min(Q_COUNT) {
        if !force && p[i] == Q_DEFS[i].def && !(i == Q_SFONT && !sub_font().is_empty()) {
            continue;
        }
        match i {
            Q_HFLIP | Q_VFLIP => flip = true,
            Q_ANORM | Q_COMP | Q_EQ => af = true,
            _ => q_apply(i),
        }
    }
    if flip {
        apply_flip();
    }
    if af {
        apply_af();
    }
}

fn q_apply_all(force: bool) {
    q_apply_range(0, Q_COUNT, force);
}

fn parse_idx(v: &str, len: usize) -> Option<u8> {
    v.parse::<u8>().ok().map(|n| n.min(len as u8 - 1))
}

/// mpv에 줄 hwdec 값(하드웨어 디코딩을 끄면 "no")
fn hwdec_value(c: &Cfg) -> &'static str {
    if c.hwdec {
        HWDEC_MODES[(c.video.hwdec_mode as usize).min(HWDEC_MODES.len() - 1)]
    } else {
        "no"
    }
}

// 순서는 settings.rs 의 LANG_OPTS 와 같아야 한다
const LANG_CODES: [&str; 17] = ["", "ko,kor", "en,eng", "ja,jpn", "zh,chi,cmn", "es,spa", "fr,fre,fra", "de,ger,deu", "it,ita", "pt,por", "ru,rus", "yue", "th,tha", "vi,vie", "id,ind", "ar,ara", "hi,hin"];
const AUTO_MODES: [&str; 4] = ["no", "exact", "fuzzy", "all"];

/// 단축키 동작 정의: ini 이름과 기본 키 (vk 0 = 지정 안 함)
struct ActDef {
    name: &'static str,
    vk: u16,
    ctrl: bool,
}

const KEY_COUNT: usize = 94;
/// 단축키의 키 값에 더하는 Alt 표시(가상 키 코드는 0xFF 이하라 겹치지 않는다)
const KEY_ALT: u16 = 0x100;
const A_PAUSE: usize = 0;
const A_SEEK_BACK: usize = 1;
const A_SEEK_FWD: usize = 2;
const A_VOL_UP: usize = 3;
const A_VOL_DOWN: usize = 4;
const A_MUTE: usize = 5;
const A_TOPMOST: usize = 6;
const A_OPEN: usize = 7;
const A_FILE_LOOP: usize = 8;
const A_AB_LOOP: usize = 9;
const A_SHOT: usize = 10;
const A_SUB_DEC: usize = 11;
const A_SUB_INC: usize = 12;
const A_SUB_VIS: usize = 13;
const A_GEN_CANCEL: usize = 14;
const A_GEN_START: usize = 15;
const A_SUB_CYCLE: usize = 16;
const A_AUDIO_CYCLE: usize = 17;
const A_PREV: usize = 18;
const A_NEXT: usize = 19;
const A_FULL: usize = 20;
const A_FULL2: usize = 21;
const A_SPEED_DOWN: usize = 22;
const A_SPEED_UP: usize = 23;
const A_SPEED_RESET: usize = 24;
const A_FRAME_FWD: usize = 25;
const A_FRAME_BACK: usize = 26;
const A_SETTINGS: usize = 27;
const A_HOME: usize = 28;
/// 화면 크기 1~5 (연속한 번호)
const A_SIZE1: usize = 29;
const A_SIZE5: usize = A_SIZE1 + SIZE_KEYS - 1;
/// 영상 높이/폭 조절 (창은 그대로 두고 영상만 키우거나 줄인다)
const A_VS_H_UP: usize = 34;
const A_VS_H_DOWN: usize = 35;
const A_VS_W_UP: usize = 36;
const A_VS_W_DOWN: usize = 37;
const A_VS_RESET: usize = 38;
/// 우클릭 "영상 폭/높이 조절" 메뉴
const VS_MENU: [(&str, usize); 5] = [
    ("영상 높이 키우기", A_VS_H_UP),
    ("영상 높이 줄이기", A_VS_H_DOWN),
    ("영상 폭 넓히기", A_VS_W_UP),
    ("영상 폭 좁히기", A_VS_W_DOWN),
    ("영상 크기 원본으로", A_VS_RESET),
];
/// 자막 위치 올리기/내리기
const A_SUB_UP: usize = 39;
const A_SUB_DOWN: usize = 40;
/// 자막 싱크를 원래대로
const A_SUB_SYNC_RESET: usize = 41;
/// 영상 확대/축소, 화면 채우기 늘리기/줄이기 (한 번에 1%)
const A_ZOOM_IN: usize = 42;
const A_ZOOM_OUT: usize = 43;
const A_PANSCAN_UP: usize = 44;
const A_PANSCAN_DOWN: usize = 45;
const A_AB_CLEAR: usize = 46; // 구간 반복 해제
/// 색 조절: 밝기, 대비, 채도, 감마, 색조 순서로 (낮추기, 올리기) 한 쌍씩 연속한 번호
const A_COLOR1: usize = 47;
/// 오디오 싱크 줄이기/늘리기/원래대로
const A_ADELAY_DEC: usize = 57;
const A_ADELAY_INC: usize = 58;
const A_ADELAY_RESET: usize = 59;
/// 자막 글자 크기 줄이기/키우기
const A_SFSIZE_DEC: usize = 60;
const A_SFSIZE_INC: usize = 61;
/// 자막 외곽선·그림자·흐림·여백·배율 줄이기/늘리기, 가로 정렬·줄 맞춤 바꾸기
const A_SBSIZE_DEC: usize = 62;
const A_SBSIZE_INC: usize = 63;
const A_SSHADOW_DEC: usize = 64;
const A_SSHADOW_INC: usize = 65;
const A_SBLUR_DEC: usize = 66;
const A_SBLUR_INC: usize = 67;
const A_SMARGIN_Y_DEC: usize = 68;
const A_SMARGIN_Y_INC: usize = 69;
const A_SMARGIN_X_DEC: usize = 70;
const A_SMARGIN_X_INC: usize = 71;
const A_SSCALE_DEC: usize = 72;
const A_SSCALE_INC: usize = 73;
const A_SALIGN: usize = 74;
const A_SJUSTIFY: usize = 75;
/// OSD 글자 크기·테두리 두께, 컨트롤 바 크기·불투명도 줄이기/늘리기 ((줄이기, 늘리기) 한 쌍씩 연속한 번호)
const A_OSD_SIZE_DEC: usize = 76;
const A_OSD_SIZE_INC: usize = 77;
const A_OSD_BSIZE_DEC: usize = 78;
const A_OSD_BSIZE_INC: usize = 79;
const A_CTL_SIZE_DEC: usize = 80;
const A_CTL_SIZE_INC: usize = 81;
const A_CTL_OPA_DEC: usize = 82;
const A_CTL_OPA_INC: usize = 83;
/// 영상 정보 OSD 켜기/끄기
const A_INFO: usize = 84;
/// 전체 장면 스냅샷 만들기
const A_SNAPSHOT: usize = 85;
/// 재생 목록 창 열기/닫기 (기본 F6)
const A_LIST: usize = 86;
/// 창 최대화/이전 크기 (기본 Ctrl+Enter)
const A_MAXIMIZE: usize = 87;
/// 자막 번역 시작/취소 (기본 Ctrl+T / Ctrl+Y)
const A_TR_START: usize = 88;
const A_TR_CANCEL: usize = 89;
/// 실시간 번역, 생성 후 자동 번역 켬/끔, 구성 요소 관리 창 (기본 Ctrl+U / Ctrl+I / Ctrl+E)
const A_TR_LIVE: usize = 90;
const A_TR_AUTO: usize = 91;
const A_COMPONENTS: usize = 92;
/// 프로그램 정보 창 (기본 F1)
const A_ABOUT: usize = 93;
const A_UI_FIRST: usize = A_OSD_SIZE_DEC;
const A_UI_LAST: usize = A_CTL_OPA_INC;
/// 위 단축키가 바꾸는 항목: (설정 번호, 이름, 단위)
const UI_STEPS: [(usize, &str, &str); 4] = [
    (Q_OSD_SIZE, "OSD 글자 크기", ""),
    (Q_OSD_BSIZE, "OSD 테두리 두께", ""),
    (Q_CTL_PCT, "컨트롤 바 크기", "%"),
    (Q_CTL_OPACITY, "컨트롤 바 불투명도", "%"),
];

/// 자막 스타일의 숫자 항목: (설정 번호, 이름, 한 번에 바뀌는 양, 줄이기 동작, 늘리기 동작)
const SUB_STEPS: [(usize, &str, i32, usize, usize); 8] = [
    (Q_SFSIZE, "글자 크기", 1, A_SFSIZE_DEC, A_SFSIZE_INC),
    (Q_SBSIZE, "외곽선 두께", 1, A_SBSIZE_DEC, A_SBSIZE_INC),
    (Q_SSHADOW, "그림자 거리", 1, A_SSHADOW_DEC, A_SSHADOW_INC),
    (Q_SBLUR, "흐림", 1, A_SBLUR_DEC, A_SBLUR_INC),
    (Q_SPOS, "세로 위치", SUB_POS_STEP, A_SUB_UP, A_SUB_DOWN),
    (Q_SMARGIN_Y, "아래 여백", 2, A_SMARGIN_Y_DEC, A_SMARGIN_Y_INC),
    (Q_SMARGIN_X, "좌우 여백", 5, A_SMARGIN_X_DEC, A_SMARGIN_X_INC),
    (Q_SSCALE, "크기 배율", 10, A_SSCALE_DEC, A_SSCALE_INC),
];
/// 우클릭 "자막 스타일" 메뉴의 명령 번호 시작값
const SUB_MENU_ID: usize = 30000;
/// 우클릭 "OSD 메시지" 메뉴의 명령 번호 시작값
const OSD_MENU_ID: usize = 31000;
/// 우클릭 "컨트롤 바" 메뉴의 명령 번호 시작값
const CTL_MENU_ID: usize = 32000;
/// 우클릭 "스크린샷" 메뉴의 설정 항목 명령 번호 시작값
const SHOT_MENU_ID: usize = 33000;
/// 우클릭 "컨트롤 바" 메뉴의 크기·불투명도에서 바로 고를 수 있는 값(%)
const CTL_SIZE_PRESETS: [i32; 6] = [50, 75, 100, 125, 150, 176];
const CTL_OPACITY_PRESETS: [i32; 6] = [30, 50, 70, 85, 90, 100];
/// 단축키·메뉴로 오디오 싱크를 한 번에 바꾸는 양(ms, 설정창의 증감 단위와 같다)
const ADELAY_STEP: i32 = 50;
const A_COLOR_LAST: usize = A_COLOR1 + COLOR_ITEMS.len() * 2 - 1;
const COLOR_ITEMS: [(usize, &str); 5] = [(Q_BRIGHT, "밝기"), (Q_CONTRAST, "대비"), (Q_SAT, "채도"), (Q_GAMMA, "감마"), (Q_HUE, "색조")];
/// 단축키로 자막 위치를 한 번에 옮기는 양(세로 위치 0~100, 설정창의 증감 단위와 같다)
const SUB_POS_STEP: i32 = 1;

/// 영상 폭/높이 조절: 한 번에 바뀌는 %, 최소/최대 %
const VS_STEP: i32 = 1;
const VS_MIN: i32 = 30;
const VS_MAX: i32 = 300;

/// 화면 크기 단축키 개수
const SIZE_KEYS: usize = 5;
const SIZE_MIN: i32 = 30;
/// 0 = 이 화면 크기 단축키를 사용하지 않음
const SIZE_OFF: i32 = 0;
const SIZE_MAX: i32 = 200;
const SIZE_MAXIMIZE: i32 = SIZE_MAX + 1;
const SIZE_STEP: i32 = 5;
const SIZE_DEFAULTS: [i32; SIZE_KEYS] = [30, 45, 60, 75, SIZE_MAXIMIZE];

const KEY_DEFS: [ActDef; KEY_COUNT] = [
    ActDef { name: "pause", vk: 0x20, ctrl: false },
    ActDef { name: "seek_back", vk: 0x25, ctrl: false },
    ActDef { name: "seek_fwd", vk: 0x27, ctrl: false },
    ActDef { name: "vol_up", vk: 0x26, ctrl: false },
    ActDef { name: "vol_down", vk: 0x28, ctrl: false },
    ActDef { name: "mute", vk: 0x4D, ctrl: false },
    ActDef { name: "topmost", vk: 0x54, ctrl: false },
    ActDef { name: "open", vk: 0x4F, ctrl: true },
    ActDef { name: "file_loop", vk: 0x4C, ctrl: true },
    ActDef { name: "ab_loop", vk: 0x4C, ctrl: false },
    ActDef { name: "shot", vk: 0x53, ctrl: false },
    ActDef { name: "sub_dec", vk: 0x5A, ctrl: false },
    ActDef { name: "sub_inc", vk: 0x58, ctrl: false },
    ActDef { name: "sub_vis", vk: 0x56, ctrl: false },
    ActDef { name: "gen_cancel", vk: 0x47, ctrl: true },
    ActDef { name: "gen_start", vk: 0x47, ctrl: false },
    ActDef { name: "sub_cycle", vk: 0x4A, ctrl: false },
    ActDef { name: "audio_cycle", vk: 0x4B, ctrl: false },
    ActDef { name: "prev", vk: 0x21, ctrl: false },
    ActDef { name: "next", vk: 0x22, ctrl: false },
    ActDef { name: "full", vk: 0x0D, ctrl: false },
    ActDef { name: "full2", vk: 0x46, ctrl: false },
    ActDef { name: "speed_down", vk: 0xDB, ctrl: false },
    ActDef { name: "speed_up", vk: 0xDD, ctrl: false },
    ActDef { name: "speed_reset", vk: 0x08, ctrl: false },
    ActDef { name: "frame_fwd", vk: 0xBE, ctrl: false },
    ActDef { name: "frame_back", vk: 0xBC, ctrl: false },
    ActDef { name: "settings_key", vk: 0x74, ctrl: false },
    ActDef { name: "home", vk: 0x24, ctrl: false },
    ActDef { name: "size1", vk: 0x31, ctrl: false },
    ActDef { name: "size2", vk: 0x32, ctrl: false },
    ActDef { name: "size3", vk: 0x33, ctrl: false },
    ActDef { name: "size4", vk: 0x34, ctrl: false },
    ActDef { name: "size5", vk: 0x35, ctrl: false },
    ActDef { name: "vs_h_up", vk: 0x57, ctrl: true },
    ActDef { name: "vs_h_down", vk: 0x53, ctrl: true },
    ActDef { name: "vs_w_up", vk: 0x44, ctrl: true },
    ActDef { name: "vs_w_down", vk: 0x41, ctrl: true },
    ActDef { name: "vs_reset", vk: 0x52, ctrl: true },
    ActDef { name: "sub_up", vk: KEY_ALT | 0x26, ctrl: false },
    ActDef { name: "sub_down", vk: KEY_ALT | 0x28, ctrl: false },
    ActDef { name: "sub_sync_reset", vk: 0x43, ctrl: false },
    ActDef { name: "zoom_in", vk: 0xBB, ctrl: false },
    ActDef { name: "zoom_out", vk: 0xBD, ctrl: false },
    ActDef { name: "panscan_up", vk: 0x57, ctrl: false },
    ActDef { name: "panscan_down", vk: 0x51, ctrl: false },
    ActDef { name: "ab_clear", vk: KEY_ALT | 0x4C, ctrl: false },
    ActDef { name: "bright_down", vk: KEY_ALT | 0x31, ctrl: false },
    ActDef { name: "bright_up", vk: KEY_ALT | 0x32, ctrl: false },
    ActDef { name: "contrast_down", vk: KEY_ALT | 0x33, ctrl: false },
    ActDef { name: "contrast_up", vk: KEY_ALT | 0x34, ctrl: false },
    ActDef { name: "sat_down", vk: KEY_ALT | 0x35, ctrl: false },
    ActDef { name: "sat_up", vk: KEY_ALT | 0x36, ctrl: false },
    ActDef { name: "gamma_down", vk: KEY_ALT | 0x37, ctrl: false },
    ActDef { name: "gamma_up", vk: KEY_ALT | 0x38, ctrl: false },
    ActDef { name: "hue_down", vk: KEY_ALT | 0x39, ctrl: false },
    ActDef { name: "hue_up", vk: KEY_ALT | 0x30, ctrl: false },
    ActDef { name: "adelay_dec", vk: 0x5A, ctrl: true },
    ActDef { name: "adelay_inc", vk: 0x58, ctrl: true },
    ActDef { name: "adelay_reset", vk: 0x43, ctrl: true },
    ActDef { name: "sfsize_dec2", vk: KEY_ALT | 0xDB, ctrl: false },
    ActDef { name: "sfsize_inc2", vk: KEY_ALT | 0xDD, ctrl: false },
    ActDef { name: "sbsize_dec", vk: KEY_ALT | 0x51, ctrl: false },
    ActDef { name: "sbsize_inc", vk: KEY_ALT | 0x57, ctrl: false },
    ActDef { name: "sshadow_dec", vk: KEY_ALT | 0x41, ctrl: false },
    ActDef { name: "sshadow_inc", vk: KEY_ALT | 0x53, ctrl: false },
    ActDef { name: "sblur_dec", vk: KEY_ALT | 0x44, ctrl: false },
    ActDef { name: "sblur_inc", vk: KEY_ALT | 0x46, ctrl: false },
    ActDef { name: "smargin_y_dec", vk: KEY_ALT | 0x47, ctrl: false },
    ActDef { name: "smargin_y_inc", vk: KEY_ALT | 0x48, ctrl: false },
    ActDef { name: "smargin_x_dec", vk: KEY_ALT | 0x4A, ctrl: false },
    ActDef { name: "smargin_x_inc", vk: KEY_ALT | 0x4B, ctrl: false },
    ActDef { name: "sscale_dec", vk: KEY_ALT | 0x4E, ctrl: false },
    ActDef { name: "sscale_inc", vk: KEY_ALT | 0x4D, ctrl: false },
    ActDef { name: "salign", vk: KEY_ALT | 0x58, ctrl: false },
    ActDef { name: "sjustify", vk: KEY_ALT | 0x43, ctrl: false },
    ActDef { name: "osd_size_dec", vk: KEY_ALT | 0x45, ctrl: false },
    ActDef { name: "osd_size_inc", vk: KEY_ALT | 0x52, ctrl: false },
    ActDef { name: "osd_bsize_dec", vk: KEY_ALT | 0x54, ctrl: false },
    ActDef { name: "osd_bsize_inc", vk: KEY_ALT | 0x59, ctrl: false },
    ActDef { name: "ctl_size_dec", vk: KEY_ALT | 0x55, ctrl: false },
    ActDef { name: "ctl_size_inc", vk: KEY_ALT | 0x49, ctrl: false },
    ActDef { name: "ctl_opacity_dec", vk: KEY_ALT | 0x4F, ctrl: false },
    ActDef { name: "ctl_opacity_inc", vk: KEY_ALT | 0x50, ctrl: false },
    ActDef { name: "info", vk: 0x09, ctrl: false },
    ActDef { name: "snapshot", vk: 0x50, ctrl: true },
    ActDef { name: "list", vk: 0x75, ctrl: false },
    ActDef { name: "maximize", vk: 0x0D, ctrl: true },
    ActDef { name: "translate_start", vk: 0x54, ctrl: true },
    ActDef { name: "translate_cancel", vk: 0x59, ctrl: true },
    ActDef { name: "translate_live", vk: 0x55, ctrl: true },
    ActDef { name: "translate_auto", vk: 0x49, ctrl: true },
    ActDef { name: "components", vk: 0x45, ctrl: true },
    ActDef { name: "about", vk: 0x70, ctrl: false },
];

fn key_defaults() -> [(u16, bool); KEY_COUNT] {
    let mut k = [(0u16, false); KEY_COUNT];
    for i in 0..KEY_COUNT {
        k[i] = (KEY_DEFS[i].vk, KEY_DEFS[i].ctrl);
    }
    k
}

/// 숫자 패드의 0~9 는 위쪽 숫자 키와 같은 키로 본다(NumLock 이 켜져 있을 때)
fn norm_vk(vk: u16) -> u16 {
    if (0x60..=0x69).contains(&vk) {
        vk - 0x30
    } else {
        vk
    }
}

/// 눌린 키에 해당하는 동작을 찾는다
fn find_action(vk: u16, ctrl: bool) -> Option<usize> {
    let vk = norm_vk(vk);
    let keys = cfg().keys;
    for (i, k) in keys.iter().enumerate() {
        if k.0 != 0 && k.0 == vk && k.1 == ctrl {
            return Some(i);
        }
    }
    for (i, k) in keys.iter().enumerate() {
        if k.0 != 0 && k.0 == vk && !k.1 {
            return Some(i);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct Cfg {
    resume: bool,
    auto_folder: bool,
    vol: f64,
    mute: bool, // 음소거 상태(끌 때 저장하고 다음 실행에 그대로 적용)
    topmost: bool,
    win: Option<(i32, i32, i32, i32)>,
    maximized: bool,
    hwdec: bool,
    tonemap: u8,
    thumbs: bool,
    /// 시크바에 챕터 눈금을 표시한다(기본 꺼짐)
    show_chapters: bool,
    hide_idle: bool, // 빈 화면(영상 없음)에서도 바와 커서를 자동으로 숨긴다
    snap_cols: i32, // 전체 장면 스냅샷: 열, 행, 가로 픽셀, PNG 여부, 정보·시간 표시
    snap_rows: i32,
    snap_width: i32,
    snap_png: bool,
    snap_info: bool,
    snap_time: bool,
    single: bool,
    remember_win: bool,
    fit_video: bool, // 영상 크기에 창 크기 맞추기
    play: Play,
    video: Video,
    pic: [i32; Q_COUNT], // 화질·색 탭 (Q_DEFS 순서)
    keys: [(u16, bool); KEY_COUNT], // 단축키 (KEY_DEFS 순서)
    sizes: [i32; SIZE_KEYS], // 화면 크기 단축키별 크기 (%)
}

impl Cfg {
    fn default_cfg() -> Cfg {
        Cfg { resume: true, auto_folder: false, vol: 100.0, mute: false, topmost: false, win: None, maximized: false, hwdec: true, tonemap: 0, thumbs: true, show_chapters: false, hide_idle: true, snap_cols: 4, snap_rows: 4, snap_width: 1280, snap_png: false, snap_info: true, snap_time: true, single: true, remember_win: true, fit_video: false, play: Play::default_play(), video: Video::default_video(), pic: q_defaults(), keys: key_defaults(), sizes: SIZE_DEFAULTS }
    }
}

fn cfg() -> Cfg {
    CFG.with(|c| c.get())
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|x| x.to_path_buf())).unwrap_or_default()
}

/// 설정 창에서 예약한 "가져오기/전체 초기화"를 시작할 때 적용한다
fn apply_pending_import() {
    let dir = exe_dir();
    let pend = dir.join("MD_Player.ini.import");
    let ini = dir.join("MD_Player.ini");
    if let Ok(data) = std::fs::read(&pend) {
        let _ = std::fs::copy(&ini, dir.join("MD_Player.ini.bak"));
        let is_rec = |l: &str| l.starts_with("resume_item=") || l.starts_with("list_item=") || l.starts_with("dur_item=") || l.starts_with("url_item=") || l.starts_with("tab_name=") || l.starts_with("tab_view=");
        let old = std::fs::read_to_string(&ini).unwrap_or_default();
        let mut text: String = String::from_utf8_lossy(&data).lines().filter(|l| !is_rec(l)).map(|l| format!("{l}\n")).collect();
        for l in old.lines().filter(|l| is_rec(l)) {
            text += l;
            text.push('\n');
        }
        if std::fs::write(&ini, text).is_ok() {
            let _ = std::fs::remove_file(&pend);
        }
    }
}

fn load_cfg() -> Cfg {
    let mut c = Cfg::default_cfg();
    if let Ok(t) = std::fs::read_to_string(exe_dir().join("MD_Player.ini")) {
        let (mut x, mut y, mut w, mut h) = (None, None, None, None);
        let (mut legacy_start_fs, mut start_mode_saved) = (false, false);
        for line in t.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "k_settings" => {
                    if let Some((a, b)) = v.split_once(',') {
                        if let Ok(n) = a.trim().parse::<u16>() {
                            if (n, b.trim()) != (0xBC, "1") {
                                c.keys[A_SETTINGS] = (norm_vk(n), b.trim() == "1");
                            }
                        }
                    }
                }
                k if k.starts_with("k_") => {
                    if let Some(i) = KEY_DEFS.iter().position(|d| d.name == &k[2..]) {
                        if let Some((a, b)) = v.split_once(',') {
                            if let Ok(n) = a.trim().parse::<u16>() {
                                c.keys[i] = (norm_vk(n), b.trim() == "1");
                            }
                        }
                    }
                }
                "win_size_pct" => {
                    for (i, s) in v.split(',').take(SIZE_KEYS).enumerate() {
                        if let Ok(n) = s.trim().parse::<i32>() {
                            c.sizes[i] = if n <= SIZE_OFF { SIZE_OFF } else { n.clamp(SIZE_MIN, SIZE_MAXIMIZE) };
                        }
                    }
                }
                "resume" => c.resume = v == "1",
                "auto_folder" => c.auto_folder = v == "1",
                "topmost" => c.topmost = v == "1",
                "maximized" => c.maximized = v == "1",
                "hwdec" => c.hwdec = v == "1",
                "thumbs" => c.thumbs = v == "1",
                "show_chapters" => c.show_chapters = v == "1",
                "idle_autohide" => c.hide_idle = v == "1",
                "snap_cols" => c.snap_cols = v.parse().unwrap_or(4).clamp(1, 10),
                "snap_rows" => c.snap_rows = v.parse().unwrap_or(4).clamp(1, 20),
                "snap_width" => c.snap_width = v.parse().unwrap_or(1280).clamp(640, 3840),
                "snap_png" => c.snap_png = v == "1",
                "snap_info" => c.snap_info = v == "1",
                "snap_time" => c.snap_time = v == "1",
                "snap_font" => set_snap_font(v),
                "single" => c.single = v == "1",
                "remember_win" => c.remember_win = v == "1",
                "fit_video" => c.fit_video = v == "1",
                "p_vol_remember" => c.play.vol_remember = v == "1",
                "p_start_vol" => {
                    if let Ok(n) = v.parse::<i32>() {
                        c.play.start_vol = n.clamp(0, 100);
                    }
                }
                "p_start_speed" => {
                    if let Ok(n) = v.parse::<u8>() {
                        if (n as usize) < SPEEDS.len() {
                            c.play.start_speed = n;
                        }
                    }
                }
                "p_start_paused" => c.play.start_paused = v == "1",
                "p_seek_key" => {
                    if let Ok(n) = v.parse::<i32>() {
                        c.play.seek_key = n.clamp(1, 60);
                    }
                }
                "p_skip_sec" => {
                    if let Ok(n) = v.parse::<i32>() {
                        c.play.skip_sec = n.clamp(1, 300);
                    }
                }
                "p_vol_step" => {
                    if let Ok(n) = v.parse::<i32>() {
                        c.play.vol_step = n.clamp(1, 20);
                    }
                }
                "p_keep_open" => c.play.keep_open = v == "1",
                "p_hr_seek" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.hr_seek = n.min(2);
                    }
                }
                "p_loop_mode" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.loop_mode = n.min(2);
                    }
                }
                "p_alang" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.alang = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_slang" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.slang = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_alang2" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.alang2 = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_alang3" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.alang3 = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_slang2" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.slang2 = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_slang3" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.slang3 = n.min(LANG_CODES.len() as u8 - 1);
                    }
                }
                "p_sub_auto" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.sub_auto = n.min(3);
                    }
                }
                "p_audio_auto" => {
                    if let Ok(n) = v.parse::<u8>() {
                        c.play.audio_auto = n.min(3);
                    }
                }
                "v_hwdec_mode" => {
                    if let Some(n) = parse_idx(v, HWDEC_MODES.len()) {
                        c.video.hwdec_mode = n;
                    }
                }
                "v_vo" => {
                    if let Some(n) = parse_idx(v, VO_NAMES.len()) {
                        c.video.vo = n;
                    }
                }
                "v_gpu_ctx" => {
                    if let Some(n) = parse_idx(v, GPU_CTXS.len()) {
                        c.video.gpu_ctx = n;
                    }
                }
                "v_profile" => {
                    if let Some(n) = parse_idx(v, PROFILES.len()) {
                        c.video.profile = n;
                    }
                }
                "v_threads" => {
                    if let Some(n) = parse_idx(v, THREADS.len()) {
                        c.video.threads = n;
                    }
                }
                "v_framedrop" => {
                    if let Some(n) = parse_idx(v, FRAMEDROPS.len()) {
                        c.video.framedrop = n;
                    }
                }
                "v_skip_loop" => {
                    if let Some(n) = parse_idx(v, SKIP_LOOP.len()) {
                        c.video.skip_loop = n;
                    }
                }
                "v_fast" => c.video.fast = v == "1",
                "gpu_api" => {
                    c.video.gpu_api = match v.to_ascii_lowercase().as_str() {
                        "d3d11" => 1,
                        "vulkan" => 2,
                        "opengl" => 3,
                        _ => 0,
                    };
                }
                "sub_font" => set_sub_font(v),
                "audio_device" => set_audio_dev(v),
                "screenshot_dir" => set_shot_dir(v),
                "extra_opts" => set_extra_opts(&v.replace('\t', "\n")),
                "tonemap" => {
                    if let Ok(n) = v.parse::<u8>() {
                        if (n as usize) < TONEMAPS.len() {
                            c.tonemap = n;
                        }
                    }
                }
                "volume" => {
                    if let Ok(f) = v.parse::<f64>() {
                        c.vol = f.clamp(0.0, 200.0);
                    }
                }
                "mute" => c.mute = v == "1",
                "win_x" => x = v.parse::<i32>().ok(),
                "win_y" => y = v.parse::<i32>().ok(),
                "win_w" => w = v.parse::<i32>().ok(),
                "win_h" => h = v.parse::<i32>().ok(),
                "q_start_fs" => legacy_start_fs = v == "1",
                "q_sfsize" | "q_sbsize" | "q_smargin_x" => {
                    let (i, old) = match k {
                        "q_sfsize" => (Q_SFSIZE, 55),
                        "q_sbsize" => (Q_SBSIZE, 3),
                        _ => (Q_SMARGIN_X, 25),
                    };
                    if let Ok(n) = v.parse::<i32>() {
                        if n != old {
                            c.pic[i] = n.clamp(Q_DEFS[i].min, Q_DEFS[i].max);
                        }
                    }
                }
                _ => {
                    if let Some(i) = Q_DEFS.iter().position(|d| d.key == k) {
                        if let Ok(n) = v.parse::<i32>() {
                            c.pic[i] = n.clamp(Q_DEFS[i].min, Q_DEFS[i].max);
                            if i == Q_START_MODE {
                                start_mode_saved = true;
                            }
                        }
                    }
                }
            }
        }
        // 이전 설정에서 F1 을 다른 동작에 지정했으면 그 지정을 유지한다
        if !t.lines().any(|l| l.starts_with("k_about=")) && c.keys[..A_ABOUT].contains(&c.keys[A_ABOUT]) {
            c.keys[A_ABOUT] = (0, false);
        }
        if legacy_start_fs && !start_mode_saved {
            c.pic[Q_START_MODE] = 3;
        }
        if let (Some(x), Some(y), Some(w), Some(h)) = (x, y, w, h) {
            if w >= 200 && h >= 120 {
                c.win = Some((x, y, w, h));
            }
        }
        if !c.remember_win {
            c.win = None;
            c.maximized = false;
        }
    }
    c
}

fn save_cfg(c: &Cfg) {
    let mut t = String::new();
    t += &format!("resume={}\n", c.resume as u8);
    t += &format!("auto_folder={}\n", c.auto_folder as u8);
    t += &format!("volume={}\n", c.vol.round() as i32);
    t += &format!("mute={}\n", c.mute as u8);
    t += &format!("topmost={}\n", c.topmost as u8);
    t += &format!("maximized={}\n", c.maximized as u8);
    t += &format!("hwdec={}\n", c.hwdec as u8);
    t += &format!("tonemap={}\n", c.tonemap);
    t += &format!("thumbs={}\n", c.thumbs as u8);
    t += &format!("show_chapters={}\n", c.show_chapters as u8);
    t += &format!("idle_autohide={}\n", c.hide_idle as u8);
    t += &format!("snap_cols={}\nsnap_rows={}\nsnap_width={}\n", c.snap_cols, c.snap_rows, c.snap_width);
    t += &format!("snap_png={}\nsnap_info={}\nsnap_time={}\n", c.snap_png as u8, c.snap_info as u8, c.snap_time as u8);
    t += &format!("single={}\n", c.single as u8);
    t += &format!("remember_win={}\n", c.remember_win as u8);
    t += &format!("fit_video={}\n", c.fit_video as u8);
    let pl = &c.play;
    t += &format!("p_vol_remember={}\np_start_vol={}\np_start_speed={}\np_start_paused={}\n", pl.vol_remember as u8, pl.start_vol, pl.start_speed, pl.start_paused as u8);
    t += &format!("p_skip_sec={}\n", pl.skip_sec);
    t += &format!("p_seek_key={}\np_vol_step={}\np_keep_open={}\n", pl.seek_key, pl.vol_step, pl.keep_open as u8);
    t += &format!("p_hr_seek={}\np_loop_mode={}\np_alang={}\np_slang={}\n", pl.hr_seek, pl.loop_mode, pl.alang, pl.slang);
    t += &format!("p_alang2={}\np_alang3={}\np_slang2={}\np_slang3={}\n", pl.alang2, pl.alang3, pl.slang2, pl.slang3);
    t += &format!("p_sub_auto={}\np_audio_auto={}\n", pl.sub_auto, pl.audio_auto);
    for (i, d) in KEY_DEFS.iter().enumerate() {
        t += &format!("k_{}={},{}\n", d.name, c.keys[i].0, c.keys[i].1 as u8);
    }
    t += &format!("win_size_pct={}\n", c.sizes.map(|n| n.to_string()).join(","));
    let vd = &c.video;
    t += &format!("v_hwdec_mode={}\nv_vo={}\nv_gpu_ctx={}\nv_profile={}\n", vd.hwdec_mode, vd.vo, vd.gpu_ctx, vd.profile);
    t += &format!("v_threads={}\nv_framedrop={}\nv_fast={}\nv_skip_loop={}\n", vd.threads, vd.framedrop, vd.fast as u8, vd.skip_loop);
    if vd.gpu_api > 0 {
        t += &format!("gpu_api={}\n", GPU_APIS[(vd.gpu_api as usize).min(GPU_APIS.len() - 1)]);
    }
    for (i, d) in Q_DEFS.iter().enumerate() {
        t += &format!("{}={}\n", d.key, c.pic[i]);
    }
    let sf = sub_font();
    if !sf.is_empty() {
        t += &format!("sub_font={sf}\n");
    }
    let ad = audio_dev();
    if !ad.is_empty() {
        t += &format!("audio_device={ad}\n");
    }
    let eo = extra_opts();
    if !eo.is_empty() {
        t += &format!("extra_opts={}\n", eo.replace('\n', "\t"));
    }
    let nf = snap_font();
    if !nf.is_empty() {
        t += &format!("snap_font={nf}\n");
    }
    let sd = shot_dir();
    if !sd.is_empty() {
        t += &format!("screenshot_dir={sd}\n");
    }
    t += &subgen::ini_lines();
    t += &translate::ini_lines();
    if let Some((x, y, w, h)) = c.win {
        t += &format!("win_x={x}\nwin_y={y}\nwin_w={w}\nwin_h={h}\n");
    }
    RESUME.with(|r| {
        for (p, pos) in r.borrow().iter() {
            t += &format!("resume_item={pos:.1}|{p}\n");
        }
    });
    t += &format!("tab_view={}\n", tabs::VIEW.get());
    tabs::TABS.with(|tb| {
        for tab in tb.borrow().iter() {
            t += &format!("tab_name={}\n", tab.name);
            for f in &tab.files {
                t += &format!("list_item={f}\n");
            }
        }
        // 목록에 있는 파일의 전체 재생 시간(다음 실행 때 다시 조사하지 않도록)
        for f in tb.borrow().iter().flat_map(|x| &x.files) {
            if let Some(d) = dur_lookup(f) {
                t += &format!("dur_item={d:.1}|{f}\n");
            }
        }
    });
    for (u, title) in url_list() {
        if title.is_empty() {
            t += &format!("url_item={u}\n");
        } else {
            t += &format!("url_item={u}\t{title}\n");
        }
    }
    let _ = std::fs::write(exe_dir().join("MD_Player.ini"), t);
}

fn load_resume() {
    let mut v: Vec<(String, f64)> = Vec::new();
    let mut list: Vec<String> = Vec::new();
    let mut tb: Vec<tabs::Tab> = Vec::new();
    let mut view = 0usize;
    let mut durs_saved: Vec<(String, f64)> = Vec::new();
    let mut urls: Vec<(String, String)> = Vec::new();
    if let Ok(t) = std::fs::read_to_string(exe_dir().join("MD_Player.ini")) {
        for l in t.lines() {
            if let Some(r) = l.strip_prefix("dur_item=") {
                if let Some((d, path)) = r.split_once('|') {
                    if let Ok(d) = d.trim().parse::<f64>() {
                        if d > 0.0 && !path.trim().is_empty() {
                            durs_saved.push((path.trim().to_string(), d));
                        }
                    }
                }
            } else if let Some(r) = l.strip_prefix("resume_item=") {
                if let Some((p, path)) = r.split_once('|') {
                    if let Ok(pos) = p.trim().parse::<f64>() {
                        v.push((path.to_string(), pos));
                    }
                }
            } else if let Some(u) = l.strip_prefix("url_item=") {
                if !u.trim().is_empty() {
                    let (url, title) = u.trim().split_once('\t').unwrap_or((u.trim(), ""));
                    urls.push((url.trim().to_string(), title.trim().to_string()));
                }
            } else if let Some(f) = l.strip_prefix("list_item=") {
                if !f.trim().is_empty() {
                    match tb.last_mut() {
                        Some(t) => t.files.push(f.trim().to_string()),
                        None => list.push(f.trim().to_string()),
                    }
                }
            } else if let Some(n) = l.strip_prefix("tab_name=") {
                tb.push(tabs::Tab { name: n.trim().to_string(), files: Vec::new() });
            } else if let Some(n) = l.strip_prefix("tab_view=") {
                view = n.trim().parse().unwrap_or(0);
            }
        }
    }
    let (old_r, old_l) = (exe_dir().join("MD_Player_Resume.txt"), exe_dir().join("MD_Player_List.txt"));
    let mut migrated = false;
    if v.is_empty() {
        if let Ok(t) = std::fs::read_to_string(&old_r) {
            for l in t.lines() {
                if let Some((p, path)) = l.split_once('\t') {
                    if let Ok(pos) = p.parse::<f64>() {
                        v.push((path.to_string(), pos));
                    }
                }
            }
            migrated = true;
        }
    }
    if list.is_empty() {
        if let Ok(t) = std::fs::read_to_string(&old_l) {
            list.extend(t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()));
            migrated = true;
        }
    }
    RESUME.with(|r| *r.borrow_mut() = v);
    if tb.is_empty() {
        tb.push(tabs::Tab { name: "기본".into(), files: list });
    }
    let view = view.min(tb.len() - 1);
    tabs::PLAY.set(view);
    tabs::VIEW.set(view);
    tabs::TABS.with(|t| *t.borrow_mut() = tb);
    URL_LIST.with(|l| *l.borrow_mut() = urls);
    dur_preload(durs_saved);
    if migrated {
        save_cfg(&cfg());
        let _ = std::fs::remove_file(&old_r);
        let _ = std::fs::remove_file(&old_l);
    }
}

fn write_resume() {
    save_cfg(&cfg());
}

/// 재생 목록(파일 경로)을 MD_Player.ini 에 저장한다
fn save_playlist() {
    if !tabs::LOADED.get() {
        return;
    }
    let Some(files) = with_mpv_r(|m| {
        let n = m.get_property::<i64>("playlist/count").unwrap_or(0);
        (0..n).map(|i| m.get_property::<String>(&format!("playlist/{i}/filename")).unwrap_or_default()).collect::<Vec<String>>()
    }) else {
        return; // mpv 가 없으면 저장된 목록을 건드리지 않는다
    };
    let files: Vec<String> = files.into_iter().filter(|f| !f.is_empty()).collect();
    let same = tabs::TABS.with(|t| t.borrow()[tabs::PLAY.get()].files == files);
    if same {
        return;
    }
    tabs::TABS.with(|t| t.borrow_mut()[tabs::PLAY.get()].files = files);
    save_cfg(&cfg());
}

/// 저장해 둔 재생 목록을 목록에만 되살린다(자동 재생하지 않음)
fn restore_playlist() {
    tabs::LOADED.set(true);
    let files: Vec<String> = tabs::TABS.with(|t| t.borrow()[tabs::PLAY.get()].files.clone());
    for f in &files {
        mpv_cmd("loadfile", &[f.as_str(), "append"]);
    }
    if !files.is_empty() {
        LIST_DIRTY.with(|c| c.set(true));
        poke();
    }
}

fn same_path(a: &str, b: &str) -> bool {
    if ytdl::is_url(a) {
        a == b
    } else {
        a.eq_ignore_ascii_case(b)
    }
}

fn find_resume(path: &str) -> Option<f64> {
    RESUME.with(|r| r.borrow().iter().find(|(p, _)| same_path(p, path)).map(|(_, t)| *t))
}

/// 위치 저장: 너무 짧은 영상, 처음 10초 이내, 끝 15초 이내는 기록하지 않고 기존 기록도 지운다
fn save_resume(path: &str, pos: f64, dur: f64) {
    if path.is_empty() || path.contains("://") {
        return;
    }
    let keep = cfg().resume && dur >= 60.0 && pos >= 10.0 && pos <= dur - 15.0;
    RESUME.with(|r| {
        let mut v = r.borrow_mut();
        v.retain(|(p, _)| !same_path(p, path));
        if keep {
            v.insert(0, (path.to_string(), pos));
            v.truncate(300);
        }
    });
    write_resume();
}

// --- HDR 톤매핑 목록, ini 문자열 값, 파일 연결, 시크바 썸네일

const TONEMAPS: &[(&str, &str)] = &[
    ("자동 (mpv 기본)", "auto"),
    ("BT.2390", "bt.2390"),
    ("Spline", "spline"),
    ("Hable", "hable"),
    ("Reinhard", "reinhard"),
    ("Mobius", "mobius"),
];

/// MD_Player.ini의 문자열 값(gpu_api 등 직접 편집용 옵션)
fn ini_string(key: &str) -> Option<String> {
    let t = std::fs::read_to_string(exe_dir().join("MD_Player.ini")).ok()?;
    for line in t.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                let v = v.trim();
                if !v.is_empty() {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

fn abs_path(p: &str) -> String {
    let pb = PathBuf::from(p);
    if pb.is_absolute() || p.contains("://") {
        p.to_string()
    } else {
        std::env::current_dir().map(|d| d.join(&pb).to_string_lossy().into_owned()).unwrap_or_else(|_| p.to_string())
    }
}

unsafe fn reg_set(subkey: &str, name: &str, value: &str) {
    let mut hk = HKEY::default();
    let sk = HSTRING::from(subkey);
    if RegCreateKeyExW(HKEY_CURRENT_USER, &sk, 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut hk, None).0 != 0 {
        return;
    }
    let v: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
    let nm = HSTRING::from(name);
    let namep = if name.is_empty() { PCWSTR::null() } else { PCWSTR(nm.as_ptr()) };
    let _ = RegSetValueExW(hk, namep, 0, REG_SZ, Some(bytes));
    let _ = RegCloseKey(hk);
}

fn exe_file_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| String::from("MD_Player.exe"))
}

/// 현재 사용자(HKCU)에 파일 연결 정보를 등록한다
#[allow(dead_code)]
unsafe fn register_associations() {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if exe.is_empty() {
        return;
    }
    let cmd = format!("\"{exe}\" \"%1\"");
    let prog = "Software\\Classes\\MD_Player.Video";
    reg_set(prog, "", "MD 플레이어 미디어 파일");
    reg_set(&format!("{prog}\\DefaultIcon"), "", &format!("\"{exe}\",0"));
    reg_set(&format!("{prog}\\shell\\open\\command"), "", &cmd);
    let app = format!("Software\\Classes\\Applications\\{}", exe_file_name());
    reg_set(&app, "FriendlyAppName", "MD 플레이어");
    reg_set(&format!("{app}\\shell\\open\\command"), "", &cmd);
    let cap = "Software\\MD_Player\\Capabilities";
    reg_set(cap, "ApplicationName", "MD 플레이어");
    reg_set(cap, "ApplicationDescription", "동영상·음악 재생 프로그램");
    for e in VIDEO_EXTS {
        reg_set(&format!("{cap}\\FileAssociations"), &format!(".{e}"), "MD_Player.Video");
        reg_set(&format!("Software\\Classes\\.{e}\\OpenWithProgids"), "MD_Player.Video", "");
    }
    reg_set("Software\\RegisteredApplications", "MD_Player", cap);
    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
}

#[allow(dead_code)]
unsafe fn unregister_associations() {
    let app = format!("Software\\Classes\\Applications\\{}", exe_file_name());
    for k in ["Software\\Classes\\MD_Player.Video", app.as_str(), "Software\\MD_Player"] {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(k));
    }
    for e in VIDEO_EXTS {
        let _ = RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(format!("Software\\Classes\\.{e}\\OpenWithProgids")),
            &HSTRING::from("MD_Player.Video"),
        );
    }
    let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\RegisteredApplications"), &HSTRING::from("MD_Player"));
    explorer::disconnect_all_silent();
}

struct ThumbShared {
    path: String,
    req: Option<(i64, f64)>,
    cache: HashMap<i64, (u32, u32, Vec<u8>)>,
    version: u64,
    failed: bool,
}

static THUMB: std::sync::OnceLock<(Mutex<ThumbShared>, Condvar)> = std::sync::OnceLock::new();
static THUMB_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn thumb() -> &'static (Mutex<ThumbShared>, Condvar) {
    THUMB.get_or_init(|| {
        (
            Mutex::new(ThumbShared { path: String::new(), req: None, cache: HashMap::new(), version: 0, failed: false }),
            Condvar::new(),
        )
    })
}

fn thumb_lock() -> std::sync::MutexGuard<'static, ThumbShared> {
    thumb().0.lock().unwrap_or_else(|e| e.into_inner())
}

fn thumb_set_path(p: &str) {
    let mut g = thumb_lock();
    if g.path != p {
        g.path = p.to_string();
        g.cache.clear();
        g.req = None;
        g.failed = false;
        g.version += 1;
    }
}

fn thumb_request(key: i64, t: f64) {
    if !cfg().thumbs {
        return;
    }
    if !THUMB_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        std::thread::spawn(thumb_worker);
    }
    {
        let mut g = thumb_lock();
        if g.failed || g.path.is_empty() || g.path.contains("://") || g.cache.contains_key(&key) {
            return;
        }
        g.req = Some((key, t));
    }
    thumb().1.notify_one();
}

fn thumb_nearest(key: i64) -> Option<i64> {
    let g = thumb_lock();
    g.cache.keys().min_by_key(|k| (**k - key).abs()).copied()
}

fn thumb_version() -> u64 {
    thumb_lock().version
}

fn thumb_info(key: i64) -> Option<(u32, u32)> {
    thumb_lock().cache.get(&key).map(|(w, h, _)| (*w, *h))
}

fn thumb_with<R>(key: i64, f: impl FnOnce(u32, u32, &[u8]) -> R) -> Option<R> {
    let g = thumb_lock();
    g.cache.get(&key).map(|(w, h, d)| f(*w, *h, d))
}

fn thumb_dir() -> PathBuf {
    std::env::temp_dir().join(format!("MD_Player_thumb_{}", std::process::id()))
}

fn clear_dir(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn newest_jpg(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x.to_string_lossy().eq_ignore_ascii_case("jpg")).unwrap_or(false) {
                if best.as_ref().map(|b| p > *b).unwrap_or(true) {
                    best = Some(p);
                }
            }
        }
    }
    best
}

fn thumb_worker() {
    let dir = thumb_dir();
    let _ = std::fs::create_dir_all(&dir);
    let dir_s = dir.to_string_lossy().into_owned();
    let mpv = match Mpv::with_initializer(|init| {
        init.set_property("vo", "image")?;
        init.set_property("vo-image-format", "jpg")?;
        init.set_property("vo-image-outdir", dir_s.as_str())?;
        Ok(())
    }) {
        Ok(m) => m,
        Err(_) => {
            thumb_lock().failed = true;
            return;
        }
    };
    for (k, v) in [
        ("ao", "null"),
        ("aid", "no"),
        ("sid", "no"),
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("hr-seek", "yes"),
        ("hwdec", "no"),
        ("vf", "scale=240:-2"),
    ] {
        let _ = mpv.set_property(k, v);
    }
    let _ = mpv.set_property("vo-image-jpeg-quality", 75i64);
    let _ = mpv.set_property("ytdl", "no");
    let _ = mpv.set_property("pause", true);

    let (lock, cv) = thumb();
    let mut loaded = String::new();
    let mut fails = 0;
    loop {
        let (path, key, t) = {
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some((k, t)) = g.req.take() {
                    break (g.path.clone(), k, t);
                }
                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        if path.is_empty() || path.contains("://") {
            continue;
        }
        if loaded != path {
            clear_dir(&dir);
            let _ = mpv.command("loadfile", &[path.as_str(), "replace"]);
            let t0 = Instant::now();
            let mut ok = false;
            while t0.elapsed() < Duration::from_secs(6) {
                if mpv.get_property::<f64>("duration").unwrap_or(0.0) > 0.0 {
                    ok = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if !ok {
                let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                if g.path == path {
                    g.failed = true;
                }
                continue;
            }
            loaded = path.clone();
            std::thread::sleep(Duration::from_millis(250));
        }
        clear_dir(&dir);
        let _ = mpv.command("seek", &[&format!("{t:.2}"), "absolute+exact"]);
        let t0 = Instant::now();
        let mut data: Option<Vec<u8>> = None;
        while t0.elapsed() < Duration::from_millis(2500) {
            if let Some(p) = newest_jpg(&dir) {
                std::thread::sleep(Duration::from_millis(40));
                if let Ok(b) = std::fs::read(&p) {
                    if !b.is_empty() {
                        data = Some(b);
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let Some(bytes) = data else {
            fails += 1;
            if fails >= 2 {
                let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
                if g.path == path {
                    g.failed = true;
                }
            }
            continue;
        };
        fails = 0;
        if let Ok(img) = image::load_from_memory(&bytes) {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            let mut bgra = rgba.into_raw();
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            if g.path == path {
                if g.cache.len() > 400 {
                    g.cache.clear();
                }
                g.cache.insert(key, (w, h, bgra));
                g.version += 1;
            }
        }
    }
}

struct DurShared {
    cache: HashMap<String, f64>, // 경로 -> 길이(초)
    queue: std::collections::VecDeque<String>,
    version: u64,
}

static DURS: std::sync::OnceLock<(Mutex<DurShared>, Condvar)> = std::sync::OnceLock::new();
static DUR_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn durs() -> &'static (Mutex<DurShared>, Condvar) {
    DURS.get_or_init(|| {
        (
            Mutex::new(DurShared { cache: HashMap::new(), queue: std::collections::VecDeque::new(), version: 0 }),
            Condvar::new(),
        )
    })
}

/// 이미 알아낸 길이(초)
fn dur_lookup(path: &str) -> Option<f64> {
    let g = durs().0.lock().unwrap_or_else(|e| e.into_inner());
    g.cache.get(path).copied().filter(|&d| d > 0.0)
}

fn dur_version() -> u64 {
    durs().0.lock().unwrap_or_else(|e| e.into_inner()).version
}

/// 길이를 모르는 파일들을 조사 대기열에 넣는다(인터넷 주소는 제외)
fn dur_request(paths: &[String]) {
    let (lock, cv) = durs();
    let mut added = false;
    {
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        for p in paths {
            if p.is_empty() || p.contains("://") || g.cache.contains_key(p) || g.queue.contains(p) {
                continue;
            }
            g.queue.push_back(p.clone());
            added = true;
        }
    }
    if added {
        if !DUR_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            std::thread::spawn(dur_worker);
        }
        cv.notify_all();
    }
}

/// ini 에 저장해 둔 길이를 불러와 캐시에 넣는다(이 파일들은 다시 조사하지 않는다)
fn dur_preload(items: Vec<(String, f64)>) {
    if items.is_empty() {
        return;
    }
    let mut g = durs().0.lock().unwrap_or_else(|e| e.into_inner());
    for (p, d) in items {
        g.cache.insert(p, d);
    }
    g.version += 1;
}

/// 조사할 파일이 더 남아 있지 않은가
fn dur_idle() -> bool {
    durs().0.lock().unwrap_or_else(|e| e.into_inner()).queue.is_empty()
}

/// 재생 중인 파일처럼 이미 길이를 알고 있을 때 바로 기록한다
fn dur_note(path: &str, d: f64) {
    if path.is_empty() || !(d > 0.0) {
        return;
    }
    let mut g = durs().0.lock().unwrap_or_else(|e| e.into_inner());
    let same = g.cache.get(path).map(|&v| (v - d).abs() < 0.5).unwrap_or(false);
    if !same {
        g.cache.insert(path.to_string(), d);
        g.version += 1;
    }
}

fn dur_worker() {
    let mpv = match Mpv::with_initializer(|init| {
        init.set_property("vo", "null")?;
        Ok(())
    }) {
        Ok(m) => m,
        Err(_) => return,
    };
    for (k, v) in [
        ("ao", "null"),
        ("aid", "no"),
        ("sid", "no"),
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("hwdec", "no"),
        ("audio-display", "no"),
    ] {
        let _ = mpv.set_property(k, v);
    }
    let _ = mpv.set_property("ytdl", "no");
    let _ = mpv.set_property("pause", true);
    let (lock, cv) = durs();
    loop {
        let path = {
            let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(p) = g.queue.pop_front() {
                    break p;
                }
                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        if lock.lock().unwrap_or_else(|e| e.into_inner()).cache.contains_key(&path) {
            continue;
        }
        let _ = mpv.command("loadfile", &[path.as_str(), "replace"]);
        let t0 = Instant::now();
        let mut d = 0.0;
        while t0.elapsed() < Duration::from_secs(5) {
            let v = mpv.get_property::<f64>("duration").unwrap_or(0.0);
            if v > 0.0 {
                d = v;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        // 다음 파일을 열 때 앞 파일의 길이가 남아 있지 않게 비운다
        let _ = mpv.command("stop", &[]);
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        g.cache.entry(path).or_insert(d);
        g.version += 1;
    }
}

fn get() -> St {
    S.with(|c| c.get())
}

/// 상태를 짧게 빌려 수정한다
fn st<R>(f: impl FnOnce(&mut St) -> R) -> R {
    S.with(|c| {
        let mut v = c.get();
        let r = f(&mut v);
        c.set(v);
        r
    })
}

fn sc(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

// 하단 컨트롤 바 크기 비율
fn ctl_pct() -> i64 {
    (cfg().pic[Q_CTL_PCT] as i64).clamp(50, 176) * 85
}

/// 영상 위에 겹치는 카드(컨트롤 바·재생 목록·전체 화면 제목 줄)의 바탕 불투명도(0.3~1.0)
fn card_k() -> f32 {
    (cfg().pic[Q_CTL_OPACITY] as f32 / 100.0).clamp(0.3, 1.0)
}

/// "바탕 알아내기"용 그리기에서 바탕색에 더하는 값(채널마다)
const PROBE_ADD: i32 = 200;

thread_local! {
    /// 참이면 지금 그리는 것은 "바탕 알아내기"용이다: 바탕색만 PROBE_ADD 만큼 밝게 바뀌고 나머지는 똑같이 그린다
    static PROBING: Cell<bool> = const { Cell::new(false) };
    /// 마지막으로 반영한 불투명도 설정값(바뀌면 바로 다시 합성한다)
    static OPACITY_LAST: Cell<i32> = const { Cell::new(i32::MIN) };
    /// 재생 목록 카드가 영상 위에 겹쳐 떠 있는지(창 밖에 뜰 때는 불투명 카드)
    static LIST_ON_VIDEO: Cell<bool> = const { Cell::new(false) };
}

/// 카드 바탕을 칠하는 색은 이 함수로 감싼다
fn pbg(c: COLORREF) -> COLORREF {
    if PROBING.with(|f| f.get()) {
        let a = PROBE_ADD as u32;
        rgb(
            ((c.0 & 0xFF) + a).min(255) as u8,
            (((c.0 >> 8) & 0xFF) + a).min(255) as u8,
            (((c.0 >> 16) & 0xFF) + a).min(255) as u8,
        )
    } else {
        c
    }
}

/// 같은 그림을 바탕색만 바꿔 두 번 그린 결과의 같은 위치 화소 두 개에서, 그 화소가 "바탕 그대로"인 비율(0~1)을 구한다
fn bg_frac(p1: u32, p2: u32) -> f32 {
    let d = (((p1 >> 16) & 255) as i32 - ((p2 >> 16) & 255) as i32).abs()
        + (((p1 >> 8) & 255) as i32 - ((p2 >> 8) & 255) as i32).abs()
        + ((p1 & 255) as i32 - (p2 & 255) as i32).abs();
    let u = d as f32 / (3 * PROBE_ADD) as f32;
    if u > 0.985 {
        1.0
    } else if u < 0.015 {
        0.0
    } else {
        u
    }
}

fn px_f(p: u32) -> [f32; 3] {
    [((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32]
}

/// 알파가 이미 곱해진 색(premultiplied)을 0xAARRGGBB 로 묶는다
fn pack_pre(c: [f32; 3], a: f32) -> u32 {
    let a8 = (a * 255.0).round().clamp(0.0, 255.0);
    let q = |v: f32| v.round().clamp(0.0, a8) as u32;
    ((a8 as u32) << 24) | (q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2])
}

fn cdpi(dpi: u32) -> u32 {
    ((dpi as i64 * ctl_pct() / 10000).max(1)) as u32
}

// 컨트롤 바 안의 시간 글자 영역 너비(너무 작아지면 글자가 잘리므로 최소 너비 보장)
#[allow(dead_code)]
fn ctl_tw(dpi: u32) -> i32 {
    sc(62, dpi).max(sc(40, (dpi as i64 * 10000 / ctl_pct()) as u32))
}

fn lo(l: LPARAM) -> i32 {
    (l.0 as u32 & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l.0 as u32 >> 16) & 0xFFFF) as u16 as i16 as i32
}
fn in_rect(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}
fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

// --- mpv 도우미

fn with_mpv_r<R>(f: impl FnOnce(&Mpv) -> R) -> Option<R> {
    PLAYER.with(|p| match p.try_borrow() {
        Ok(g) => g.as_ref().map(|m| f(m)),
        Err(_) => None,
    })
}

fn with_mpv<F: FnOnce(&Mpv)>(f: F) {
    let _ = with_mpv_r(f);
}

fn mpv_cmd(name: &str, args: &[&str]) {
    with_mpv(|m| {
        let _ = m.command(name, args);
    });
}

fn poll_mpv() -> Option<(f64, f64, bool, bool, f64, bool, f64, i64, f64, f64)> {
    with_mpv_r(|m| {
        let pos = m.get_property::<f64>("time-pos").unwrap_or(0.0);
        let dur = m.get_property::<f64>("duration").unwrap_or(0.0);
        let paused = m.get_property::<bool>("pause").unwrap_or(false);
        let idle = m.get_property::<bool>("idle-active").unwrap_or(true);
        let vol = m.get_property::<f64>("volume").unwrap_or(100.0);
        let mute = m.get_property::<bool>("mute").unwrap_or(false);
        let speed = m.get_property::<f64>("speed").unwrap_or(1.0);
        let plc = m.get_property::<i64>("playlist-count").unwrap_or(0);
        let aa = m.get_property::<f64>("ab-loop-a").ok().filter(|v| *v >= 0.0).unwrap_or(-1.0);
        let ab = m.get_property::<f64>("ab-loop-b").ok().filter(|v| *v >= 0.0).unwrap_or(-1.0);
        (pos, dur, paused, idle, vol, mute, speed, plc, aa, ab)
    })
}

/// 타이틀 바 배지 글자: 해상도(4K/1080p...), HDR 여부, 프레임 수
fn poll_video_info() -> String {
    with_mpv_r(|m| {
        let w = m.get_property::<i64>("video-params/w").unwrap_or(0);
        let h = m.get_property::<i64>("video-params/h").unwrap_or(0);
        if w <= 0 || h <= 0 {
            return String::new();
        }
        let fps = m
            .get_property::<f64>("container-fps")
            .ok()
            .filter(|v| *v > 0.0)
            .or_else(|| m.get_property::<f64>("estimated-vf-fps").ok())
            .unwrap_or(0.0);
        let gamma = m.get_property::<String>("video-params/gamma").unwrap_or_default();
        let hdr = gamma == "pq" || gamma == "hlg";
        let res = if h >= 2160 || w >= 3800 {
            String::from("4K")
        } else if h >= 1440 {
            String::from("1440p")
        } else if h >= 1080 {
            String::from("1080p")
        } else if h >= 720 {
            String::from("720p")
        } else {
            format!("{h}p")
        };
        let mut t = res;
        if hdr {
            t.push_str(" HDR");
        }
        if fps > 0.0 {
            if (fps - fps.round()).abs() < 0.02 {
                t.push_str(&format!(" \u{2022} {}fps", fps.round() as i64));
            } else {
                t.push_str(&format!(" \u{2022} {:.2}fps", fps));
            }
        }
        t
    })
    .unwrap_or_default()
}

/// 현재 영상의 챕터 시작 시간들
fn poll_chapters() -> Vec<f64> {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("chapter-list/count").unwrap_or(0).clamp(0, 500);
        (0..n).filter_map(|i| m.get_property::<f64>(&format!("chapter-list/{i}/time")).ok()).collect::<Vec<f64>>()
    })
    .unwrap_or_default()
}

fn poll_path() -> Option<String> {
    with_mpv_r(|m| m.get_property::<String>("path").unwrap_or_default())
}

fn cfg_update(f: impl FnOnce(&mut Cfg)) -> Cfg {
    let mut c = cfg();
    f(&mut c);
    CFG.with(|x| x.set(c));
    c
}

fn osd(msg: &str) {
    let ms = OSD_MS[(cfg().pic[Q_OSD_TIME].max(0) as usize).min(OSD_MS.len() - 1)];
    mpv_cmd("show-text", &[msg, ms.to_string().as_str()]);
    STAGE_OSD.with(|c| c.set(false));
    let s = get();
    if s.idle && !s.video.0.is_null() {
        IDLE_OSD.with(|c| *c.borrow_mut() = Some((msg.to_string(), Instant::now() + Duration::from_millis(ms as u64))));
        unsafe {
            let _ = InvalidateRect(s.video, None, false);
        }
    }
}

thread_local! {
    /// 빈 화면에 표시 중인 OSD 문구와 사라질 시각
    static IDLE_OSD: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
}

/// 표시 시간이 지났거나 재생이 시작되면 빈 화면의 OSD 문구를 지운다(타이머에서 부른다)
fn idle_osd_tick() {
    let s = get();
    let expired = IDLE_OSD.with(|c| c.borrow().as_ref().is_some_and(|(_, until)| (!s.idle && !STAGE_OSD.with(|c| c.get())) || Instant::now() >= *until));
    if expired {
        IDLE_OSD.with(|c| *c.borrow_mut() = None);
        if !s.video.0.is_null() {
            unsafe {
                let _ = InvalidateRect(s.video, None, false);
            }
        }
    }
}

/// 빈 화면 왼쪽 위에 OSD 문구를 그린다
unsafe fn draw_idle_osd(hdc: HDC, rc: RECT) {
    let Some(msg) = IDLE_OSD.with(|c| c.borrow().as_ref().map(|(m, _)| m.clone())) else { return };
    let c = cfg();
    let h = rc.bottom - rc.top;
    let scale = |v: i32| v * h / 720;
    let color = |i: usize| {
        let text = q_value(&Q_DEFS[i], c.pic[i]);
        let v = u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0xFF_FFFF);
        rgb(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
    };
    let face = HSTRING::from(q_value(&Q_DEFS[Q_OSD_FONT], c.pic[Q_OSD_FONT]));
    let weight = if c.pic[Q_OSD_BOLD] != 0 { 700 } else { 400 };
    let font = CreateFontW(
        -scale(c.pic[Q_OSD_SIZE]).max(12), 0, 0, 0, weight, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        PCWSTR(face.as_ptr()),
    );
    let margin = scale(22).max(8);
    // 영상 위에 겹쳐 뜨는 타이틀 바에 가려지지 않게 그 바로 아래에서 시작한다
    let lay_top = get().lay.top;
    let th = if bars_fixed() { 0 } else { (lay_top.bottom - lay_top.top).max(0) };
    let area = rect(rc.left + margin, rc.top + th + scale(22 + 4), rc.right - margin, rc.bottom - margin);
    let flags = DT_LEFT | DT_TOP | DT_WORDBREAK | DT_NOPREFIX;
    let border = if c.pic[Q_OSD_BSIZE] > 0 { scale(c.pic[Q_OSD_BSIZE]).max(1) } else { 0 };
    if border > 0 {
        let col = color(Q_OSD_BCOLOR);
        for dx in [-1, 0, 1] {
            for dy in [-1, 0, 1] {
                if dx != 0 || dy != 0 {
                    let r = rect(area.left + dx * border, area.top + dy * border, area.right + dx * border, area.bottom + dy * border);
                    draw_text(hdc, font, &msg, &r, col, flags);
                }
            }
        }
    }
    draw_text(hdc, font, &msg, &area, color(Q_OSD_COLOR), flags);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

thread_local! {
    static INFO_OSD: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// 영상 정보 OSD 에 보여 줄 문구
fn info_text(m: &Mpv) -> String {
    let s = |k: &str| m.get_property::<String>(k).ok().filter(|v| !v.is_empty());
    let i = |k: &str| m.get_property::<i64>(k).ok().filter(|v| *v > 0);
    let f = |k: &str| m.get_property::<f64>(k).ok().filter(|v| v.is_finite() && *v > 0.0);
    let rate = |v: f64| if v >= 1_000_000.0 { format!("{:.1} Mbps", v / 1_000_000.0) } else { format!("{:.0} kbps", v / 1000.0) };
    let mut lines = Vec::new();
    let mut push = |label: &str, parts: Vec<Option<String>>| {
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        if !parts.is_empty() {
            lines.push(format!("{label}: {}", parts.join(" / ")));
        }
    };
    push("파일", vec![s("filename")]);
    let size = i("file-size").map(|v| {
        let mb = v as f64 / 1_048_576.0;
        if mb >= 1024.0 { format!("{:.2} GB", mb / 1024.0) } else { format!("{mb:.1} MB") }
    });
    push("형식", vec![s("file-format"), size]);
    let dim = i("video-params/w").zip(i("video-params/h")).map(|(w, h)| format!("{w}x{h}"));
    let fps = f("container-fps").or_else(|| f("estimated-vf-fps")).map(|v| format!("{v:.3} fps"));
    push("영상", vec![s("video-codec"), dim, fps, f("video-bitrate").map(rate)]);
    if i("video-params/w").is_some() {
        let hw = s("hwdec-current").filter(|v| v != "no").unwrap_or_else(|| "사용 안 함".to_string());
        push("하드웨어 디코딩", vec![Some(hw)]);
        let n = |k: &str| m.get_property::<i64>(k).unwrap_or(0);
        push("드롭 프레임", vec![Some(format!("출력 {}", n("frame-drop-count"))), Some(format!("디코더 {}", n("decoder-frame-drop-count")))]);
    }
    let ch = i("audio-params/channel-count").map(|v| format!("{v}채널"));
    let hz = i("audio-params/samplerate").map(|v| format!("{v} Hz"));
    push("오디오", vec![s("audio-codec-name"), ch, hz, f("audio-bitrate").map(rate)]);
    if i("video-params/w").is_some() {
        let gamma = s("video-params/gamma");
        let hdr = gamma.as_deref().map(|g| match g {
            "pq" => "HDR (PQ)",
            "hlg" => "HDR (HLG)",
            _ => "SDR",
        }.to_string());
        push("화질", vec![hdr, s("video-params/primaries"), s("video-params/colormatrix")]);
        let pix = s("video-params/hw-pixelformat").or_else(|| s("video-params/pixelformat"));
        let aspect = f("video-params/aspect").map(|v| format!("화면 비율 {v:.2}:1"));
        let rotate = i("video-params/rotate").map(|v| format!("회전 {v}°"));
        push("색 형식", vec![pix, aspect, rotate]);
        let dim = |k: &str| m.get_property::<i64>(&format!("osd-dimensions/{k}")).unwrap_or(0);
        let (w, h) = (dim("w") - dim("ml") - dim("mr"), dim("h") - dim("mt") - dim("mb"));
        let size = (w > 0 && h > 0).then(|| format!("{w}x{h}"));
        let zoom = i("video-params/dw").filter(|_| w > 0).map(|dw| format!("원본의 {:.0}%", w as f64 * 100.0 / dw as f64));
        push("화면 출력", vec![size, zoom]);
        let real = f("estimated-vf-fps").map(|v| format!("실제 {v:.3} fps"));
        let display = f("display-fps").map(|v| format!("모니터 {v:.2} Hz"));
        let delayed = format!("지연 프레임 {}", m.get_property::<i64>("vo-delayed-frame-count").unwrap_or(0));
        push("출력 속도", vec![real, display, Some(delayed)]);
    }
    if i("current-tracks/audio/id").is_some() {
        push("오디오 트랙", vec![s("current-tracks/audio/lang"), s("current-tracks/audio/title")]);
        let device = s("audio-device").map(|name| {
            if name == "auto" {
                return "자동".to_string();
            }
            let n = m.get_property::<i64>("audio-device-list/count").unwrap_or(0);
            (0..n)
                .find(|k| s(&format!("audio-device-list/{k}/name")).as_deref() == Some(name.as_str()))
                .and_then(|k| s(&format!("audio-device-list/{k}/description")))
                .unwrap_or(name)
        });
        push("출력 장치", vec![device]);
        let out_hz = i("audio-out-params/samplerate").map(|v| format!("{v} Hz"));
        let out_ch = i("audio-out-params/channel-count").map(|v| format!("{v}채널"));
        push("오디오 출력", vec![s("current-ao"), out_ch, out_hz]);
    }
    let avsync = m.get_property::<f64>("avsync").ok().map(|v| format!("A/V 차이 {v:+.3}초"));
    let cache = f("demuxer-cache-duration").map(|v| format!("버퍼 {v:.1}초"));
    let net = i("cache-speed").map(|v| format!("수신 {:.1} MB/s", v as f64 / 1_048_576.0));
    push("동기/버퍼", vec![avsync, cache, net]);
    let num = |k: &str| m.get_property::<f64>(k).unwrap_or(0.0);
    push("재생 설정", vec![
        Some(format!("배속 {}", speed_label(num("speed")))),
        Some(format!("볼륨 {:.0}%", num("volume"))),
        Some(format!("자막 싱크 {:+.1}초", num("sub-delay"))),
        Some(format!("오디오 싱크 {:+.0}ms", num("audio-delay") * 1000.0)),
    ]);
    let chapter = m.get_property::<i64>("chapter").ok().filter(|v| *v >= 0).zip(i("chapters")).map(|(c, n)| format!("{} / {n}", c + 1));
    push("챕터", vec![chapter, s("chapter-metadata/by-key/title")]);
    push("태그", vec![s("metadata/by-key/title"), s("metadata/by-key/artist")]);
    lines.join("\n")
}

/// osd-msg1 은 다른 OSD 문구가 없는 동안 계속 보이므로 정보 화면에 쓴다
fn info_osd_set(text: &str) {
    // mpv 는 osd-msg1 의 "\" 를 먼저 C 방식 이스케이프로 풀고 "$" 는 속성 치환에 쓰므로 둘 다 겹쳐 쓴다
    let msg = text.replace('\\', "\\\\").replace('$', "$$");
    mpv_cmd("set", &["osd-msg1", msg.as_str()]);
}

fn info_osd_refresh() {
    if let Some(text) = with_mpv_r(info_text) {
        info_osd_set(&text);
    }
    INFO_OSD.with(|c| c.set(Some(Instant::now())));
}

fn info_osd_off() {
    INFO_OSD.with(|c| c.set(None));
    info_osd_set("");
}

fn toggle_info_osd() {
    if get().idle {
        osd("재생 중인 파일이 없습니다");
        return;
    }
    if INFO_OSD.with(|c| c.get()).is_some() {
        info_osd_off();
        return;
    }
    mpv_cmd("show-text", &["", "0"]);
    info_osd_refresh();
}

/// 켜 둔 동안 0.5초마다 값을 갱신한다
fn info_osd_tick() {
    let Some(last) = INFO_OSD.with(|c| c.get()) else { return };
    if get().idle {
        info_osd_off();
    } else if last.elapsed() >= Duration::from_millis(500) {
        info_osd_refresh();
    }
}

/// 방향키 이동 단축키: 이동하고 옮겨 간 위치를 알려 준다
fn seek_key(sec: f64) {
    let (pos, dur) = with_mpv_r(|m| {
        (m.get_property::<f64>("time-pos").ok(), m.get_property::<f64>("duration").unwrap_or(0.0))
    })
    .unwrap_or((None, 0.0));
    seek_rel(sec);
    if let Some(pos) = pos {
        let to = (pos + sec).max(0.0);
        let to = if dur > 0.0 { to.min(dur) } else { to };
        osd(&format!("이동: {sec:+}초 ({} / {})", fmt_time(to), fmt_time(dur)));
    }
}

/// 재생 중일 때만 문구를 띄운다
fn osd_playing(msg: &str) {
    if !get().idle {
        osd(msg);
    }
}

struct Track {
    id: i64,
    name: String,
    selected: bool,
}

fn tracks(kind: &str) -> Vec<Track> {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("track-list/count").unwrap_or(0);
        let mut out = Vec::new();
        let mut k = 0;
        for i in 0..n {
            let ty = m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default();
            if ty != kind {
                continue;
            }
            k += 1;
            let id = m.get_property::<i64>(&format!("track-list/{i}/id")).unwrap_or(0);
            let lang = m.get_property::<String>(&format!("track-list/{i}/lang")).unwrap_or_default();
            let title = m.get_property::<String>(&format!("track-list/{i}/title")).unwrap_or_default();
            let codec = m.get_property::<String>(&format!("track-list/{i}/codec")).unwrap_or_default();
            let ext = m.get_property::<bool>(&format!("track-list/{i}/external")).unwrap_or(false);
            let sel = m.get_property::<bool>(&format!("track-list/{i}/selected")).unwrap_or(false);
            let mut name = format!("{k}. {}", if lang.is_empty() { "알 수 없음" } else { lang.as_str() });
            if !title.is_empty() {
                name += &format!(" - {title}");
            }
            if !codec.is_empty() {
                name += &format!(" ({codec})");
            }
            if ext {
                name += " [외부]";
            }
            out.push(Track { id, name, selected: sel });
        }
        out
    })
    .unwrap_or_default()
}

// --- 외부 자막 인코딩 보정 (smi/sami 등이 CP949로 저장된 경우 한글 깨짐 방지)
thread_local! {
    static SUBFIX_SIG: RefCell<(String, i64)> = RefCell::new((String::new(), -1));
    static SUBFIX_DONE: RefCell<Vec<String>> = RefCell::new(Vec::new());
}

fn subfix_dir() -> PathBuf {
    std::env::temp_dir().join(format!("MD_Player_subs_{}", std::process::id()))
}

/// 설정의 "문자 인코딩" 번호에 맞는 코드 페이지
fn subfix_codepage() -> Option<u32> {
    match cfg().pic[Q_SCODEPAGE].max(0) {
        0 => Some(949),
        2 => Some(932),
        3 => Some(936),
        4 => Some(950),
        5 => Some(1252),
        _ => None,
    }
}

/// UTF-8이 아닌 바이트를 코드 페이지로 해석해 UTF-8 문자열로 바꾼다
fn bytes_to_utf8(data: &[u8], cp: u32) -> Option<String> {
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    if data.is_empty() {
        return None;
    }
    unsafe {
        let n = MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), data, None);
        if n <= 0 {
            return None;
        }
        let mut w = vec![0u16; n as usize];
        let m = MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), data, Some(&mut w));
        if m <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&w[..m as usize]))
    }
}

/// 영상이 바뀌거나 자막 트랙 수가 바뀌었을 때만 훑어서, UTF-8이 아닌 외부 텍스트 자막을 변환본으로 바꾼다
fn fix_external_sub_encoding() {
    let cp = match subfix_codepage() {
        Some(c) => c,
        None => return,
    };
    let path = CUR_PATH.with(|c| c.borrow().clone());
    let count = with_mpv_r(|m| m.get_property::<i64>("track-list/count").unwrap_or(0)).unwrap_or(0);
    let same = SUBFIX_SIG.with(|g| {
        let mut g = g.borrow_mut();
        if g.0 == path && g.1 == count {
            true
        } else {
            *g = (path.clone(), count);
            false
        }
    });
    if same || count == 0 {
        return;
    }
    let found: Vec<(i64, String, bool)> = with_mpv_r(|m| {
        let mut v = Vec::new();
        for i in 0..count {
            let ty = m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default();
            if ty != "sub" {
                continue;
            }
            let ext = m.get_property::<bool>(&format!("track-list/{i}/external")).unwrap_or(false);
            if !ext {
                continue;
            }
            let file = m.get_property::<String>(&format!("track-list/{i}/external-filename")).unwrap_or_default();
            let id = m.get_property::<i64>(&format!("track-list/{i}/id")).unwrap_or(0);
            let sel = m.get_property::<bool>(&format!("track-list/{i}/selected")).unwrap_or(false);
            if !file.is_empty() && id > 0 {
                v.push((id, file, sel));
            }
        }
        v
    })
    .unwrap_or_default();

    for (id, file, sel) in found {
        let low = file.to_lowercase();
        let is_text = [".smi", ".sami", ".srt", ".sub", ".txt", ".vtt"].iter().any(|e| low.ends_with(e));
        if !is_text || file.contains("://") {
            continue;
        }
        if SUBFIX_DONE.with(|d| d.borrow().contains(&file)) {
            continue;
        }
        SUBFIX_DONE.with(|d| d.borrow_mut().push(file.clone()));
        let data = match std::fs::read(&file) {
            Ok(d) => d,
            Err(_) => continue,
        };
        if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) {
            continue;
        }
        let body = if data.starts_with(&[0xEF, 0xBB, 0xBF]) { &data[3..] } else { &data[..] };
        if std::str::from_utf8(body).is_ok() {
            continue;
        }
        let text = match bytes_to_utf8(body, cp) {
            Some(t) => t,
            None => continue,
        };
        let dir = subfix_dir();
        let _ = std::fs::create_dir_all(&dir);
        let name = Path::new(&file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| String::from("sub.smi"));
        let out = dir.join(format!("{}_{}", id, name));
        if std::fs::write(&out, text.as_bytes()).is_err() {
            continue;
        }
        let outs = out.to_string_lossy().into_owned();
        // 변환본을 먼저 붙이고 원본 트랙을 뺀다(원본이 선택돼 있었으면 변환본을 선택)
        mpv_cmd("sub-add", &[outs.as_str(), if sel { "select" } else { "auto" }, name.as_str()]);
        mpv_cmd("sub-remove", &[id.to_string().as_str()]);
    }
}

thread_local! {
    static SUBMARGIN_LAST: Cell<i32> = const { Cell::new(-1) };
}

/// 컨트롤 바를 띄웠을 때 쓸 sub-margin-y. 자막이 바에 가려지지 않으면 base 그대로, 가려지면 자막 아래쪽이 바 바로 위에 오는 값
fn sub_margin_for_bar(base: i32, pos: i32, text: f64, bar: i32, height: i32) -> i32 {
    let up = (100 - pos).clamp(0, 100) as f64 / 100.0;
    if up >= 0.99 {
        return base;
    }
    let bar = bar as f64 * 720.0 / height.max(1) as f64 + 4.0;
    let need = (bar - up * (720.0 - text)) / (1.0 - up);
    base.max(need.ceil() as i32)
}

/// "영상에 합성"이나 "영상 안쪽에 표시"일 때 (창 높이, 영상 위 여백, 아래 여백, 합성인가)
fn sub_video_area() -> Option<(i64, i64, i64, bool)> {
    with_mpv_r(|m| {
        let blend = m.get_property::<String>("blend-subtitles").is_ok_and(|v| v != "no");
        let inside = m.get_property::<String>("sub-use-margins").is_ok_and(|v| v == "no");
        if !blend && !inside {
            return None;
        }
        let get = |k: &str| m.get_property::<i64>(k).ok();
        let h = get("osd-dimensions/h").filter(|h| *h > 0)?;
        Some((h, get("osd-dimensions/mt")?, get("osd-dimensions/mb")?, blend))
    })
    .flatten()
}

/// 컨트롤 바가 자막을 가리는 경우에만 자막의 아래 여백을 늘려 바 바로 위로 올린다
fn sync_sub_margin(show: bool) {
    let s = get();
    let p = cfg().pic;
    let base = p[Q_SMARGIN_Y];
    let mut want = base;
    if show && !bars_fixed() {
        let height = s.lay.video.bottom - s.lay.video.top;
        let bar = (s.lay.video.bottom - s.lay.ctl.top).max(0);
        let text = 2.0 * p[Q_SFSIZE] as f64 * p[Q_SSCALE] as f64 / 100.0;
        want = match sub_video_area() {
            // 자막이 창이 아니라 영상 영역을 기준으로 놓일 때: 영상 아래의 검은 여백을 빼고, 영상 높이를 720으로 본다
            Some((win_h, top, bottom, blend)) => {
                let video_h = (win_h - top - bottom).max(1);
                let over = bar - bottom as i32;
                // 합성하지 않으면 글자 크기는 창 높이를 따르므로 영상 높이 단위로 바꾼다
                let text = if blend { text } else { text * win_h as f64 / video_h as f64 };
                if over <= 0 { base } else { sub_margin_for_bar(base, p[Q_SPOS], text, over, video_h as i32) }
            }
            None => sub_margin_for_bar(base, p[Q_SPOS], text, bar, height),
        };
    }
    if SUBMARGIN_LAST.with(|c| c.get()) == want {
        return;
    }
    SUBMARGIN_LAST.with(|c| c.set(want));
    mpv_cmd("set", &["sub-margin-y", want.to_string().as_str()]);
}

thread_local! {
    static OSDMARGIN_LAST: Cell<i32> = const { Cell::new(-1) };
}

/// OSD 메시지가 영상 위에 겹쳐 뜨는 타이틀 바에 가려지지 않게, 타이틀 바 바로 아래에 나오도록 위쪽 여백을 준다
fn sync_osd_margin() {
    let s = get();
    let ch = (s.lay.video.bottom - s.lay.video.top).max(1);
    let th = if bars_fixed() { 0 } else { (s.lay.top.bottom - s.lay.top.top).max(0) };
    let want = 22 + (th as i64 * 720 / ch as i64) as i32 + 4;
    if OSDMARGIN_LAST.with(|c| c.get()) == want {
        return;
    }
    OSDMARGIN_LAST.with(|c| c.set(want));
    mpv_cmd("set", &["osd-margin-y", want.to_string().as_str()]);
}

fn osd_track(kind: &str, label: &str) {
    let t = tracks(kind);
    let name = t.iter().find(|x| x.selected).map(|x| x.name.clone()).unwrap_or_else(|| String::from("끔"));
    osd(&format!("{label}: {name}"));
}

fn playlist_items() -> (Vec<String>, i64) {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("playlist/count").unwrap_or(0);
        let pos = m.get_property::<i64>("playlist-pos").unwrap_or(-1);
        let mut v = Vec::new();
        for i in 0..n {
            let title = m.get_property::<String>(&format!("playlist/{i}/title")).unwrap_or_default();
            let f = m.get_property::<String>(&format!("playlist/{i}/filename")).unwrap_or_default();
            let name = if let Some(t) = ytdl::known_title(&f) {
                t
            } else if !title.is_empty() {
                title
            } else if ytdl::is_url(&f) {
                ytdl::display_name(&f)
            } else {
                Path::new(&f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(f)
            };
            v.push(name);
        }
        (v, pos)
    })
    .unwrap_or_default()
}

/// 재생 목록 항목들의 파일 경로(playlist_items 와 같은 순서)
fn playlist_paths() -> Vec<String> {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("playlist/count").unwrap_or(0);
        (0..n).map(|i| m.get_property::<String>(&format!("playlist/{i}/filename")).unwrap_or_default()).collect()
    })
    .unwrap_or_default()
}

fn sub_delay(d: f64) {
    if d == 0.0 {
        mpv_cmd("set", &["sub-delay", "0"]);
    } else {
        mpv_cmd("add", &["sub-delay", &format!("{d}")]);
    }
    let v = with_mpv_r(|m| m.get_property::<f64>("sub-delay").unwrap_or(0.0)).unwrap_or(0.0);
    osd(&format!("자막 싱크: {:+.1}초", v));
    poke();
}

/// Z / X 로 바꾼 자막 싱크를 원래 값(설정창의 "기본 자막 싱크", 처음 값 0)으로 되돌린다
fn reset_sub_delay() {
    q_apply(Q_SUB_DELAY);
    let v = cfg().pic[Q_SUB_DELAY] as f64 / 1000.0;
    osd(&format!("자막 싱크: {v:+.1}초 (원래대로)"));
    poke();
}

fn ab_loop() {
    mpv_cmd("ab-loop", &[]);
    let r = with_mpv_r(|m| {
        (
            m.get_property::<f64>("ab-loop-a").ok().filter(|v| *v >= 0.0),
            m.get_property::<f64>("ab-loop-b").ok().filter(|v| *v >= 0.0),
        )
    })
    .unwrap_or((None, None));
    match r {
        (None, _) => osd("구간 반복: 해제"),
        (Some(_), None) => osd("구간 반복: A 지점 설정"),
        _ => osd("구간 반복: A-B 반복 중"),
    }
    poke();
}

/// 시작점만 지정한 상태를 포함해 구간 반복을 한 번에 해제한다
fn clear_ab_loop() {
    mpv_cmd("set", &["ab-loop-a", "no"]);
    mpv_cmd("set", &["ab-loop-b", "no"]);
    osd("구간 반복: 해제");
    poke();
}

fn toggle_file_loop() {
    let cur = with_mpv_r(|m| m.get_property::<String>("loop-file").unwrap_or_default()).unwrap_or_default();
    if cur == "no" || cur.is_empty() {
        mpv_cmd("set", &["loop-file", "inf"]);
        osd("한 파일 반복: 켬");
    } else {
        mpv_cmd("set", &["loop-file", "no"]);
        osd("한 파일 반복: 끔");
    }
    poke();
}

fn take_screenshot() {
    mpv_cmd("screenshot", &[SHOT_MODES[(cfg().pic[Q_SHOT_MODE].max(0) as usize).min(SHOT_MODES.len() - 1)]]);
    osd("스크린샷을 저장했습니다");
    poke();
}

fn toggle_sub_visibility() {
    mpv_cmd("cycle", &["sub-visibility"]);
    let v = with_mpv_r(|m| m.get_property::<bool>("sub-visibility").unwrap_or(true)).unwrap_or(true);
    osd(if v { "자막: 표시" } else { "자막: 숨김" });
    poke();
}

thread_local! {
    /// 영상 폭/높이 조절 값(%)
    static VSCALE: Cell<(i32, i32)> = const { Cell::new((100, 100)) };
    /// 조절을 시작할 때의 영상 표시 비율(폭/높이)
    static VBASE: Cell<Option<f64>> = const { Cell::new(None) };
    /// 마지막으로 계산에 쓴 영상 영역 크기(창 크기가 바뀌면 다시 계산한다)
    static VLAST: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

fn vs_active() -> bool {
    VSCALE.with(|c| c.get()) != (100, 100)
}

/// 조절 상태만 원본으로 돌린다(mpv 에는 아무것도 보내지 않는다)
fn vs_clear_state() {
    VSCALE.with(|c| c.set((100, 100)));
    VBASE.with(|c| c.set(None));
    VLAST.with(|c| c.set((0, 0)));
}

/// 원본 크기로: 조절 상태를 지우고, 설정창의 화면 비율/확대 값을 mpv 에 다시 적용한다
fn vs_reset(show_osd: bool) {
    let was = vs_active();
    vs_clear_state();
    if was {
        q_apply(Q_ASPECT);
        q_apply(Q_ZOOM);
        if show_osd {
            osd("화면 크기: 원본");
        }
    } else if show_osd {
        osd("화면 크기: 원본");
    }
}

/// 영상 폭/높이 조절 값을 mpv 에 적용한다
fn vs_apply() {
    let (sx, sy) = VSCALE.with(|c| c.get());
    if (sx, sy) == (100, 100) {
        return;
    }
    let r = get().lay.video;
    let (ww, wh) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
    if ww < 2.0 || wh < 2.0 {
        return;
    }
    let a0 = match VBASE.with(|c| c.get()) {
        Some(a) => a,
        None => return,
    };
    let wa = ww / wh;
    let fit = |a: f64| -> (f64, f64) { if a >= wa { (ww, ww / a) } else { (wh * a, wh) } };
    let (fw0, fh0) = fit(a0);
    let (dw, dh) = (fw0 * sx as f64 / 100.0, fh0 * sy as f64 / 100.0);
    let a = dw / dh;
    let (fw, _) = fit(a);
    let user_zoom = (cfg().pic[Q_ZOOM].max(10) as f64) / 100.0;
    let k = dw / fw * user_zoom;
    mpv_cmd("set", &["video-aspect-override", format!("{:.5}", a).as_str()]);
    mpv_cmd("set", &["video-zoom", format!("{:.5}", k.log2()).as_str()]);
    VLAST.with(|c| c.set((ww as i32, wh as i32)));
}

/// 단축키: 폭(dw)/높이(dh)를 VS_STEP% 단위로 바꾼다
fn vs_step(dw: i32, dh: i32) {
    if get().idle {
        return;
    }
    if !vs_active() {
        let Some((w, h)) = video_display_size() else { return };
        VBASE.with(|c| c.set(Some(w as f64 / h as f64)));
    }
    let (sx, sy) = VSCALE.with(|c| c.get());
    let n = ((sx + dw * VS_STEP).clamp(VS_MIN, VS_MAX), (sy + dh * VS_STEP).clamp(VS_MIN, VS_MAX));
    if n == (100, 100) {
        vs_reset(false);
    } else {
        VSCALE.with(|c| c.set(n));
        vs_apply();
    }
    osd(&format!("화면 크기: 폭 {}% / 높이 {}%", n.0, n.1));
    poke();
}

fn poke() {
    st(|s| {
        s.last_move = Instant::now();
        s.cursor_hidden = false;
    });
}

fn toggle_pause() {
    if play_stopped() {
        return;
    }
    mpv_cmd("cycle", &["pause"]);
    poke();
}

/// 정지: 재생만 멈추고 재생 목록은 그대로 둔다
fn stop_play() {
    let path = with_mpv_r(|m| m.get_property::<String>("path").unwrap_or_default()).unwrap_or_default();
    if path.is_empty() {
        return;
    }
    STOPPED_PATH.with(|c| *c.borrow_mut() = path);
    ytdl::cancel_wait();
    mpv_cmd("stop", &["keep-playlist"]);
    unsafe { apply_start_size(get().main) };
}

/// 정지 상태라면 정지했던 파일을 다시 재생하고 true 를 돌려준다
fn play_stopped() -> bool {
    let path = STOPPED_PATH.with(|c| c.borrow().clone());
    if path.is_empty() {
        return false;
    }
    let idx = with_mpv_r(|m| {
        if !m.get_property::<bool>("idle-active").unwrap_or(false) {
            return None;
        }
        let n = m.get_property::<i64>("playlist/count").unwrap_or(0);
        (0..n).find(|i| same_path(&m.get_property::<String>(&format!("playlist/{i}/filename")).unwrap_or_default(), &path))
    })
    .flatten();
    let Some(idx) = idx else {
        return false;
    };
    STOPPED_PATH.with(|c| c.borrow_mut().clear());
    mpv_cmd("set", &["pause", "no"]);
    mpv_cmd("playlist-play-index", &[&idx.to_string()]);
    LIST_FOLLOW.with(|c| c.set(true));
    poke();
    true
}

/// 1~3순위 선호 언어를 mpv 의 alang/slang 값(쉼표로 구분, 앞이 우선)으로 만든다
fn lang_priority(ranks: [u8; 3]) -> String {
    let mut list: Vec<&str> = Vec::new();
    for r in ranks.into_iter().take_while(|&r| r != 0) {
        let code = LANG_CODES[(r as usize).min(LANG_CODES.len() - 1)];
        if !list.contains(&code) {
            list.push(code);
        }
    }
    list.join(",")
}

/// 재생 탭 설정을 mpv에 적용한다(반복 방식 제외)
fn apply_play_opts() {
    let p = cfg().play;
    mpv_cmd("set", &["keep-open", if p.keep_open { "yes" } else { "no" }]);
    mpv_cmd("set", &["hr-seek", ["default", "yes", "no"][p.hr_seek.min(2) as usize]]);
    let alang = lang_priority([p.alang, p.alang2, p.alang3]);
    let slang = lang_priority([p.slang, p.slang2, p.slang3]);
    mpv_cmd("set", &["alang", alang.as_str()]);
    mpv_cmd("set", &["slang", slang.as_str()]);
    mpv_cmd("set", &["sub-auto", AUTO_MODES[p.sub_auto.min(3) as usize]]);
    mpv_cmd("set", &["audio-file-auto", AUTO_MODES[p.audio_auto.min(3) as usize]]);
}

/// 영상 탭 중 실행 중에 바꿀 수 있는 디코딩 설정을 mpv에 적용한다
fn apply_video_opts() {
    let v = cfg().video;
    let th = THREADS[(v.threads as usize).min(THREADS.len() - 1)].to_string();
    mpv_cmd("set", &["framedrop", FRAMEDROPS[(v.framedrop as usize).min(FRAMEDROPS.len() - 1)]]);
    mpv_cmd("set", &["vd-lavc-threads", th.as_str()]);
    mpv_cmd("set", &["vd-lavc-fast", if v.fast { "yes" } else { "no" }]);
    mpv_cmd("set", &["vd-lavc-skiploopfilter", SKIP_LOOP[(v.skip_loop as usize).min(SKIP_LOOP.len() - 1)]]);
}

/// 반복 방식(한 파일 / 목록 전체)을 mpv에 적용한다
fn apply_loop_mode() {
    let (lf, lp) = match cfg().play.loop_mode {
        1 => ("inf", "no"),
        2 => ("no", "inf"),
        _ => ("no", "no"),
    };
    mpv_cmd("set", &["loop-file", lf]);
    mpv_cmd("set", &["loop-playlist", lp]);
}

fn vol_step() -> f64 {
    cfg().play.vol_step as f64
}

fn seek_rel(sec: f64) {
    mpv_cmd("seek", &[&format!("{sec}"), "relative"]);
    poke();
}

fn seek_abs(sec: f64, fast: bool) {
    let flag = if fast { "absolute+keyframes" } else { "absolute" };
    mpv_cmd("seek", &[&format!("{:.3}", sec.max(0.0)), flag]);
}

/// 사용자가 볼륨 조절바·마우스 휠·단축키로 볼륨을 바꾼 경우: 음소거 중이면 먼저 푼다
fn change_volume(v: f64) {
    if get().mute {
        st(|s| s.mute = false);
        mpv_cmd("set", &["mute", "no"]);
    }
    set_volume(v);
}

fn set_volume(v: f64) {
    let v = v.clamp(0.0, vol_max());
    st(|s| s.vol = v);
    mpv_cmd("set", &["volume", &format!("{}", v.round() as i32)]);
    osd(&format!("볼륨: {}%", v.round() as i32));
    poke();
}

fn toggle_mute() {
    mpv_cmd("cycle", &["mute"]);
    let on = with_mpv_r(|m| m.get_property::<bool>("mute").ok()).flatten().unwrap_or(!get().mute);
    osd(if on { "음소거: 켬" } else { "음소거: 끔" });
    poke();
}

const SPEED_MIN_X10: f64 = 2.0; // 0.2배
const SPEED_MAX_X10: f64 = 40.0; // 4배
const SPEEDS: [f64; 11] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0];

/// 0.1배 단위로 올리거나 내린다
fn next_speed(cur: f64, dir: i32) -> f64 {
    let t = cur * 10.0;
    let n = if dir > 0 { (t + 1e-6).floor() + 1.0 } else { (t - 1e-6).ceil() - 1.0 };
    n.clamp(SPEED_MIN_X10, SPEED_MAX_X10) / 10.0
}

fn change_speed(dir: i32) {
    let v = next_speed(get().speed, dir);
    st(|s| s.speed = v);
    mpv_cmd("set", &["speed", &format!("{v}")]);
    osd(&format!("배속: {}", speed_label(v)));
    poke();
}

fn reset_speed() {
    st(|s| s.speed = 1.0);
    mpv_cmd("set", &["speed", "1"]);
    osd(&format!("배속: {}", speed_label(1.0)));
    poke();
}

/// 재생 목록용 짧은 길이 표시: 1시간 미만은 MM:SS, 이상은 H:MM:SS
fn fmt_dur(t: f64) -> String {
    let t = if t.is_finite() && t > 0.0 { t.round() as u64 } else { 0 };
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn fmt_time(t: f64) -> String {
    let t = if t.is_finite() && t > 0.0 { t as u64 } else { 0 };
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    format!("{h:02}:{m:02}:{s:02}")
}

thread_local! {
    /// 컨트롤 바의 시간 표시에서 오른쪽을 "전체 시간" 대신 "남은 시간"으로 보여 주는가(전체 시간을 클릭할 때마다 바뀐다)
    static TIME_REMAIN: Cell<bool> = const { Cell::new(false) };
    /// 마지막으로 그린 오른쪽 시간(전체/남은) 글자의 컨트롤 바 안 위치
    static TOTAL_HIT: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
}

/// 컨트롤 바 속도 버튼 글자: 1 -> "1.0x", 1.25 -> "1.25x"
fn speed_label(v: f64) -> String {
    let t = fmt_speed(v);
    if t.contains('.') {
        t
    } else {
        t.replace('x', ".0x")
    }
}

fn fmt_speed(v: f64) -> String {
    let mut s = format!("{:.2}", v);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    format!("{s}x")
}

// --- 파일 열기 / 창 동작

const VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "ts", "m2ts", "mts", "mpg", "mpeg", "m4v", "3gp", "ogv", "vob",
    "rmvb", "mp3", "flac", "wav", "m4a", "aac", "ogg", "opus",
];
const SUB_EXTS: &[&str] = &["srt", "ass", "ssa", "smi", "sami", "vtt", "sub"];

fn is_ext(path: &str, list: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .map(|e| {
            let e = e.to_string_lossy().to_lowercase();
            list.iter().any(|x| *x == e)
        })
        .unwrap_or(false)
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a: Vec<char> = a.to_lowercase().chars().collect();
    let b: Vec<char> = b.to_lowercase().chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let si = i;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = a[si..i].iter().collect::<String>().trim_start_matches('0').to_string();
            let nb: String = b[sj..j].iter().collect::<String>().trim_start_matches('0').to_string();
            let o = na.len().cmp(&nb.len()).then(na.cmp(&nb));
            if o != Ordering::Equal {
                return o;
            }
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn sort_natural(v: &mut Vec<String>) {
    v.sort_by(|x, y| {
        let fx = Path::new(x).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let fy = Path::new(y).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        natural_cmp(&fx, &fy)
    });
}

fn list_videos(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                let s = p.to_string_lossy().into_owned();
                if is_ext(&s, VIDEO_EXTS) {
                    v.push(s);
                }
            }
        }
    }
    sort_natural(&mut v);
    v
}

fn play_list(files: &[String], idx: usize) {
    if files.is_empty() {
        return;
    }
    if files.len() == 1 {
        mpv_cmd("loadfile", &[files[0].as_str(), "replace"]);
    } else {
        mpv_cmd("stop", &[]);
        for f in files {
            mpv_cmd("loadfile", &[f.as_str(), "append"]);
        }
        mpv_cmd("playlist-play-index", &[&idx.to_string()]);
    }
    poke();
}

/// 파일/폴더/자막 경로를 받아 재생한다
fn open_paths(_main: HWND, paths: Vec<String>) {
    let multi = paths.len() > 1;
    let mut files: Vec<String> = Vec::new();
    let mut subs: Vec<String> = Vec::new();
    for p in paths {
        let pb = Path::new(&p);
        if pb.is_dir() {
            files.extend(list_videos(pb));
        } else if is_ext(&p, SUB_EXTS) {
            subs.push(p);
        } else {
            files.push(p);
        }
    }
    if files.is_empty() {
        if !subs.is_empty() {
            for sp in &subs {
                mpv_cmd("sub-add", &[sp.as_str(), "select"]);
            }
            osd("자막을 추가했습니다");
        }
        return;
    }
    if multi {
        sort_natural(&mut files);
    }
    ytdl::cancel_wait();
    if files.iter().any(|f| ytdl::is_url(f)) {
        if files.iter().any(|f| ytdl::is_youtube(f)) && !youtube_ready(_main) {
            return;
        }
        with_mpv(|m| {
            ytdl::apply(m, true);
            prefetch::set_key(m);
        });
        ytdl::begin_wait();
    }
    tabs::to_default();
    mpv_cmd("set", &["pause", if cfg().play.start_paused { "yes" } else { "no" }]);
    if files.len() == 1 && cfg().auto_folder && !ytdl::is_url(&files[0]) {
        if let Some(dir) = Path::new(&files[0]).parent() {
            let list = list_videos(dir);
            if list.len() > 1 && list.len() <= 2000 {
                if let Some(idx) = list.iter().position(|f| same_path(f, &files[0])) {
                    play_list(&list, idx);
                    return;
                }
            }
        }
    }
    play_list(&files, 0);
}

fn on_path_change(new_path: &str, prev: &St) {
    let old = CUR_PATH.with(|c| c.borrow().clone());
    if !old.is_empty() {
        save_resume(&old, prev.pos, prev.dur);
    }
    CUR_PATH.with(|c| *c.borrow_mut() = new_path.to_string());
    FIT_PENDING.with(|c| c.set(!new_path.is_empty()));
    SUBFIX_DONE.with(|d| d.borrow_mut().clear());
    SUBFIX_SIG.with(|g| *g.borrow_mut() = (String::new(), -1));
    if !new_path.is_empty() {
        STOPPED_PATH.with(|c| c.borrow_mut().clear());
    }
    thumb_set_path(new_path);
    subgen::on_new_file(new_path);
    translate::on_new_file(new_path);
    vs_reset(false);
    VINFO.with(|c| c.borrow_mut().clear());
    CHAPTERS.with(|c| c.borrow_mut().clear());
    if !new_path.is_empty() && cfg().pic[Q_SUB_DELAY] != 0 {
        q_apply(Q_SUB_DELAY);
    }
    let name = if ytdl::is_url(new_path) {
        ytdl::known_title(new_path).unwrap_or_else(|| format!("주소 여는 중… {}", ytdl::display_name(new_path)))
    } else {
        Path::new(new_path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    };
    TITLE.with(|t| *t.borrow_mut() = if name.is_empty() { String::from("MD_Player") } else { name.clone() });
    let resume = if cfg().resume && !new_path.is_empty() { find_resume(new_path) } else { None };
    st(|s| {
        s.title_ver = s.title_ver.wrapping_add(1);
        s.pending = resume.unwrap_or(-1.0);
    });
    let text = if name.is_empty() { String::from("MD 플레이어") } else { format!("{name} - MD 플레이어") };
    unsafe {
        let _ = SetWindowTextW(get().main, &HSTRING::from(text));
    }
}

unsafe fn save_all(hwnd: HWND) {
    let s = get();
    if let Some((pos, dur, ..)) = poll_mpv() {
        let p = CUR_PATH.with(|c| c.borrow().clone());
        save_resume(&p, pos, dur);
    }
    save_playlist();
    let mut c = cfg();
    c.vol = s.vol;
    c.mute = s.mute;
    c.topmost = s.topmost;
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let wp_opt = if s.fullscreen {
        SAVED_PLACEMENT.with(|x| x.get())
    } else if GetWindowPlacement(hwnd, &mut wp).is_ok() {
        Some(wp)
    } else {
        None
    };
    if !c.remember_win {
        c.win = None;
        c.maximized = false;
    } else if let Some(wp) = wp_opt {
        let r = wp.rcNormalPosition;
        let grew = if s.list_open { s.list_grew.max(0) } else { 0 };
        c.win = Some((r.left, r.top, (r.right - r.left - grew).max(1), r.bottom - r.top));
        c.maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32;
    }
    save_cfg(&c);
}

unsafe fn show_open_dialog(owner: HWND, subs: bool) -> Vec<String> {
    let mut buf = vec![0u16; 65536];
    let filter: Vec<u16> = if subs {
        "자막 파일\0*.srt;*.ass;*.ssa;*.smi;*.sami;*.vtt;*.sub\0모든 파일\0*.*\0\0".encode_utf16().collect()
    } else {
        "동영상/음악 파일\0*.mp4;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.ts;*.m2ts;*.mts;*.mpg;*.mpeg;*.m4v;*.3gp;*.ogv;*.vob;*.rmvb;*.mp3;*.flac;*.wav;*.m4a;*.aac;*.ogg;*.opus\0모든 파일\0*.*\0\0"
            .encode_utf16()
            .collect()
    };
    let mut flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY;
    if !subs {
        flags |= OFN_ALLOWMULTISELECT;
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: flags,
        ..Default::default()
    };
    let mut out: Vec<String> = Vec::new();
    if GetOpenFileNameW(&mut ofn).as_bool() {
        let mut parts: Vec<String> = Vec::new();
        let mut start = 0usize;
        for i in 0..buf.len() {
            if buf[i] == 0 {
                if i == start {
                    break;
                }
                parts.push(String::from_utf16_lossy(&buf[start..i]));
                start = i + 1;
            }
        }
        if parts.len() == 1 {
            out.push(parts.remove(0));
        } else if parts.len() > 1 {
            let dir = PathBuf::from(&parts[0]);
            for name in &parts[1..] {
                out.push(dir.join(name).to_string_lossy().into_owned());
            }
        }
    }
    out
}

fn open_file_dialog(main: HWND) {
    st(|s| s.modal = true);
    let paths = unsafe { show_open_dialog(main, false) };
    st(|s| s.modal = false);
    poke();
    if !paths.is_empty() {
        open_paths(main, paths);
    }
}

/// 윈도우 표준 폴더 선택 창
unsafe fn show_folder_dialog(owner: HWND) -> Option<String> {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let opts = dlg.GetOptions().ok()?;
    dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
    dlg.Show(owner).ok()?;
    let item = dlg.GetResult().ok()?;
    let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = name.to_string().ok();
    CoTaskMemFree(Some(name.0 as *const _));
    path
}

/// 폴더 열기: 폴더 안의 영상 전체를 재생 목록으로 만들어 재생한다
fn open_folder_dialog(main: HWND) {
    st(|s| s.modal = true);
    let dir = unsafe { show_folder_dialog(main) };
    st(|s| s.modal = false);
    poke();
    let Some(dir) = dir else { return };
    if list_videos(Path::new(&dir)).is_empty() {
        osd("이 폴더에는 재생할 영상이 없습니다");
    } else {
        open_paths(main, vec![dir]);
    }
}

thread_local! {
    /// 주소 열기 창에 저장해 둔 (주소, 제목) 목록(MD_Player.ini 의 url_item)
    static URL_LIST: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
}

fn url_list() -> Vec<(String, String)> {
    URL_LIST.with(|l| l.borrow().clone())
}

/// 주소 목록을 바꾸고 바로 저장한다
fn set_url_list(v: Vec<(String, String)>) {
    URL_LIST.with(|l| *l.borrow_mut() = v);
    write_resume();
}

/// YouTube 주소를 미리 알아낸다(최대 화질 설정을 반영)
fn prefetch_urls(urls: Vec<String>, first: bool) {
    with_mpv(|m| {
        ytdl::apply(m, false);
        prefetch::set_key(m);
        prefetch::request(m, &urls, first);
    });
}

/// 주소 열기: 직접 영상 주소, 스트리밍 주소, YouTube 주소를 입력받아 재생한다
fn open_url_dialog(main: HWND) {
    st(|s| s.modal = true);
    prefetch_urls(url_list().into_iter().map(|(u, _)| u).collect(), false);
    let text = unsafe { settings::ask_url(main) };
    st(|s| s.modal = false);
    poke();
    let Some(text) = text else { return };
    if text.trim().is_empty() {
        return;
    }
    match ytdl::clean_input(&text) {
        Some(url) => open_paths(main, vec![url]),
        None => unsafe {
            settings::notify(main, "주소 열기", "열 수 있는 주소가 아닙니다.\nhttp://, https://, rtsp://, rtmp:// 등으로 시작하는 주소를 입력해 주세요.");
        },
    }
}

/// YouTube 를 열 준비가 되었는지 확인하고, 모자라면 안내한다
fn youtube_ready(main: HWND) -> bool {
    if !with_mpv_r(ytdl::supported).unwrap_or(false) {
        unsafe {
            settings::notify(main, "YouTube", "지금 쓰는 libmpv-2.dll 은 YouTube 연동(Lua 스크립트)을 지원하지 않습니다.\nLua 를 포함해 빌드한 libmpv-2.dll 로 바꿔 주세요.");
        }
        return false;
    }
    let (ytdlp, deno) = (ytdl::has_ytdlp(), ytdl::has_deno());
    if ytdlp && deno {
        return true;
    }
    let (message, other) = if !ytdlp {
        ("YouTube 영상을 보려면 yt-dlp 와 deno 가 필요합니다.\nYouTube 구성 요소 창에서 내려받은 뒤 주소를 다시 열어 주세요.", "취소")
    } else {
        ("deno 가 없으면 YouTube 영상이 열리지 않거나 화질이 제한될 수 있습니다.\nYouTube 구성 요소 창에서 내려받을 수 있습니다.", "그대로 열기")
    };
    if unsafe { settings::confirm(main, "YouTube", message, "구성 요소 받기", other) } {
        unsafe { settings::open_youtube_components(main) };
        return false;
    }
    ytdlp
}

thread_local! {
    /// 빈 화면 OSD 에 지금 주소를 여는 단계를 적어 둔 상태인가
    static STAGE_OSD: Cell<bool> = const { Cell::new(false) };
}

/// 주소를 여는 동안과 버퍼링 중에 지금 단계를 OSD 로 알려 준다(url_tick 마다 새로 띄운다)
fn url_stage_osd() {
    let Some((stage, has_video)) = with_mpv_r(|m| {
        let path = m.get_property::<String>("path").ok()?;
        if !ytdl::is_url(&path) || m.get_property::<bool>("idle-active").unwrap_or(true) {
            return None;
        }
        let flag = |name: &str| m.get_property::<bool>(name).unwrap_or(false);
        let stage = if m.get_property::<i64>("track-list/count").unwrap_or(0) <= 0 {
            let saved = m.get_property::<String>("user-data/md_prefetch_used").is_ok_and(|v| v.contains("yes"));
            if ytdl::is_youtube(&path) && !saved { "주소 알아내는 중…" } else { "연결 중…" }
        } else if flag("paused-for-cache") || (flag("core-idle") && !flag("pause") && !flag("eof-reached")) {
            "버퍼링 중…"
        } else {
            return None;
        };
        Some((stage, flag("vo-configured")))
    })
    .flatten() else {
        return;
    };
    if INFO_OSD.with(|c| c.get()).is_some() {
        return;
    }
    const SHOW_MS: u64 = 700; // 다음 번에 새로 띄울 때까지만 남으면 된다
    mpv_cmd("show-text", &[stage, SHOW_MS.to_string().as_str()]);
    let video = get().video;
    if !has_video && !video.0.is_null() {
        STAGE_OSD.with(|c| c.set(true));
        IDLE_OSD.with(|c| *c.borrow_mut() = Some((stage.to_string(), Instant::now() + Duration::from_millis(SHOW_MS))));
        unsafe {
            let _ = InvalidateRect(video, None, false);
        }
    }
}

/// 주소를 연 뒤의 처리: 영상 제목을 가져오고, 열지 못했으면 알려 준다
fn url_tick(main: HWND, tick: u32, modal: bool) {
    if tick % 8 != 2 {
        return;
    }
    url_stage_osd();
    if tick % 64 == 2 {
        with_mpv(|m| {
            ytdl::apply(m, false);
            prefetch::set_key(m);
        });
    }
    let path = CUR_PATH.with(|c| c.borrow().clone());
    if ytdl::is_url(&path) {
        let title = with_mpv_r(|m| {
            if m.get_property::<i64>("track-list/count").unwrap_or(0) <= 0 {
                return None;
            }
            m.get_property::<String>("media-title").ok().filter(|t| !t.is_empty())
        })
        .flatten();
        if let Some(title) = title {
            if ytdl::known_title(&path).as_deref() != Some(title.as_str()) {
                ytdl::remember_title(&path, &title);
                TITLE.with(|t| *t.borrow_mut() = title.clone());
                st(|s| s.title_ver = s.title_ver.wrapping_add(1));
                unsafe {
                    let _ = SetWindowTextW(main, &HSTRING::from(format!("{title} - MD 플레이어")));
                }
                LIST_DIRTY.with(|c| c.set(true));
            }
        }
    }
    if !modal && with_mpv_r(ytdl::poll_failed).unwrap_or(false) {
        unsafe {
            settings::notify(main, "주소 열기", "주소를 열지 못했습니다.\n주소와 인터넷 연결을 확인해 주세요.\nYouTube 라면 YouTube 구성 요소 창에서 yt-dlp 를 업데이트해 보세요.");
        }
        poke();
    }
}

fn open_sub_dialog(main: HWND) {
    st(|s| s.modal = true);
    let paths = unsafe { show_open_dialog(main, true) };
    st(|s| s.modal = false);
    poke();
    if !paths.is_empty() {
        open_paths(main, paths);
    }
}

unsafe fn handle_drop(main: HWND, wparam: WPARAM) {
    let v = dropped_files(wparam);
    if !v.is_empty() {
        open_paths(main, v);
    }
}

unsafe fn dropped_files(wparam: WPARAM) -> Vec<String> {
    let hdrop = HDROP(wparam.0 as *mut _);
    let n = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
    let mut v: Vec<String> = Vec::new();
    for i in 0..n {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        if len > 0 {
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            v.push(OsString::from_wide(&buf[..len]).to_string_lossy().into_owned());
        }
    }
    DragFinish(hdrop);
    v
}

/// 표준 캡션(WS_CAPTION) 스타일을 쓰는가
fn caption_style() -> bool {
    use std::sync::OnceLock;
    static V: OnceLock<bool> = OnceLock::new();
    *V.get_or_init(|| unsafe {
        #[repr(C)]
        struct Osvi {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            csd: [u16; 128],
        }
        let mut build = 0u32;
        if let Ok(nt) = GetModuleHandleW(w!("ntdll.dll")) {
            if let Some(f) = GetProcAddress(nt, PCSTR(b"RtlGetVersion\0".as_ptr())) {
                let f: unsafe extern "system" fn(*mut Osvi) -> i32 = std::mem::transmute(f);
                let mut v: Osvi = std::mem::zeroed();
                v.size = std::mem::size_of::<Osvi>() as u32;
                f(&mut v);
                build = v.build;
            }
        }
        let dwm = DwmIsCompositionEnabled().map(|b| b.as_bool()).unwrap_or(false);
        build >= 22000 && dwm
    })
}

fn main_style() -> WINDOW_STYLE {
    if caption_style() {
        // 캡션은 NCCALCSIZE 에서 클라이언트로 덮어 보이지 않게 한다
        WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN
    } else {
        // WS_CAPTION 을 쓰지 않는 예전 스타일: 켜 두면 윈도우 10 에서 비활성이 될 때 두꺼운 밝은 테두리를 그린다
        WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_VISIBLE | WS_CLIPCHILDREN
    }
}

thread_local! {
    static FRAME_TOP: Cell<i32> = Cell::new(-1);
    /// 메인 창 테두리를 검은색으로 해 두었는가
    static FRAME_BLACK: Cell<bool> = const { Cell::new(false) };
}

/// 버튼 바 디자인이면 메인 창 테두리를 검은색으로, 다른 디자인이면 윈도우 기본색으로 돌린다
unsafe fn update_frame_color(hwnd: HWND) {
    let black = skin::current() == skin::Skin::Button;
    if !caption_style() || FRAME_BLACK.with(|c| c.replace(black)) == black {
        return;
    }
    let color = if black { rgb(0, 0, 0) } else { COLORREF(0xFFFF_FFFF) };
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &color as *const COLORREF as *const std::ffi::c_void, 4);
}

/// 창 둘레 그림자(위쪽 1px DWM 프레임)를 쓸지 여부
const DWM_SHADOW: bool = true;

thread_local! {
    static LAST_BIG: Cell<bool> = Cell::new(false);
    static LAST_ZOOM: Cell<bool> = Cell::new(false);
    static LAST_ICONIC: Cell<bool> = Cell::new(false);
    static CLOAK_UNTIL: Cell<Option<Instant>> = Cell::new(None);
}

/// 최대화/복원 애니메이션이 도는 시간(밀리초)
const OVERLAY_CLOAK_MS: u64 = 260;

/// 작업 표시줄에서 복귀하는 애니메이션이 끝날 때까지 바 창들을 가려 두는 시간(밀리초)
const RESTORE_CLOAK_MS: u64 = 300;

/// 입력 받이/전체 화면용 바 창/미리 보기 창(메인 창 밖에 따로 뜨는 창들)을 DWM 에서 가리거나(on) 다시 보이게 한다
unsafe fn cloak_overlays(on: bool) {
    let s = get();
    let v: i32 = on as i32;
    for h in [s.shield, s.top, s.ctl, s.list, s.thumb] {
        if !h.0.is_null() {
            let _ = DwmSetWindowAttribute(h, DWMWA_CLOAK, &v as *const i32 as *const std::ffi::c_void, 4);
        }
    }
}

// --- 최소화/복귀 때 바를 창과 함께 움직이기
thread_local! {
    static SNAPS: RefCell<Vec<isize>> = RefCell::new(Vec::new());
}

unsafe extern "system" fn snap_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let bmp = HGDIOBJ(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut std::ffi::c_void);
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            if !bmp.0.is_null() {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let mem = CreateCompatibleDC(hdc);
                let old = SelectObject(mem, bmp);
                let _ = BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteDC(mem);
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !bmp.0.is_null() {
                let _ = DeleteObject(bmp);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn remove_bar_snapshots() {
    for h in SNAPS.with(|v| std::mem::take(&mut *v.borrow_mut())) {
        let _ = DestroyWindow(HWND(h as *mut std::ffi::c_void));
    }
}

/// 최소화하기 "전에" 부른다(최소화한 뒤에는 화면을 찍을 수 없다)
unsafe fn add_bar_snapshots(main: HWND) {
    if IsIconic(main).as_bool() {
        return;
    }
    remove_bar_snapshots();
    let Ok(hm) = GetModuleHandleW(None) else { return };
    let hinst: HINSTANCE = hm.into();
    register(hinst, w!("MpvPlayerSnap"), Some(snap_proc), WNDCLASS_STYLES(0), false, HBRUSH::default(), HICON::default());
    let mut origin = POINT::default();
    let _ = ClientToScreen(main, &mut origin);
    let mut client = RECT::default();
    let _ = GetClientRect(main, &mut client);
    let s = get();
    let screen = GetDC(HWND::default());
    for bar in [s.top, s.ctl, s.list] {
        let mut r = RECT::default();
        if bar.0.is_null() || !IsWindowVisible(bar).as_bool() || GetWindowRect(bar, &mut r).is_err() {
            continue;
        }
        let (x, y, w, h) = (r.left - origin.x, r.top - origin.y, r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > client.right || y + h > client.bottom {
            continue;
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let _ = BitBlt(mem, 0, 0, w, h, screen, r.left, r.top, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
        let Ok(snap) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("MpvPlayerSnap"), w!(""), WS_CHILD | WS_CLIPSIBLINGS, x, y, w, h, main, None, hinst, None) else {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            continue;
        };
        SetWindowLongPtrW(snap, GWLP_USERDATA, bmp.0 as isize);
        let _ = SetWindowPos(snap, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = UpdateWindow(snap);
        SNAPS.with(|v| v.borrow_mut().push(snap.0 as isize));
    }
    ReleaseDC(HWND::default(), screen);
    let _ = DwmFlush();
}

/// 메인 창과 바 창들을 모두 가리거나 보이게 한다
unsafe fn cloak_all(main: HWND, on: bool) {
    let v: i32 = on as i32;
    let _ = DwmSetWindowAttribute(main, DWMWA_CLOAK, &v as *const i32 as *const std::ffi::c_void, 4);
    cloak_overlays(on);
}

/// 메인 창 배경: 검게 채운다
unsafe fn main_erase_bg(hwnd: HWND, hdc: HDC) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    FillRect(hdc, &rc, HBRUSH(GetStockObject(BLACK_BRUSH).0));
    if !IsZoomed(hwnd).as_bool() {
        return;
    }
    let (w, h) = (rc.right - rc.left, 2);
    if w <= 0 {
        return;
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    if let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
            for p in px.iter_mut() {
                *p = 0xFF00_0000;
            }
            let mem = CreateCompatibleDC(hdc);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
}

/// 영상 창(바 사이 영역)을 레이아웃에 맞추고, 그 안의 mpv 창도 같은 크기로 맞춘다
unsafe fn place_video(main: HWND, lay: &Lay) {
    let v = get().video;
    if v.0.is_null() {
        return;
    }
    let (vw, vh) = (lay.video.right - lay.video.left, lay.video.bottom - lay.video.top);
    let _ = SetWindowPos(v, None, lay.video.left - lay.client.left, lay.video.top - lay.client.top, vw, vh,
        SWP_NOZORDER | SWP_NOACTIVATE);
    let _ = main;
    if let Ok(child) = FindWindowExW(v, None, PCWSTR::null(), PCWSTR::null()) {
        if !child.0.is_null() {
            // ASYNC: mpv 스레드가 바쁠 때 우리 화면이 같이 멈추지 않게 요청만 보내 둔다
            let _ = SetWindowPos(child, None, 0, 0, vw, vh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

/// 메인 창을 지금 바로 검게 채우고, 영상 출력(mpv) 창도 새 크기에 맞춘다
unsafe fn fill_now(hwnd: HWND) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    place_video(hwnd, &compute_layout(hwnd));
    let _ = InvalidateRect(hwnd, None, true);
    let _ = UpdateWindow(hwnd);
}

/// 프레임 여백을 바꿨으면 true (이미 같은 값이면 아무것도 하지 않고 false)
unsafe fn set_frame_top(hwnd: HWND, want: i32) -> bool {
    if FRAME_TOP.with(|c| c.get()) == want {
        return false;
    }
    FRAME_TOP.with(|c| c.set(want));
    let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: want, cyBottomHeight: 0 };
    let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    true
}

/// 그림자용 1px 프레임은 전체 화면이 아니면 항상 1로 둔다 (같다)
unsafe fn update_frame_margin(hwnd: HWND) {
    // 윈도우 11(캡션 스타일)은 WS_THICKFRAME 창이라 DWM 이 그림자와 둥근 모서리를 알아서 그린다
    let want = if !DWM_SHADOW || get().fullscreen || caption_style() { 0 } else { 1 };
    set_frame_top(hwnd, want);
}

/// 창이 커지기 "전에" 프레임을 먼저 0으로 바꾸고 DWM 이 반영할 때까지 기다린다
unsafe fn prepare_grow(hwnd: HWND) {
    if set_frame_top(hwnd, 0) {
        let _ = DwmFlush();
    }
}

/// 전체 화면을 푼 창을 일반 크기를 거치지 않고 바로 최대화한다(전환 효과는 잠시 끈다)
unsafe fn restore_maximized_direct(hwnd: HWND, mut wp: WINDOWPLACEMENT) {
    set_dwm_transitions_off(hwnd, true);
    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
    wp.showCmd = SW_SHOWMAXIMIZED.0 as u32;
    let _ = SetWindowPlacement(hwnd, &wp);
    set_dwm_transitions_off(hwnd, false);
}

thread_local! {
    /// 전체 화면으로 바뀌는 순간 화면을 검게 덮는 창(없으면 0)
    static CURTAIN: Cell<isize> = const { Cell::new(0) };
}

unsafe extern "system" fn curtain_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// 전체 화면으로 바뀌는 동안 모니터 전체를 검은 창으로 먼저 덮는다
unsafe fn curtain_show(r: &RECT) {
    let mut h = HWND(CURTAIN.with(|c| c.get()) as *mut std::ffi::c_void);
    if h.0.is_null() {
        let Ok(hm) = GetModuleHandleW(None) else {
            return;
        };
        let hinst: HINSTANCE = hm.into();
        register(hinst, w!("MpvPlayerCurtain"), Some(curtain_proc), WNDCLASS_STYLES(0), false, HBRUSH(GetStockObject(BLACK_BRUSH).0), HICON::default());
        let Ok(w) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("MpvPlayerCurtain"),
            w!(""),
            WS_POPUP,
            r.left, r.top, r.right - r.left, r.bottom - r.top,
            None, None, hinst, None,
        ) else {
            return;
        };
        h = w;
        CURTAIN.with(|c| c.set(h.0 as isize));
        // 덮개가 서서히 나타나는 동안 뒤의 중간 모습이 비치지 않게, 창 전환 효과를 끈다
        set_dwm_transitions_off(h, true);
    }
    let _ = SetWindowPos(h, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let _ = UpdateWindow(h);
    let _ = DwmFlush();
}

unsafe fn curtain_hide() {
    let h = HWND(CURTAIN.with(|c| c.get()) as *mut std::ffi::c_void);
    if !h.0.is_null() {
        let _ = DwmFlush();
        let _ = ShowWindow(h, SW_HIDE);
    }
}

fn toggle_fullscreen(hwnd: HWND) {
    let fs = get().fullscreen;
    unsafe {
        if !fs {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut wp).is_ok()
                && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
            {
                SAVED_PLACEMENT.with(|s| s.set(Some(wp)));
                let r = mi.rcMonitor;
                curtain_show(&r);
                set_dwm_transitions_off(hwnd, true);
                prepare_grow(hwnd);
                st(|s| s.fullscreen = true);
                SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as i32);
                // SWP_NOOWNERZORDER 를 빼서, 창을 맨 위로 올릴 때 소유 창도 같이 따라 올라오게 한다
                let curtain = HWND(CURTAIN.with(|c| c.get()) as *mut std::ffi::c_void);
                let after = if curtain.0.is_null() { HWND_TOPMOST } else { curtain };
                let _ = SetWindowPos(hwnd, after, r.left, r.top, r.right - r.left, r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE);
            }
        } else {
            st(|s| s.fullscreen = false);
            SetWindowLongW(hwnd, GWL_STYLE, main_style().0 as i32);
            if let Some(wp) = SAVED_PLACEMENT.with(|s| s.take()) {
                if wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 {
                    // 최대화 상태에서 들어온 전체 화면: 저장된 일반 크기로 먼저 돌아가면 작아졌다가 다시 커지므로 바로 최대화하고, 그 다음 "이전 크기" 위치만 되돌려 둔다
                    restore_maximized_direct(hwnd, wp);
                } else {
                    let _ = SetWindowPlacement(hwnd, &wp);
                }
            }
            update_frame_margin(hwnd);
            let _ = SetWindowPos(hwnd, if get().topmost { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        apply_layout(true);
        fix_zorder();
        let _ = RedrawWindow(hwnd, None, HRGN::default(), RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN);
        if !fs {
            let _ = DwmFlush();
            curtain_hide();
            set_dwm_transitions_off(hwnd, false);
        }
    }
    poke();
}

/// 윈도우 자체의 최대화/복원 애니메이션(DWM 전환 효과)을 잠시 끄거나 다시 켠다
unsafe fn set_dwm_transitions_off(hwnd: HWND, off: bool) {
    let v: i32 = off as i32;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &v as *const i32 as *const std::ffi::c_void, 4);
}

/// 최대화/복원(전체 화면 중이면 전체 화면을 풀고 최대화)
fn toggle_maximize(hwnd: HWND) {
    unsafe {
        if get().fullscreen {
            // 전체 화면에서 최대화 버튼: 전체 화면을 풀고 바로 최대화한다
            st(|s| s.fullscreen = false);
            SetWindowLongW(hwnd, GWL_STYLE, main_style().0 as i32);
            match SAVED_PLACEMENT.with(|c| c.take()) {
                Some(wp) => restore_maximized_direct(hwnd, wp),
                None => {
                    set_dwm_transitions_off(hwnd, true);
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                    set_dwm_transitions_off(hwnd, false);
                }
            }
            update_frame_margin(hwnd);
            let _ = SetWindowPos(hwnd, if get().topmost { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            apply_layout(true);
            fix_zorder();
            poke();
            return;
        }
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
    poke();
}

fn toggle_topmost(hwnd: HWND) {
    let t = !get().topmost;
    st(|s| s.topmost = t);
    unsafe {
        // 전체 화면 중에는 항상 맨 위를 유지한다(해제할 때 사용자의 설정대로 돌아간다)
        let _ = SetWindowPos(hwnd, if t || get().fullscreen { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

unsafe fn show_context_menu(main: HWND) {
    let s = get();
    let audio = tracks("audio");
    let subs = tracks("sub");
    let sub_vis = with_mpv_r(|m| m.get_property::<bool>("sub-visibility").unwrap_or(true)).unwrap_or(true);
    let loop_file = with_mpv_r(|m| m.get_property::<String>("loop-file").unwrap_or_default()).unwrap_or_default();
    let c = cfg();

    let Ok(menu) = CreatePopupMenu() else { return };
    let add = |m: HMENU, id: usize, text: &str, checked: bool, grayed: bool| {
        let mut flags = MF_STRING;
        if checked {
            flags |= MF_CHECKED;
        }
        if grayed {
            flags |= MF_GRAYED;
        }
        let _ = AppendMenuW(m, flags, id, &HSTRING::from(text));
    };
    let sep = |m: HMENU| {
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    };
    let popup = |m: HMENU, sub: HMENU, text: &str| {
        let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, &HSTRING::from(text));
    };
    let mk = || CreatePopupMenu().unwrap_or_default();
    let esc = |t: &str| t.replace('&', "&&");

    add(menu, 1, "파일 열기\tCtrl+O", false, false);
    add(menu, 8, "폴더 열기", false, false);
    add(menu, 7, "주소 열기...", false, false);
    sep(menu);
    let general = mk();
    for (item, enabled) in settings::general_menu_items() {
        match item {
            settings::AudioMenu::Toggle { row, label, on } => add(general, GENERAL_MENU_ID + row * 100, label, on, !enabled),
            settings::AudioMenu::Choice { row, label, opts, cur } => {
                let list = mk();
                for (i, text) in opts.iter().enumerate() {
                    add(list, GENERAL_MENU_ID + row * 100 + i, &esc(text), cur == i, !enabled);
                }
                popup(general, list, label);
            }
        }
    }
    popup(menu, general, "일반");

    let play = mk();
    add(play, 2, "재생/일시정지\tSpace", false, s.idle);
    add(play, 17, "이전 파일\tPgUp", false, s.plcount <= 1);
    add(play, 18, "다음 파일\tPgDn", false, s.plcount <= 1);
    sep(play);
    add(play, 28, "배속 높이기\t]", false, false);
    add(play, 29, "배속 낮추기\t[", false, false);
    add(play, 5, "배속 원래대로\tBackspace", false, false);
    sep(play);
    add(play, 14, "구간 반복 (A-B)\tL", s.ab_a >= 0.0, false);
    let (vk, ctrl) = c.keys[A_AB_CLEAR];
    let clear_text = if vk == 0 { "구간 반복 해제".to_string() } else { format!("구간 반복 해제\t{}", settings::key_text(vk, ctrl)) };
    add(play, 30, &clear_text, false, s.ab_a < 0.0);
    add(play, 15, "한 파일 반복\tCtrl+L", !(loop_file.is_empty() || loop_file == "no"), false);

    popup(menu, play, "재생");

    let with_key = |text: String, act: usize| {
        let (vk, ctrl) = c.keys[act];
        if vk == 0 { text } else { format!("{text}\t{}", settings::key_text(vk, ctrl)) }
    };

    let video = mk();
    add(video, 23, "하드웨어 디코딩", c.hwdec, false);
    let info_on = INFO_OSD.with(|c| c.get()).is_some();
    add(video, 24, &with_key("영상 정보".to_string(), A_INFO), info_on, s.idle);
    let items = settings::video_menu_items();
    for kind in [3usize, 0, 1, 2] {
        let (name, opts, cur) = items[kind];
        let sub = mk();
        for (i, label) in opts.iter().enumerate() {
            add(sub, VIDEO_MENU_ID + kind * 20 + i, label, cur == i, false);
        }
        popup(video, sub, name);
    }
    sep(video);
    add(video, 204, "좌우 반전", c.pic[Q_HFLIP] != 0, c.hwdec);
    add(video, 205, "상하 반전", c.pic[Q_VFLIP] != 0, c.hwdec);
    if c.hwdec {
        add(video, 0, "↳ 하드웨어 디코딩을 끄면 사용 가능", false, true);
    }
    let vs = mk();
    for (i, (label, act)) in VS_MENU.iter().enumerate() {
        add(vs, 180 + i, &with_key(label.to_string(), *act), false, s.idle);
    }
    popup(video, vs, "영상 폭/높이 조절");
    let size = mk();
    for i in 0..SIZE_KEYS {
        let value = match c.sizes[i] {
            v if v <= SIZE_OFF => "사용 안 함".to_string(),
            v if v >= SIZE_MAXIMIZE => "최대화".to_string(),
            v => format!("{v}%"),
        };
        let text = with_key(format!("화면 크기 {} ({value})", i + 1), A_SIZE1 + i);
        add(size, 190 + i, &text, false, c.sizes[i] <= SIZE_OFF);
    }
    popup(video, size, "화면 크기");
    let ratio = mk();
    let cur_ratio = cfg().pic[Q_ASPECT].max(0) as usize;
    for (i, label) in settings::ASPECT_OPTS.iter().enumerate() {
        add(ratio, 70 + i, label, cur_ratio == i, false);
    }
    popup(video, ratio, "화면 비율");
    let rotate = mk();
    for (i, label) in settings::ROTATE_OPTS.iter().enumerate() {
        add(rotate, 200 + i, label, c.pic[Q_ROTATE] == i as i32, false);
    }
    popup(video, rotate, "회전");
    let zoom = mk();
    add(zoom, 195, &with_key("확대".to_string(), A_ZOOM_IN), false, false);
    add(zoom, 196, &with_key("축소".to_string(), A_ZOOM_OUT), false, false);
    popup(video, zoom, &format!("확대 ({}%)", c.pic[Q_ZOOM]));
    let fill = mk();
    add(fill, 197, &with_key("늘리기".to_string(), A_PANSCAN_UP), false, false);
    add(fill, 198, &with_key("줄이기".to_string(), A_PANSCAN_DOWN), false, false);
    popup(video, fill, &format!("화면 채우기 ({}%)", c.pic[Q_PANSCAN]));
    let color = mk();
    for (i, (_, name)) in COLOR_ITEMS.iter().enumerate() {
        if i > 0 {
            sep(color);
        }
        let n = i * 2;
        add(color, 210 + n + 1, &with_key(format!("{name} 올리기"), A_COLOR1 + n + 1), false, false);
        add(color, 210 + n, &with_key(format!("{name} 낮추기"), A_COLOR1 + n), false, false);
    }
    popup(video, color, "색 조절");
    popup(menu, video, "영상");

    let sound = mk();
    let am = mk();
    if audio.is_empty() {
        add(am, 0, "(없음)", false, true);
    } else {
        add(am, 1000, "끄기", !audio.iter().any(|t| t.selected), false);
        for t in &audio {
            add(am, 1000 + t.id.max(1) as usize, &esc(&t.name), t.selected, false);
        }
    }
    popup(sound, am, "오디오 트랙\tK");
    sep(sound);
    add(sound, 221, &with_key(format!("싱크 +{ADELAY_STEP}ms"), A_ADELAY_INC), false, false);
    add(sound, 220, &with_key(format!("싱크 -{ADELAY_STEP}ms"), A_ADELAY_DEC), false, false);
    add(sound, 222, &with_key(format!("싱크 원래대로 (현재 {:+}ms)", c.pic[Q_ADELAY]), A_ADELAY_RESET), false, false);
    sep(sound);
    // 켬/끔 항목을 먼저, 그 아래에 선택 항목(출력 장치부터)을 둔다
    let items = settings::audio_menu_items();
    for item in &items {
        if let settings::AudioMenu::Toggle { row, label, on } = item {
            add(sound, AUDIO_MENU_ID + row * 100, label, *on, false);
        }
    }
    sep(sound);
    let mut choices: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            settings::AudioMenu::Choice { row, label, opts, cur } => Some((*row, *label, *opts, *cur)),
            _ => None,
        })
        .collect();
    choices.sort_by_key(|c| c.1 != "최대 볼륨");
    let mut prefer: Option<HMENU> = None;
    for (row, label, opts, cur) in choices {
        let list = mk();
        for (i, text) in opts.iter().take(100).enumerate() {
            add(list, AUDIO_MENU_ID + row * 100 + i, &esc(text), cur == i, !settings::audio_row_enabled(row));
        }
        match label.strip_prefix("선호 오디오 언어 ") {
            Some(rank) => {
                let group = *prefer.get_or_insert_with(|| {
                    let group = mk();
                    popup(sound, group, "선호 오디오");
                    group
                });
                popup(group, list, rank);
            }
            None => popup(sound, list, label),
        }
    }
    popup(menu, sound, "오디오");

    let sm = mk();
    add(sm, 6, "자막 파일 열기...", false, false);
    let tracks = mk();
    for t in &subs {
        add(tracks, 2000 + t.id.max(1) as usize, &esc(&t.name), t.selected, false);
    }
    if subs.is_empty() {
        add(tracks, 0, "(없음)", false, true);
    }
    popup(sm, tracks, &with_key("자막 트랙".to_string(), A_SUB_CYCLE));
    sep(sm);
    add(sm, 13, "자막 표시\tV", sub_vis, false);
    let mut prefer: Option<HMENU> = None;
    let mut items = settings::sub_menu_items();
    items.sort_by_key(|(item, _)| matches!(item, settings::AudioMenu::Choice { .. }));
    for (item, enabled) in items {
        match item {
            settings::AudioMenu::Toggle { row, label, on } => add(sm, SUB_PREF_MENU_ID + row * 100, label, on, !enabled),
            settings::AudioMenu::Choice { row, label, opts, cur } => {
                let list = mk();
                for (i, text) in opts.iter().take(100).enumerate() {
                    add(list, SUB_PREF_MENU_ID + row * 100 + i, &esc(text), cur == i, !enabled);
                }
                match label.strip_prefix("선호 자막 언어 ") {
                    Some(rank) => {
                        let group = *prefer.get_or_insert_with(|| {
                            let group = mk();
                            popup(sm, group, "선호 자막 언어");
                            group
                        });
                        popup(group, list, rank);
                    }
                    None => popup(sm, list, label),
                }
            }
        }
    }
    let style = mk();
    let number = |menu: HMENU, i: usize| {
        let (q, name, _, dec, inc) = SUB_STEPS[i];
        let (up, down) = ((inc, 1, "늘리기"), (dec, 0, "줄이기"));
        let pair = if q == Q_SPOS { [(dec, 0, "올리기"), (inc, 1, "내리기")] } else { [up, down] };
        for (act, dir, label) in pair {
            add(menu, SUB_MENU_ID + i * 2 + dir, &with_key(format!("{name} {label}"), act), false, false);
        }
    };
    let choice = |q: usize, base: usize, name: &str, act: Option<usize>| {
        let list = mk();
        for (i, label) in settings::sub_opts(q).iter().enumerate() {
            add(list, SUB_MENU_ID + base + i, label, c.pic[q] == i as i32, false);
        }
        let title = name.to_string();
        popup(style, list, &act.map_or(title.clone(), |a| with_key(title.clone(), a)));
    };
    let colors = |q: usize, base: usize, name: &str| {
        let opts = settings::sub_opts(q);
        let custom = c.pic[q] >= COLOR_CUSTOM;
        for (i, label) in opts.iter().enumerate() {
            let last = i + 1 == opts.len();
            let checked = if custom { last } else { c.pic[q] == i as i32 };
            let text = if last { format!("{name} {label}") } else { format!("{name}: {label}") };
            add(style, SUB_MENU_ID + base + i, &text, checked, false);
        }
    };
    sep(sm);
    number(sm, 0);
    add(sm, SUB_MENU_ID + 100, "글자 굵게", c.pic[Q_SBOLD] != 0, false);
    add(sm, SUB_MENU_ID + 101, "글자 기울임", c.pic[Q_SITALIC] != 0, false);
    sep(sm);
    let delay = with_mpv_r(|m| m.get_property::<f64>("sub-delay").unwrap_or(0.0)).unwrap_or(0.0);
    add(sm, 11, &with_key("자막 싱크 +0.1초".to_string(), A_SUB_INC), false, false);
    add(sm, 10, &with_key("자막 싱크 -0.1초".to_string(), A_SUB_DEC), false, false);
    add(sm, 12, &with_key(format!("자막 싱크 원래대로 (현재 {delay:+.1}초)"), A_SUB_SYNC_RESET), false, false);
    sep(sm);
    colors(Q_SCOLOR, 200, "글자 색");
    sep(style);
    colors(Q_SBCOLOR, 250, "외곽선 색");
    for i in 1..SUB_STEPS.len() {
        sep(style);
        number(style, i);
    }
    sep(style);
    choice(Q_SALIGN, 300, "가로 정렬", Some(A_SALIGN));
    choice(Q_SJUSTIFY, 350, "줄 맞춤", Some(A_SJUSTIFY));
    popup(sm, style, "자막 스타일");
    sep(sm);
    let gen_on = subgen::enabled();
    let gm = mk();
    let tm = mk();
    let sub_row = |parent: HMENU, name: &str| match settings::sub_menu_row(name) {
        Some((settings::AudioMenu::Toggle { row, label, on }, enabled)) => {
            let text = if label == "생성 후 자동 번역" { with_key(label.to_string(), A_TR_AUTO) } else { label.to_string() };
            add(parent, SUB_PREF_MENU_ID + row * 100, &text, on, !enabled)
        }
        Some((settings::AudioMenu::Choice { row, label, opts, cur }, enabled)) => {
            let list = mk();
            for (i, text) in opts.iter().take(100).enumerate() {
                add(list, SUB_PREF_MENU_ID + row * 100 + i, &esc(text), cur == i, !enabled);
            }
            popup(parent, list, label);
        }
        None => {}
    };
    sub_row(gm, "인식 엔진");
    // 인식 언어: 설정창 자막 탭 -> 자막 자동 생성의 같은 항목과 같은 값
    let lang = mk();
    let cur_lang = subgen::lang_index();
    if subgen::settings().t2 {
        for i in subgen::lang_list() {
            add(lang, WLANG_MENU_ID + i, subgen::LANG_LABELS[i], cur_lang == i, !gen_on);
        }
    } else {
        let others = mk();
        for (i, label) in subgen::LANG_LABELS.iter().enumerate().take(WLANG_COMMON) {
            add(lang, WLANG_MENU_ID + i, label, cur_lang == i, !gen_on);
        }
        for (title, first, last) in WLANG_GROUPS {
            let group = mk();
            let mut has_cur = false;
            for (i, label) in subgen::LANG_LABELS.iter().enumerate().skip(WLANG_COMMON) {
                if (first..=last).contains(&initial_index(label)) {
                    add(group, WLANG_MENU_ID + i, label, cur_lang == i, !gen_on);
                    has_cur |= cur_lang == i;
                }
            }
            let flags = if has_cur { MF_POPUP | MF_CHECKED } else { MF_POPUP };
            let _ = AppendMenuW(others, flags, group.0 as usize, &HSTRING::from(title));
        }
        sep(lang);
        let other_title = match subgen::LANG_LABELS.get(cur_lang) {
            Some(name) if cur_lang >= WLANG_COMMON => format!("그 외 언어 ({name})"),
            _ => "그 외 언어".to_string(),
        };
        popup(lang, others, &other_title);
    }
    popup(gm, lang, "인식 언어");
    sub_row(tm, "동시 번역 줄 수");
    sub_row(gm, "생성 후 자동 번역");
    match subgen::progress_percent() {
        Some(p) => add(gm, 61, &format!("자막 자동 생성 취소 ({p}%)\tCtrl+G"), false, false),
        None => {
            let engine = subgen::engine_name(subgen::settings().t2);
            add(gm, 60, &format!("자막 자동 생성 ({engine})\tG"), false, s.idle || !gen_on);
            if subgen::existing_for_current() {
                add(gm, 62, "자막 다시 생성 (저장된 자막 덮어쓰기)", false, s.idle || !gen_on);
            }
        }
    }
    let tr_off = s.idle || subgen::progress_percent().is_some();
    match translate::progress_percent() {
        Some(p) => {
            add(tm, 69, &with_key(format!("번역 취소 ({p}%)"), A_TR_CANCEL), false, false);
            match translate::current_job_live() {
                Some(true) => add(tm, 68, &with_key("전체 번역".to_string(), A_TR_START), false, false),
                Some(false) => add(tm, 66, &with_key("실시간 번역".to_string(), A_TR_LIVE), false, false),
                None => {}
            }
        }
        None => {
            add(tm, 66, &with_key("실시간 번역".to_string(), A_TR_LIVE), false, tr_off);
            add(tm, 68, &with_key("전체 번역".to_string(), A_TR_START), false, tr_off);
            if translate::translated_for_current() {
                add(tm, 65, "자막 다시 번역 (번역 자막 덮어쓰기)", false, tr_off);
            }
        }
    }
    popup(sm, gm, "자막 자동 생성");
    popup(sm, tm, "자막 번역");
    add(sm, 67, &with_key("구성 요소 관리...".to_string(), A_COMPONENTS), false, false);
    popup(menu, sm, "자막");
    let om = mk();
    let choice = |q: usize, base: usize, name: &str| {
        let list = mk();
        let opts = settings::sub_opts(q);
        let custom = c.pic[q] >= COLOR_CUSTOM;
        for (i, label) in opts.iter().enumerate() {
            let checked = if custom { i + 1 == opts.len() } else { c.pic[q] == i as i32 };
            add(list, OSD_MENU_ID + base + i, label, checked, false);
        }
        popup(om, list, name);
    };
    let step = |n: usize, label: &str, act: usize| add(om, OSD_MENU_ID + 400 + n, &with_key(label.to_string(), act), false, false);
    choice(Q_OSD_TIME, 0, "표시 시간");
    choice(Q_OSD_FONT, 100, "글꼴");
    sep(om);
    step(1, "글자 크기 늘리기", A_OSD_SIZE_INC);
    step(0, "글자 크기 줄이기", A_OSD_SIZE_DEC);
    add(om, OSD_MENU_ID + 404, "글자 굵게", c.pic[Q_OSD_BOLD] != 0, false);
    choice(Q_OSD_COLOR, 200, "글자 색");
    sep(om);
    step(3, "테두리 두께 늘리기", A_OSD_BSIZE_INC);
    step(2, "테두리 두께 줄이기", A_OSD_BSIZE_DEC);
    choice(Q_OSD_BCOLOR, 300, "테두리 색");
    popup(menu, om, "OSD 메시지");
    let cb = mk();
    let percent = |q: usize, base: usize, name: &str, presets: &[i32], inc: usize, dec: usize| {
        let list = mk();
        add(list, CTL_MENU_ID + base + 1, &with_key("늘리기".to_string(), inc), false, false);
        add(list, CTL_MENU_ID + base, &with_key("줄이기".to_string(), dec), false, false);
        sep(list);
        for (i, v) in presets.iter().enumerate() {
            add(list, CTL_MENU_ID + base + 10 + i, &format!("{v}%"), c.pic[q] == *v, false);
        }
        popup(cb, list, &format!("{name} ({}%)", c.pic[q]));
    };
    percent(Q_CTL_PCT, 0, "크기", &CTL_SIZE_PRESETS, A_CTL_SIZE_INC, A_CTL_SIZE_DEC);
    percent(Q_CTL_OPACITY, 100, "불투명도", &CTL_OPACITY_PRESETS, A_CTL_OPA_INC, A_CTL_OPA_DEC);
    let hide = mk();
    for (i, label) in settings::HIDE_OPTS.iter().enumerate() {
        add(hide, CTL_MENU_ID + 200 + i, label, c.pic[Q_CTL_HIDE] == settings::hide_stored(i), false);
    }
    popup(cb, hide, "자동 숨김 시간");
    sep(cb);
    add(cb, CTL_MENU_ID + 304, "컨트롤 바 고정", c.pic[Q_WIN_FIX] != 0, false);
    add(cb, CTL_MENU_ID + 303, "빈 화면에서도 자동 숨김", c.hide_idle, c.pic[Q_WIN_FIX] != 0);
    add(cb, CTL_MENU_ID + 300, "일시정지 중에는 항상 표시", c.pic[Q_CTL_PAUSE] != 0, c.pic[Q_WIN_FIX] != 0);
    add(cb, CTL_MENU_ID + 301, "시크바 미리보기 (썸네일)", c.thumbs, false);
    add(cb, CTL_MENU_ID + 302, "챕터 표시", c.show_chapters, false);
    popup(menu, cb, "컨트롤 바");
    let shot = mk();
    add(shot, 16, "스크린샷\tS", false, s.idle);
    match snapshot::progress() {
        Some((done, total)) => add(shot, 64, &format!("전체 장면 스냅샷 취소 ({done}/{total})"), false, false),
        None => add(shot, 63, &with_key("전체 장면 스냅샷".to_string(), A_SNAPSHOT), false, s.idle),
    }
    sep(shot);
    let choice = |q: usize, base: usize, name: &str| {
        let list = mk();
        for (i, label) in settings::sub_opts(q).iter().enumerate() {
            add(list, SHOT_MENU_ID + base + i, label, c.pic[q] == i as i32, false);
        }
        popup(shot, list, name);
    };
    add(shot, SHOT_MENU_ID + 3, "저장 폴더 열기", false, false);
    let dir = mk();
    let cur_dir = settings::shot_dir_choice();
    for (i, label) in ["사진\\MD_Player (기본)", "프로그램 폴더의 Screenshots", "폴더 직접 지정..."].iter().enumerate() {
        add(dir, SHOT_MENU_ID + i, label, cur_dir == i, false);
    }
    popup(shot, dir, "저장 폴더");
    choice(Q_SHOT_TPL, 100, "파일 이름 형식");
    sep(shot);
    add(shot, SHOT_MENU_ID + 4, "고비트 색 유지", c.pic[Q_SHOT_HBD] != 0, false);
    choice(Q_SHOT_FMT, 200, "이미지 형식");
    sep(shot);
    choice(Q_SHOT_MODE, 300, "스크린샷 내용");
    popup(menu, shot, "스크린샷");
    sep(menu);
    add(menu, 3, "전체 화면\tF", s.fullscreen, false);
    let zoomed = !s.fullscreen && unsafe { IsZoomed(main) }.as_bool();
    add(menu, 93, &with_key("최대 화면".to_string(), A_MAXIMIZE), zoomed, false);
    add(menu, 4, "항상 위\tT", s.topmost, false);
    sep(menu);
    add(menu, 92, &with_key("재생 목록".to_string(), A_LIST), s.list_open, false);
    add(menu, 91, &with_key("환경 설정".to_string(), A_SETTINGS), false, false);
    add(menu, 90, &with_key("프로그램 정보".to_string(), A_ABOUT), false, false);
    sep(menu);
    add(menu, 9, "끝내기\tAlt+F4", false, false);

    st(|s| s.menu_open = true);
    fix_zorder();
    let _ = SetForegroundWindow(main);
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, main, None).0;
    st(|s| s.menu_open = false);
    poke();
    let _ = DestroyMenu(menu);
    match cmd {
        1 => open_file_dialog(main),
        2 => toggle_pause(),
        8 => open_folder_dialog(main),
        7 => open_url_dialog(main),
        3 => toggle_fullscreen(main),
        4 => toggle_topmost(main),
        5 => reset_speed(),
        28 => change_speed(1),
        29 => change_speed(-1),
        6 => open_sub_dialog(main),
        10 => sub_delay(-0.1),
        11 => sub_delay(0.1),
        12 => reset_sub_delay(),
        13 => toggle_sub_visibility(),
        14 => ab_loop(),
        30 => clear_ab_loop(),
        15 => toggle_file_loop(),
        16 => take_screenshot(),
        17 => mpv_cmd("playlist-prev", &[]),
        18 => mpv_cmd("playlist-next", &[]),
        24 => toggle_info_osd(),
        23 => {
            let c = cfg_update(|c| c.hwdec = !c.hwdec);
            mpv_cmd("set", &["hwdec", hwdec_value(&c)]);
            osd(if c.hwdec { "하드웨어 디코딩: 켬" } else { "하드웨어 디코딩: 끔" });
            settings::repaint_open();
        }
        70..=79 => {
            settings::set_aspect((cmd - 70) as usize);
            osd(&format!("화면 비율: {}", aspect_name()));
        }
        100..=179 => {
            let n = cmd as usize - VIDEO_MENU_ID;
            if let Some(msg) = settings::set_video_menu(n / 20, n % 20) {
                osd(&msg);
            }
        }
        180..=184 => match VS_MENU[(cmd - 180) as usize].1 {
            A_VS_H_UP => vs_step(0, 1),
            A_VS_H_DOWN => vs_step(0, -1),
            A_VS_W_UP => vs_step(1, 0),
            A_VS_W_DOWN => vs_step(-1, 0),
            _ => {
                vs_reset(true);
                poke();
            }
        },
        190..=194 => unsafe { apply_win_size(main, cfg().sizes[(cmd - 190) as usize]) },
        195 => step_picture(Q_ZOOM, 1),
        196 => step_picture(Q_ZOOM, -1),
        197 => step_picture(Q_PANSCAN, 1),
        198 => step_picture(Q_PANSCAN, -1),
        200..=203 => {
            let i = (cmd - 200) as usize;
            settings::step_picture_value(Q_ROTATE, i as i32 - cfg().pic[Q_ROTATE]);
            osd(&format!("회전: {}", settings::ROTATE_OPTS[i]));
        }
        204 | 205 => {
            let (q, name) = if cmd == 204 { (Q_HFLIP, "좌우 반전") } else { (Q_VFLIP, "상하 반전") };
            let on = cfg().pic[q] == 0;
            settings::step_picture_value(q, if on { 1 } else { -1 });
            osd(&format!("{name}: {}", if on { "켬" } else { "끔" }));
        }
        210..=219 => step_color((cmd - 210) as usize),
        220 => step_audio_delay(-ADELAY_STEP),
        221 => step_audio_delay(ADELAY_STEP),
        222 => step_audio_delay(-cfg().pic[Q_ADELAY]),
        30000..=30999 => sub_style_command(main, cmd as usize - SUB_MENU_ID),
        31000..=31999 => osd_menu_command(main, cmd as usize - OSD_MENU_ID),
        32000..=32999 => ctl_menu_command(cmd as usize - CTL_MENU_ID),
        33000..=33999 => shot_menu_command(main, cmd as usize - SHOT_MENU_ID),
        40000..=49999 => {
            let n = cmd as usize - SUB_PREF_MENU_ID;
            if let Some(msg) = settings::set_sub_menu(n / 100, n % 100) {
                osd(&msg);
            }
        }
        34000..=39999 => {
            let n = cmd as usize - GENERAL_MENU_ID;
            if let Some(msg) = settings::set_general_menu(n / 100, n % 100) {
                osd(&msg);
            }
        }
        20000..=29999 => {
            let n = cmd as usize - AUDIO_MENU_ID;
            if let Some(msg) = settings::set_audio_menu(n / 100, n % 100) {
                osd(&msg);
            }
        }
        50000..=50999 => {
            subgen::set_lang(cmd as usize - WLANG_MENU_ID);
            settings::repaint_open();
        }
        60 => subgen::start(false),
        63 => snapshot::start(),
        64 => snapshot::cancel(),
        61 => subgen::cancel(),
        62 => subgen::start(true),
        65 => translate::start(false, true),
        66 => translate::start(true, false),
        68 => translate::start(false, false),
        69 => translate::cancel(),
        67 => unsafe { settings::open_components(main) },
        90 => release::show_about(main),
        91 => settings::open(main),
        92 => toggle_list(main),
        93 => toggle_maximize(main),
        9 => {
            let _ = PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        1000 => {
            mpv_cmd("set", &["aid", "no"]);
            osd("오디오: 끔");
        }
        1001..=1999 => {
            mpv_cmd("set", &["aid", &format!("{}", cmd - 1000)]);
            osd_track("audio", "오디오");
        }
        2001..=2999 => {
            mpv_cmd("set", &["sid", &format!("{}", cmd - 2000)]);
            osd_track("sub", "자막");
        }
        _ => {}
    }
}

/// 컨텍스트 메뉴 등을 시스템 다크/라이트 설정에 맞추기 (uxtheme 비공개 서수, 실패해도 무시)
unsafe fn enable_dark_menus() {
    if let Ok(lib) = LoadLibraryW(w!("uxtheme.dll")) {
        if let Some(f) = GetProcAddress(lib, PCSTR(135usize as *const u8)) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(1);
        }
        if let Some(f) = GetProcAddress(lib, PCSTR(136usize as *const u8)) {
            let flush: extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

/// 플레이어와 설정창의 어둡게/밝게: 설정창 "화면" 항목이 시스템 따라가기가 아니면 그 값을 쓴다
fn app_dark() -> bool {
    match cfg().pic[Q_THEME] {
        1 => true,
        2 => false,
        _ => system_dark(),
    }
}

fn system_dark() -> bool {
    unsafe {
        let mut v: u32 = 1;
        let mut sz: u32 = 4;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut sz),
        );
        if r.0 == 0 { v == 0 } else { true }
    }
}

// --- 테마 / GDI 도우미

struct Theme {
    bg: COLORREF,
    text: COLORREF,
    /// 가는 선 아이콘(재생 목록 열기 버튼, 목록 창 하단 도구 버튼) 전용 색: 면 도형보다 선명해 보이므로 살짝 어둡게 쓴다
    icon_thin: COLORREF,
    sub: COLORREF,
    track: COLORREF,
    accent: COLORREF,
    hover: COLORREF,
    press: COLORREF,
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

/// 클래식 다크(팟플레이어 기본 스킨 느낌): 항상 어두운 색을 쓴다
fn bar_theme(dark: bool) -> Theme {
    let mut th = theme(dark);
    if skin::current() == skin::Skin::Button {
        th.bg = rgb(32, 32, 32);
        th.hover = rgb(52, 52, 52);
        th.press = rgb(68, 68, 68);
        th.track = rgb(70, 70, 70);
    }
    th
}

/// 버튼 바 디자인의 구분선 색: 검은 선과, 그 옆에 붙여 홈이 파인 것처럼 보이게 하는 밝은 선
const GROOVE_DARK: COLORREF = COLORREF(0x0000_0000);
const GROOVE_LIGHT: COLORREF = COLORREF(0x003C_3C3C); // (60, 60, 60)

fn boxed_skin() -> bool {
    skin::current() == skin::Skin::Button
}

fn theme(_dark: bool) -> Theme {
    Theme {
        bg: rgb(20, 20, 20),
        text: rgb(230, 230, 230),
        icon_thin: rgb(200, 200, 200),
        sub: rgb(189, 189, 189),
        track: rgb(58, 58, 58),
        accent: rgb(61, 139, 255),
        hover: rgb(40, 40, 40),
        press: rgb(56, 56, 56),
    }
}

thread_local! {
    // 컨트롤 바를 2단계로 그릴 때 쓰는 플래그: 도형만(글자 건너뜀) / 글자만(도형 건너뜀)
    static SKIP_SHAPES: Cell<bool> = const { Cell::new(false) };
    static SKIP_TEXT: Cell<bool> = const { Cell::new(false) };
}

unsafe fn fill_rect(hdc: HDC, r: &RECT, c: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let b = CreateSolidBrush(c);
    FillRect(hdc, r, b);
    let _ = DeleteObject(HGDIOBJ(b.0));
}

unsafe fn fill_round(hdc: HDC, l: i32, t: i32, r: i32, b: i32, rad: i32, c: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let br = CreateSolidBrush(c);
    let ob = SelectObject(hdc, HGDIOBJ(br.0));
    let op = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = RoundRect(hdc, l, t, r + 1, b + 1, rad * 2, rad * 2);
    SelectObject(hdc, op);
    SelectObject(hdc, ob);
    let _ = DeleteObject(HGDIOBJ(br.0));
}

unsafe fn fill_ellipse(hdc: HDC, l: i32, t: i32, r: i32, b: i32, c: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let br = CreateSolidBrush(c);
    let ob = SelectObject(hdc, HGDIOBJ(br.0));
    let op = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = Ellipse(hdc, l, t, r + 1, b + 1);
    SelectObject(hdc, op);
    SelectObject(hdc, ob);
    let _ = DeleteObject(HGDIOBJ(br.0));
}

/// 가장자리가 매끄러운 원: 화소마다 원이 덮는 비율을 거리로 계산해 알파 합성한다
unsafe fn fill_circle_smooth(hdc: HDC, ox: f32, oy: f32, r: f32, col: COLORREF, ss: i32) {
    if SKIP_SHAPES.with(|f| f.get()) || r <= 0.0 {
        return;
    }
    let left = (ox - r).floor() as i32 - 1;
    let top = (oy - r).floor() as i32 - 1;
    let cells = (r * 2.0).ceil() as i32 + 3;
    let side = cells * ss;
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        return;
    };
    if !bits.is_null() {
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (side * side) as usize);
        let (cr, cg, cb) = ((col.0 & 0xFF) as f32, ((col.0 >> 8) & 0xFF) as f32, ((col.0 >> 16) & 0xFF) as f32);
        for (i, px) in buf.iter_mut().enumerate() {
            let dx = (left + (i as i32 % side) / ss) as f32 + 0.5 - ox;
            let dy = (top + (i as i32 / side) / ss) as f32 + 0.5 - oy;
            let a = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let ch = |v: f32| (v * a).round() as u32;
            *px = (ch(255.0) << 24) | (ch(cr) << 16) | (ch(cg) << 8) | ch(cb);
        }
        let mem = CreateCompatibleDC(hdc);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = AlphaBlend(hdc, left * ss, top * ss, side, side, mem, 0, 0, side, side, bf);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
    }
    let _ = DeleteObject(HGDIOBJ(bmp.0));
}

/// 시크바 빛 번짐: 재생된 부분(캡슐)과 핸들 원의 바깥 거리에 따라 하늘색을 가우스 곡선으로 옅어지게 하는 반투명 막
unsafe fn draw_seek_glow(hdc: HDC, x0: i32, hx: f32, hy: f32, ty0: i32, ty1: i32, hrf: f32, scale: f32, col: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let sigma = 2.8 * scale;
    let reach = 9.0 * scale;
    let amp = 0.11f32;
    let tail = (-(reach * reach) / (2.0 * sigma * sigma)).exp();
    let ri = reach.ceil() as i32 + 1;
    let ty = (ty0 + ty1) as f32 / 2.0;
    let half_tk = (ty1 - ty0) as f32 / 2.0;
    let left = x0 - ri;
    let right = (hx + hrf).ceil() as i32 + ri + 1;
    let top = (hy - hrf).floor() as i32 - ri;
    let bottom = (hy + hrf).ceil() as i32 + ri + 1;
    let (w, h) = (right - left, bottom - top);
    if w <= 0 || h <= 0 {
        return;
    }
    // 거리 -> 알파 표(1/16 px 간격)
    const STEPS: usize = 16;
    let n = (reach * STEPS as f32).ceil() as usize + 2;
    let mut lut = vec![0f32; n];
    for (i, v) in lut.iter_mut().enumerate() {
        let d = i as f32 / STEPS as f32;
        *v = if d >= reach { 0.0 } else { amp * (((-(d * d) / (2.0 * sigma * sigma)).exp() - tail) / (1.0 - tail)).max(0.0) };
    }
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        return;
    };
    if !bits.is_null() {
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        let (cr, cg, cb) = ((col.0 & 0xFF) as f32, ((col.0 >> 8) & 0xFF) as f32, ((col.0 >> 16) & 0xFF) as f32);
        let (fx0, fx1) = (x0 as f32, hx);
        for iy in 0..h {
            let fy = (top + iy) as f32 + 0.5;
            let dy_t = (fy - ty).abs();
            let dy_h = fy - hy;
            for ix in 0..w {
                let fx = (left + ix) as f32 + 0.5;
                let cx = fx.clamp(fx0, fx1);
                let d1 = ((fx - cx) * (fx - cx) + dy_t * dy_t).sqrt() - half_tk;
                let d2 = ((fx - hx) * (fx - hx) + dy_h * dy_h).sqrt() - hrf;
                let d = d1.min(d2).max(0.0);
                let a = lut[((d * STEPS as f32) as usize).min(n - 1)];
                if a <= 0.0 {
                    continue;
                }
                let a8 = (a * 255.0).round() as u32;
                let af = a8 as f32 / 255.0;
                buf[(iy * w + ix) as usize] = (a8 << 24) | (((cr * af).round() as u32) << 16) | (((cg * af).round() as u32) << 8) | ((cb * af).round() as u32);
            }
        }
        let mem = CreateCompatibleDC(hdc);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = AlphaBlend(hdc, left, top, w, h, mem, 0, 0, w, h, bf);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
    }
    let _ = DeleteObject(HGDIOBJ(bmp.0));
}

unsafe fn fill_poly(hdc: HDC, pts: &[(i32, i32)], c: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let v: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
    let br = CreateSolidBrush(c);
    let pen = CreatePen(PS_SOLID, 1, c);
    let ob = SelectObject(hdc, HGDIOBJ(br.0));
    let op = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = Polygon(hdc, &v);
    SelectObject(hdc, op);
    SelectObject(hdc, ob);
    let _ = DeleteObject(HGDIOBJ(br.0));
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

unsafe fn polyline(hdc: HDC, pts: &[(i32, i32)], width: i32, c: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) {
        return;
    }
    let v: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
    let pen = CreatePen(PS_SOLID, width.max(1), c);
    let op = SelectObject(hdc, HGDIOBJ(pen.0));
    let _ = Polyline(hdc, &v);
    SelectObject(hdc, op);
    let _ = DeleteObject(HGDIOBJ(pen.0));
}

/// 높이 h 인 칸에 DT_VCENTER 로 글자를 그릴 때의 밑선 위치
unsafe fn baseline_y(hdc: HDC, font: HFONT, h: i32) -> i32 {
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut tm);
    SelectObject(hdc, old);
    (h - tm.tmHeight) / 2 + tm.tmAscent
}

unsafe fn mkfont(px: i32, weight: i32) -> HFONT {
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

/// 그레이스케일 안티앨리어싱 글꼴(ClearType 의 색 번짐이 없다)
#[allow(dead_code)]
unsafe fn mkfont_aa(px: i32, weight: i32) -> HFONT {
    CreateFontW(
        -px, 0, 0, 0, weight, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        w!("Segoe UI"),
    )
}

/// 글자(숫자)의 실제 잉크 영역이 (cx, cy) 한가운데 오도록 그린다
#[allow(dead_code)]
unsafe fn draw_text_ink_centered(hdc: HDC, font: HFONT, s: &str, cx: i32, cy: i32, color: COLORREF) {
    if SKIP_TEXT.with(|f| f.get()) || s.is_empty() {
        return;
    }
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut tm);
    let one = FIXED { fract: 0, value: 1 };
    let mat = MAT2 { eM11: one, eM12: FIXED::default(), eM21: FIXED::default(), eM22: one };
    let (mut ink_l, mut ink_r, mut pen) = (i32::MAX, i32::MIN, 0i32);
    let (mut top, mut bot) = (i32::MAX, i32::MIN);
    let mut ok = true;
    for ch in s.chars() {
        let mut gm = GLYPHMETRICS::default();
        if GetGlyphOutlineW(hdc, ch as u32, GGO_METRICS, &mut gm, 0, None, &mat) == u32::MAX {
            ok = false;
            break;
        }
        let l = pen + gm.gmptGlyphOrigin.x;
        ink_l = ink_l.min(l);
        ink_r = ink_r.max(l + gm.gmBlackBoxX as i32);
        top = top.min(-gm.gmptGlyphOrigin.y);
        bot = bot.max(-gm.gmptGlyphOrigin.y + gm.gmBlackBoxY as i32);
        pen += gm.gmCellIncX as i32;
    }
    let (x0, y0) = if ok && ink_l <= ink_r && top <= bot {
        (cx - (ink_l + ink_r) / 2, cy - (top + bot) / 2 - tm.tmAscent)
    } else {
        (cx - tm.tmAveCharWidth * s.chars().count() as i32 / 2, cy - tm.tmHeight / 2)
    };
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    let buf: Vec<u16> = s.encode_utf16().collect();
    let _ = TextOutW(hdc, x0, y0, &buf);
    SelectObject(hdc, old);
}

unsafe fn draw_text(hdc: HDC, font: HFONT, s: &str, rc: &RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    if SKIP_TEXT.with(|f| f.get()) {
        return;
    }
    if s.is_empty() || rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    SetBkMode(hdc, TRANSPARENT);
    SetTextColor(hdc, color);
    let mut buf: Vec<u16> = s.encode_utf16().collect();
    let n = buf.len();
    buf.push(0);
    let mut r = *rc;
    DrawTextW(hdc, &mut buf[..n], &mut r, flags);
    SelectObject(hdc, old);
}

/// 시간 표시 오른쪽 글자를 그린다
unsafe fn draw_time_tail(hdc: HDC, font: HFONT, s: &str, rc: &RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    let Some(num) = s.strip_prefix("- ") else {
        draw_text(hdc, font, s, rc, color, flags);
        return;
    };
    if SKIP_TEXT.with(|f| f.get()) || rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let glyph = |c: char| {
        let mut gm = GLYPHMETRICS::default();
        let one = FIXED { fract: 0, value: 1 };
        let zero = FIXED { fract: 0, value: 0 };
        let mat = MAT2 { eM11: one, eM12: zero, eM21: zero, eM22: one };
        let r = GetGlyphOutlineW(hdc, c as u32, GGO_METRICS, &mut gm, 0, None, &mat);
        (r != GDI_ERROR as u32).then_some(gm)
    };
    let (digit, dash) = (glyph('0'), glyph('-'));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut tm);
    let prefix: Vec<u16> = "- ".encode_utf16().collect();
    let mut size = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &prefix, &mut size);
    SelectObject(hdc, old);
    let (Some(digit), Some(dash)) = (digit, dash) else {
        draw_text(hdc, font, s, rc, color, flags);
        return;
    };

    let baseline = rc.top + (rc.bottom - rc.top - tm.tmHeight) / 2 + tm.tmAscent;
    let center = baseline as f64 - digit.gmptGlyphOrigin.y as f64 + digit.gmBlackBoxY as f64 / 2.0;
    let thick = ((tm.tmHeight - tm.tmInternalLeading + 7) / 14).max(1);
    let top = (center - thick as f64 / 2.0).round() as i32;
    let x0 = rc.left + dash.gmptGlyphOrigin.x;
    let x1 = (x0 + dash.gmBlackBoxX as i32).min(rc.right);
    for y in top..top + thick {
        for x in x0..x1 {
            SetPixel(hdc, x, y, color);
        }
    }
    draw_text(hdc, font, num, &rect(rc.left + size.cx, rc.top, rc.right, rc.bottom), color, flags);
}

unsafe fn paint_buffered(hwnd: HWND, f: impl FnOnce(HDC, RECT)) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w > 0 && h > 0 {
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        f(mem, rc);
        let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

// --- 레이아웃

fn top_h(dpi: u32) -> i32 {
    sc(30, dpi)
}
/// 컨트롤 바 카드와 영상 가장자리 사이의 여백, 카드 모서리 둥글기 반지름 (cd = cdpi 적용된 값)
fn ctl_margin(cd: u32) -> i32 {
    sc(14, cd)
}
/// 메인 창(윈도우 11 의 둥근 창)과 같은 모서리 반지름: 96dpi 에서 8px, DPI 에 따라 커진다
fn win_radius(dpi: u32) -> i32 {
    sc(8, dpi)
}
/// 컨트롤 바 카드 모서리 반지름
fn ctl_radius(cd: u32) -> i32 {
    let dpi = ((cd as i64 * 10000) / ctl_pct()).max(1) as u32;
    win_radius(dpi)
}
fn edge_px(dpi: u32) -> i32 {
    sc(6, dpi).max(4)
}

/// 시크바 오른쪽 "현재 / 전체" 시간 글자 영역 너비
fn time_w(w: i32, dpi: u32) -> i32 {
    if w < sc(560, dpi) {
        sc(132, dpi)
    } else {
        sc(150, dpi)
    }
}

fn time_rect_basic(w: i32, dpi: u32) -> RECT {
    let pad = sc(20, dpi);
    rect(w - pad - time_w(w, dpi), sc(2, dpi), w - pad, sc(26, dpi))
}

fn seek_track_basic(w: i32, dpi: u32) -> (i32, i32, i32) {
    let pad = sc(20, dpi);
    let x1 = (w - pad - time_w(w, dpi) - sc(14, dpi)).max(pad + sc(40, dpi));
    (pad, x1, sc(14, dpi))
}

fn ctl_items_basic(w: i32, dpi: u32) -> Vec<(Item, RECT)> {
    let s = |v: i32| sc(v, dpi);
    let pad = s(20);
    let mut v: Vec<(Item, RECT)> = Vec::new();
    let (tx0, tx1, _) = seek_track(w, dpi);
    v.push((Item::Seek, rect(tx0 - s(6), 0, tx1 + s(6), s(28))));

    let cy = s(62);
    let ib = s(30);
    let ih = s(20);
    let pbw = s(46);
    let pbh = s(24);
    let gap = s(8);
    let bx = |x: i32, wd: i32| rect(x, cy - ih, x + wd, cy + ih);

    let center: [(Item, i32); 5] = [(Item::Prev, ib), (Item::Rewind, ib), (Item::Play, pbw), (Item::Forward, ib), (Item::Next, ib)];
    let total: i32 = center.iter().map(|(_, wd)| *wd).sum::<i32>() + gap * (center.len() as i32 - 1);
    let cl = (w - total) / 2;
    let cr = cl + total;
    let mut x = cl;
    for (it, wd) in &center {
        if *it == Item::Play {
            v.push((*it, rect(x, cy - pbh, x + *wd, cy + pbh)));
        } else {
            v.push((*it, bx(x, *wd)));
        }
        x += *wd + gap;
    }

    let mut x = pad;
    let left: [(Item, i32); 5] = [
        (Item::Mute, ib),
        (Item::Vol, s(79)),
        (Item::Cc, ib),
        (Item::OpenIco, ib),
        (Item::Stop, ib),
    ];
    for (it, wd) in left {
        if x + wd > cl - s(12) {
            break;
        }
        if it == Item::Vol {
            v.push((it, rect(x, cy - s(14), x + wd, cy + s(14))));
            x += wd + s(12);
        } else {
            v.push((it, bx(x, wd)));
            x += wd + if it == Item::Mute { 0 } else { gap };
        }
    }

    let mut x = w - pad;
    let mut right: Vec<(Item, i32)> = vec![(Item::List, ib)];
    right.push((Item::Settings, ib));
    right.push((Item::Skin, ib));
    right.push((Item::Aspect, ib));
    right.push((Item::Speed, pbw)); // 화면 비율 왼쪽
    if vs_active() {
        right.push((Item::SizeReset, pbw));
    }
    for (it, wd) in right {
        if x - wd < cr + s(12) {
            break;
        }
        v.push((it, bx(x - wd, wd)));
        x -= wd + gap;
    }
    v
}

/// 왼쪽 묶음의 버튼(음소거 ~ 정지)이 모두 보이는 컨트롤 바의 최소 폭(픽셀)
fn ctl_min_w_basic(dpi: u32) -> i32 {
    let cd = cdpi(dpi);
    [1, 3]
        .into_iter()
        .map(|ss: i32| {
            let d = cd * ss as u32;
            let v = ctl_items(sc(2000, d), d);
            let find = |item: Item| v.iter().find(|(i, _)| *i == item).map(|(_, r)| *r);
            let (Some(stop), Some(prev), Some(next)) = (find(Item::Stop), find(Item::Prev), find(Item::Next)) else {
                return 0;
            };
            let need = next.right - prev.left + 2 * (stop.right + sc(12, d));
            (need + ss - 1) / ss
        })
        .max()
        .unwrap_or(0)
}

fn hit_ctl(x: i32, y: i32, w: i32, dpi: u32) -> Item {
    let dpi = cdpi(dpi);
    for (it, r) in ctl_items(w, dpi) {
        if in_rect(&r, x, y) {
            return it;
        }
    }
    Item::None
}

fn ctl_rect_of(item: Item, w: i32, dpi: u32) -> Option<RECT> {
    ctl_items(w, dpi).into_iter().find(|(i, _)| *i == item).map(|(_, r)| r)
}

fn seek_frac(x: i32, w: i32, dpi: u32) -> f64 {
    let dpi = cdpi(dpi);
    let (x0, x1, _) = seek_track(w, dpi);
    (((x - x0) as f64) / ((x1 - x0).max(1) as f64)).clamp(0.0, 1.0)
}

fn vol_from_x(x: i32, w: i32, dpi: u32) -> f64 {
    let dpi = cdpi(dpi);
    if let Some(r) = ctl_rect_of(Item::Vol, w, dpi) {
        let x0 = r.left + skin::vol_inset_left(dpi);
        let x1 = r.right - skin::vol_inset(dpi);
        return ((((x - x0) as f64) / ((x1 - x0).max(1) as f64)).clamp(0.0, 1.0)) * vol_max();
    }
    get().vol
}

fn top_items(w: i32, dpi: u32) -> Vec<(Item, RECT)> {
    let bw = sc(46, dpi);
    let h = top_h(dpi);
    vec![
        (Item::Close, rect(w - bw, 0, w, h)),
        (Item::Max, rect(w - 2 * bw, 0, w - bw, h)),
        (Item::Min, rect(w - 3 * bw, 0, w - 2 * bw, h)),
        (Item::Full, rect(w - 4 * bw, 0, w - 3 * bw, h)),
    ]
}

fn hit_top(x: i32, y: i32, w: i32, dpi: u32) -> Item {
    for (it, r) in top_items(w, dpi) {
        if in_rect(&r, x, y) {
            return it;
        }
    }
    Item::Drag
}

/// 1=왼 2=오 3=위 4=왼위 5=오위 6=아래 7=왼아래 8=오아래
fn edge_dir(x: i32, y: i32, w: i32, h: i32, e: i32) -> u32 {
    let (l, r, t, b) = (x < e, x >= w - e, y < e, y >= h - e);
    match (l, r, t, b) {
        (true, _, true, _) => 4,
        (_, true, true, _) => 5,
        (true, _, _, true) => 7,
        (_, true, _, true) => 8,
        (true, _, _, _) => 1,
        (_, true, _, _) => 2,
        (_, _, true, _) => 3,
        (_, _, _, true) => 6,
        _ => 0,
    }
}

/// 영상 영역(입력 받이)의 왼쪽/오른쪽 가장자리 크기 조절: 1=왼 2=오
#[allow(dead_code)]
fn side_dir(x: i32, w: i32, e: i32) -> u32 {
    if x < e {
        1
    } else if x >= w - e {
        2
    } else {
        0
    }
}

/// 컨트롤 바 창은 이제 창 맨 아래 전체 폭을 덮으므로, 아래쪽 가장자리와 아래 모서리, 좌우 가장자리의 크기 조절을 여기서 직접 처리한다
fn ctl_edge_dir(x: i32, y: i32, w: i32, h: i32, e: i32) -> u32 {
    let (l, r, b) = (x < e, x >= w - e, y >= h - e);
    match (l, r, b) {
        (true, _, true) => 7,
        (_, true, true) => 8,
        (_, _, true) => 6,
        (true, _, _) => 1,
        (_, true, _) => 2,
        _ => 0,
    }
}

unsafe fn set_edge_cursor(dir: u32) {
    let id = match dir {
        1 | 2 => IDC_SIZEWE,
        3 | 6 => IDC_SIZENS,
        4 | 8 => IDC_SIZENWSE,
        5 | 7 => IDC_SIZENESW,
        _ => IDC_ARROW,
    };
    SetCursor(LoadCursorW(None, id).unwrap_or_default());
}

/// 기본 디자인의 컨트롤 바 위치(화면 좌표)
fn ctl_bar_rect_basic(video: RECT, cd: u32) -> RECT {
    let m = ctl_margin(cd);
    let bw = (video.right - video.left - 2 * m).max(sc(100, cd));
    let bh = sc(96, cd);
    let bx = video.left + m;
    let by = video.bottom - m - bh;
    rect(bx, by, bx + bw, by + bh)
}

/// "타이틀 바·컨트롤 바 고정"이 지금 적용되는가(전체 화면에서는 적용하지 않는다)
fn bars_fixed() -> bool {
    cfg().pic[Q_WIN_FIX] != 0 && !get().fullscreen
}

/// 바를 고정할 때 영상이 나올 영역: 타이틀 바 아래부터, 컨트롤 바 위쪽까지
fn fixed_video_rect(client: RECT, dpi: u32) -> RECT {
    let ctl = ctl_bar_rect(client, cdpi(dpi));
    let top = client.top + top_h(dpi);
    let bottom = ctl.top - (client.bottom - ctl.bottom);
    rect(client.left, top, client.right, bottom.max(top + 1))
}

/// 고정한 바들이 창에서 차지하는 높이(영상 크기에 맞춰 창 크기를 정할 때 더한다)
fn fixed_bars_h(dpi: u32) -> i32 {
    let c = rect(0, 0, 1000, 1000);
    let v = fixed_video_rect(c, dpi);
    (c.bottom - c.top) - (v.bottom - v.top)
}

unsafe fn compute_layout(main: HWND) -> Lay {
    let mut rc = RECT::default();
    let _ = GetClientRect(main, &mut rc);
    let mut pt = POINT { x: 0, y: 0 };
    let _ = ClientToScreen(main, &mut pt);
    let dpi = GetDpiForWindow(main).max(96);
    let cw = rc.right - rc.left;
    let ch = rc.bottom - rc.top;
    let client = rect(pt.x, pt.y, pt.x + cw, pt.y + ch);
    let fs = get().fullscreen;
    let th = top_h(dpi);
    let top = rect(pt.x, pt.y, pt.x + cw, pt.y + th);
    let cd = cdpi(dpi);
    let video = if bars_fixed() { fixed_video_rect(client, dpi) } else { client };
    let m = ctl_margin(cd);
    let ctl = ctl_bar_rect(client, cd);
    let mut list = rect(0, 0, 0, 0);
    let mut list_ext = false;
    if get().list_open {
        let lw0 = list_w(dpi);
        let gap = sc(2, dpi);
        let mut wr = RECT::default();
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mode = cfg().pic[Q_LIST_POS];
        let room = mode != 2
            && !fs
            && !IsZoomed(main).as_bool()
            && GetWindowRect(main, &mut wr).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
            && if mode == 1 {
                (wr.right - wr.left) + gap + lw0 <= mi.rcWork.right - mi.rcWork.left
            } else {
                wr.right + gap + lw0 <= mi.rcWork.right
            };
        // 윈도우 11 의 창은 눈에 보이는 가장자리 바깥에 보이지 않는 크기 조절 테두리(약 8px)가 있어서 GetWindowRect 의 오른쪽 끝을 기준으로 하면 간격이 그만큼 더 벌어져 보인다
        let mut vis = RECT::default();
        let vis_ok = DwmGetWindowAttribute(main, DWMWA_EXTENDED_FRAME_BOUNDS, &mut vis as *mut RECT as *mut std::ffi::c_void, std::mem::size_of::<RECT>() as u32).is_ok()
            && vis.right > vis.left
            && vis.right <= wr.right;
        let edge = if vis_ok { vis.right } else { wr.right };
        if room {
            list = rect(edge + gap, pt.y, edge + gap + lw0, pt.y + ch);
            list_ext = true;
        } else {
            let vw = client.right - client.left - 2 * m;
            let lw = lw0.min(vw);
            let (lt, lb) = (top.bottom + m, ctl.top - m);
            if lw >= sc(180, dpi) && lb - lt >= sc(160, dpi) {
                list = rect(client.right - m - lw, lt, client.right - m, lb);
            }
        }
    }
    Lay { client, top, ctl, video, list, list_ext }
}

unsafe fn begin_window_drag(main: HWND) {
    if GetForegroundWindow() != main {
        let _ = SetForegroundWindow(main);
    }
    SendMessageW(main, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
}

unsafe fn fix_zorder() {
    let s = get();
    // SWP_NOOWNERZORDER: 소유 창(메인 창)까지 따라 올라와 설정창 같은 다른 창을 덮지 않게, 겹침 창끼리의 순서만 바꾼다
    let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    let _ = SetWindowPos(s.ctl, s.top, 0, 0, 0, 0, f);
    let mut above = s.ctl;
    if !s.list.0.is_null() && IsWindowVisible(s.list).as_bool() {
        let _ = SetWindowPos(s.list, above, 0, 0, 0, 0, f);
        above = s.list;
    }
    let _ = SetWindowPos(s.shield, above, 0, 0, 0, 0, f);
}

unsafe fn place_bar(h: HWND, r: &RECT, with_size: bool) {
    let (x, y) = (r.left, r.top);
    if with_size {
        let _ = SetWindowPos(h, None, x, y, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOZORDER);
    } else {
        let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
    }
}

unsafe fn apply_layout(force: bool) {
    let s0 = get();
    if s0.main.0.is_null() || s0.shield.0.is_null() || IsIconic(s0.main).as_bool() {
        return;
    }
    update_frame_color(s0.main);
    let s = get();
    let lay = compute_layout(s.main);
    let dpi = GetDpiForWindow(s.main).max(96);
    let same = rect_eq(&lay.client, &s.lay.client)
        && rect_eq(&lay.top, &s.lay.top)
        && rect_eq(&lay.ctl, &s.lay.ctl)
        && rect_eq(&lay.video, &s.lay.video)
        && rect_eq(&lay.list, &s.lay.list)
        && dpi == s.dpi;
    if same && !force {
        return;
    }
    let wh = |r: &RECT| (r.right - r.left, r.bottom - r.top);
    let size_same = wh(&lay.client) == wh(&s.lay.client)
        && wh(&lay.top) == wh(&s.lay.top)
        && wh(&lay.ctl) == wh(&s.lay.ctl)
        && wh(&lay.video) == wh(&s.lay.video)
        && wh(&lay.list) == wh(&s.lay.list)
        && dpi == s.dpi;
    if size_same && !force {
        st(|x| x.lay = lay);
        let f = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE;
        let _ = SetWindowPos(s.shield, None, lay.video.left, lay.video.top, 0, 0, f);
        place_bar(s.top, &lay.top, false);
        place_bar(s.ctl, &lay.ctl, false);
        if !s.list.0.is_null() && IsWindowVisible(s.list).as_bool() {
            place_bar(s.list, &lay.list, false);
        }
        return;
    }
    st(|x| {
        x.lay = lay;
        x.dpi = dpi;
    });
    place_video(s.main, &lay);
    let f = SWP_NOACTIVATE | SWP_NOZORDER;
    let c = lay.video;
    let _ = SetWindowPos(s.shield, None, c.left, c.top, c.right - c.left, c.bottom - c.top, f);
    place_bar(s.top, &lay.top, true);
    place_bar(s.ctl, &lay.ctl, true);
    if !s.list.0.is_null() {
        let show = s.list_open && lay.list.right > lay.list.left && LIST_ALPHA.with(|c| c.get()) > 0;
        if show {
            place_bar(s.list, &lay.list, true);
            // 둥근 모서리는 창 영역으로 자르지 않고 화소별 알파로 안티앨리어싱해서 그린다
            SetWindowRgn(s.list, HRGN::default(), false);
            LIST_ON_VIDEO.with(|c| c.set(!lay.list_ext));
            if !IsWindowVisible(s.list).as_bool() {
                let _ = ShowWindow(s.list, SW_SHOWNOACTIVATE);
            }
            // 전체 화면으로 바뀌면서 입력 받이(shield) 같은 다른 오버레이 뒤로 가려지지 않게, 레이아웃을 바꿀 때마다 순서를 다시 맞춘다
            fix_zorder();
            list_present(s.list);
        } else if IsWindowVisible(s.list).as_bool() {
            let _ = ShowWindow(s.list, SW_HIDE);
        }
    }
    {
        // 컨트롤 바 카드: 둥근 모서리는 창 영역으로 자르지 않고 화소별 알파로 안티앨리어싱해서 그린다(ctl_present)
        SetWindowRgn(s.ctl, HRGN::default(), true);
    }
    let _ = InvalidateRect(s.ctl, None, false);
    let _ = InvalidateRect(s.top, None, false);
    if force {
        fix_zorder();
    }
}

// --- 그리기

/// 글자 폭(픽셀)
unsafe fn text_w(hdc: HDC, font: HFONT, s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let a: Vec<u16> = s.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &a, &mut sz);
    SelectObject(hdc, old);
    sz.cx
}

unsafe fn paint_top(hdc: HDC, rc: RECT, s: &St) {
    let dpi = s.dpi;
    let w = rc.right - rc.left;
    let th = bar_theme(s.dark);
    let boxed = boxed_skin();
    fill_rect(hdc, &rc, pbg(if boxed { th.bg } else { rgb(16, 16, 16) }));
    let lh = sc(1, dpi).max(1);
    fill_rect(hdc, &rect(rc.left, rc.bottom - lh, rc.right, rc.bottom), rgb(0, 0, 0));
    if boxed {
        fill_rect(hdc, &rect(rc.left, rc.bottom - 2 * lh, rc.right, rc.bottom - lh), GROOVE_LIGHT);
    }

    let bw = sc(46, dpi);
    let font = mkfont(sc(12, dpi), 400);
    let f_mark = mkfont(sc(13, dpi), 700);
    let f_mark_ko = mkfont(sc(12, dpi), 700);
    let f_badge = mkfont(sc(11, dpi), 400);
    let fl = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;

    let x_name = sc(14, dpi);
    let w_md = text_w(hdc, f_mark, "MD");
    let w_name = text_w(hdc, f_mark_ko, " 플레이어");
    draw_text(hdc, f_mark, "MD", &rect(x_name, 0, x_name + w_md + 2, rc.bottom), rgb(232, 163, 61), DT_LEFT | fl);
    let dy = baseline_y(hdc, f_mark, rc.bottom) - baseline_y(hdc, f_mark_ko, rc.bottom);
    draw_text(hdc, f_mark_ko, " 플레이어", &rect(x_name + w_md, dy, x_name + w_md + w_name + 2, rc.bottom + dy), th.text, DT_LEFT | fl);
    let left_end = x_name + w_md + w_name;

    let mut title = TITLE.with(|t| t.borrow().clone());
    if title == "MD_Player" {
        title.clear();
    }
    // 자막 생성 진행 상황은 긴 파일 이름에 밀려 잘리지 않도록 따로 자리를 잡는다
    let mut gen = subgen::title_suffix() + &translate::title_suffix();
    let mut title = title.trim().to_string();
    if title.is_empty() {
        gen = gen.trim_start_matches([' ', '·']).to_string();
        title = std::mem::take(&mut gen);
    }
    let badge = VINFO.with(|c| c.borrow().clone());
    let gap = sc(10, dpi);
    let avail_l = left_end + sc(18, dpi);
    let avail_r = w - 4 * bw - sc(12, dpi);
    let region = (avail_r - avail_l).max(0);
    let pad_b = sc(9, dpi);
    let mut badge_w = if badge.is_empty() { 0 } else { text_w(hdc, f_badge, &badge) + pad_b * 2 };
    let gen_w = if gen.is_empty() { 0 } else { text_w(hdc, font, &gen) };
    if !badge.is_empty() && !title.is_empty() && badge_w + gap + gen_w + sc(60, dpi) > region {
        badge_w = 0; // 자리가 모자라면 배지를 먼저 뺀다
    }
    let name_full = text_w(hdc, font, &title);
    let title_full = name_full + gen_w;
    let title_max = (region - if badge_w > 0 && !title.is_empty() { badge_w + gap } else { badge_w }).max(0);
    let title_w = title_full.min(title_max);
    let total = title_w + if badge_w > 0 && title_w > 0 { gap } else { 0 } + badge_w;
    let start = ((w - total) / 2).clamp(avail_l, (avail_r - total).max(avail_l));
    if title_w > 0 {
        let name_w = (title_w - gen_w).clamp(0, name_full);
        if name_w > 0 {
            draw_text(hdc, font, &title, &rect(start, 0, start + name_w, rc.bottom), th.text,
                DT_LEFT | fl | DT_END_ELLIPSIS);
        }
        if gen_w > 0 {
            draw_text(hdc, font, &gen, &rect(start + name_w, 0, start + title_w, rc.bottom), th.text,
                DT_LEFT | fl | DT_END_ELLIPSIS);
        }
    }
    if badge_w > 0 {
        let bx0 = start + if title_w > 0 { title_w + gap } else { 0 };
        let bh = sc(18, dpi);
        let by0 = (rc.bottom - bh) / 2;
        fill_round(hdc, bx0, by0, bx0 + badge_w, by0 + bh, bh / 2, if boxed { rgb(64, 64, 64) } else { rgb(52, 52, 52) });
        draw_text(hdc, f_badge, &badge, &rect(bx0, by0, bx0 + badge_w, by0 + bh), th.sub, DT_CENTER | fl);
    }
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteObject(HGDIOBJ(f_mark.0));
    let _ = DeleteObject(HGDIOBJ(f_mark_ko.0));
    let _ = DeleteObject(HGDIOBJ(f_badge.0));

    let pw = sc(1, dpi).max(1);
    let u = sc(5, dpi);
    for (item, r) in top_items(w, dpi) {
        let hot = s.hover_top == item;
        let mut col = th.text;
        if hot {
            if item == Item::Close {
                fill_rect(hdc, &r, rgb(196, 43, 28));
                col = rgb(255, 255, 255);
            } else {
                fill_rect(hdc, &r, if s.pressed == item { th.press } else { th.hover });
            }
        }
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        match item {
            Item::Min => polyline(hdc, &[(cx - u, cy), (cx + u + 1, cy)], pw, col),
            Item::Full => {
                // 전체 화면: 타이틀 바의 전체 화면 버튼과 같은 디자인
                let t = pw;
                let arm = sc(3, dpi).max(1);
                let c = if s.fullscreen { sc(2, dpi) } else { u };
                let dd = if s.fullscreen { -1 } else { 1 }; // 팔이 뻗는 방향(보통: 안쪽, 해제: 바깥쪽)
                let n = arm + t;
                for sx in [-1, 1] {
                    for sy in [-1, 1] {
                        let (ox, oy) = (cx + sx * c - t / 2, cy + sy * c - t / 2);
                        let (dx, dy) = (-sx * dd, -sy * dd);
                        let (hl, hr) = if dx > 0 { (ox, ox + n) } else { (ox + t - n, ox + t) };
                        fill_rect(hdc, &rect(hl, oy, hr, oy + t), col);
                        let (vt, vb) = if dy > 0 { (oy, oy + n) } else { (oy + t - n, oy + t) };
                        fill_rect(hdc, &rect(ox, vt, ox + t, vb), col);
                    }
                }
            }
            Item::Max => {
                if IsZoomed(s.main).as_bool() {
                    let o = sc(2, dpi);
                    polyline(hdc, &[(cx - u + o, cy - u), (cx + u, cy - u), (cx + u, cy + u - o)], pw, col);
                    polyline(hdc, &[(cx - u, cy - u + o), (cx + u - o, cy - u + o), (cx + u - o, cy + u),
                        (cx - u, cy + u), (cx - u, cy - u + o)], pw, col);
                } else {
                    polyline(hdc, &[(cx - u, cy - u), (cx + u, cy - u), (cx + u, cy + u), (cx - u, cy + u),
                        (cx - u, cy - u)], pw, col);
                }
            }
            Item::Close => {
                polyline(hdc, &[(cx - u, cy - u), (cx + u + 1, cy + u + 1)], pw, col);
                polyline(hdc, &[(cx - u, cy + u), (cx + u + 1, cy - u - 1)], pw, col);
            }
            _ => {}
        }
    }
}

// --- 컨트롤 바 창: 화소별 알파(UpdateLayeredWindow)로 올려 둥근 모서리를 안티앨리어싱한다

/// 화소별 알파 창(컨트롤 바·재생 목록·전체 화면 제목 줄)이 쓰는 그림 버퍼
struct LayerDib {
    bmp: HBITMAP,
    mem: HDC,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    /// 마지막으로 그린 그림(원래 바탕색, 0x00RRGGBB)
    c1: Vec<u32>,
    /// 바탕색만 밝게 바꿔 그린 그림(불투명도가 100% 미만일 때만 쓴다)
    c2: Vec<u32>,
    has2: bool,
    /// 마지막으로 합성할 때의 불투명도(바뀌면 다시 합성한다)
    k: f32,
}

thread_local! {
    /// 컨트롤 바 창 전체의 투명도(0~255): 나타나고 사라질 때의 페이드 값이다
    static CTL_ALPHA: Cell<u8> = const { Cell::new(0) };
    static CTL_DIB: RefCell<Option<LayerDib>> = const { RefCell::new(None) };
    /// 타이틀 바 창의 페이드 값(0~255)
    static TOP_ALPHA: Cell<u8> = const { Cell::new(0) };
    static TOP_DIB: RefCell<Option<LayerDib>> = const { RefCell::new(None) };
}

/// 화소별 알파 창 하나를 그려서 화면에 올린다
unsafe fn layer_present(
    slot: &'static std::thread::LocalKey<RefCell<Option<LayerDib>>>,
    hwnd: HWND,
    redraw: bool,
    k: f32,
    alpha: u8,
    paint: &dyn Fn(HDC, RECT),
    compose: &dyn Fn(&mut [u32], &[u32], Option<&[u32]>, f32, i32, i32),
) {
    if hwnd.0.is_null() {
        return;
    }
    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr).is_err() {
        return;
    }
    let (w, h) = (wr.right - wr.left, wr.bottom - wr.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let screen = GetDC(None);
    let need_new = slot.with(|c| c.borrow().as_ref().map_or(true, |d| d.w != w || d.h != h));
    if need_new {
        slot.with(|c| {
            if let Some(d) = c.borrow_mut().take() {
                SelectObject(d.mem, d.old);
                let _ = DeleteObject(HGDIOBJ(d.bmp.0));
                let _ = DeleteDC(d.mem);
            }
        });
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        match CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bmp) if !bits.is_null() => {
                let mem = CreateCompatibleDC(screen);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                slot.with(|c| {
                    *c.borrow_mut() = Some(LayerDib {
                        bmp,
                        mem,
                        old,
                        bits: bits as *mut u32,
                        w,
                        h,
                        c1: Vec::new(),
                        c2: Vec::new(),
                        has2: false,
                        k: -1.0,
                    });
                });
            }
            Ok(bmp) => {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                ReleaseDC(None, screen);
                return;
            }
            Err(_) => {
                ReleaseDC(None, screen);
                return;
            }
        }
    }
    let n = (w as usize) * (h as usize);
    let mem = slot.with(|c| c.borrow().as_ref().unwrap().mem);
    let rc = rect(0, 0, w, h);
    let need2 = k < 0.999;
    let had2 = slot.with(|c| c.borrow().as_ref().unwrap().has2);
    let mut dirty = false;
    if redraw || need_new {
        paint(mem, rc);
        let _ = GdiFlush();
        slot.with(|c| {
            let mut b = c.borrow_mut();
            let d = b.as_mut().unwrap();
            let px = std::slice::from_raw_parts(d.bits as *const u32, n);
            d.c1.clear();
            d.c1.extend(px.iter().map(|p| p & 0x00FF_FFFF));
            d.has2 = false;
        });
        dirty = true;
    }
    if need2 && (dirty || !had2) {
        PROBING.with(|f| f.set(true));
        paint(mem, rc);
        PROBING.with(|f| f.set(false));
        let _ = GdiFlush();
        slot.with(|c| {
            let mut b = c.borrow_mut();
            let d = b.as_mut().unwrap();
            let px = std::slice::from_raw_parts(d.bits as *const u32, n);
            d.c2.clear();
            d.c2.extend(px.iter().map(|p| p & 0x00FF_FFFF));
            d.has2 = true;
        });
        dirty = true;
    }
    slot.with(|c| {
        let mut b = c.borrow_mut();
        let d = b.as_mut().unwrap();
        if dirty || (d.k - k).abs() > 0.0005 {
            d.k = k;
            let dst = std::slice::from_raw_parts_mut(d.bits, n);
            let c2 = if need2 && d.has2 { Some(&d.c2[..]) } else { None };
            compose(dst, &d.c1, c2, k, w, h);
        }
    });
    let size = windows::Win32::Foundation::SIZE { cx: w, cy: h };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = UpdateLayeredWindow(hwnd, screen, None, Some(&size as *const _), mem, Some(&pt_src as *const POINT), COLORREF(0), Some(&blend as *const BLENDFUNCTION), ULW_ALPHA);
    ReleaseDC(None, screen);
}

/// 그려 둔 컨트롤 바 그림에서 바탕만 불투명도 k 로 투명하게 만들고, 둥근 모서리와 테두리를 직접 계산해서(안티앨리어싱)
fn ctl_compose(dst: &mut [u32], c1: &[u32], c2: Option<&[u32]>, k: f32, w: i32, h: i32, r: i32) {
    let n = (w as usize) * (h as usize);
    if dst.len() < n || c1.len() < n {
        return;
    }
    let c2 = c2.filter(|c| c.len() >= n);
    let k = if c2.is_some() { k } else { 1.0 };
    let bgc = bar_theme(true).bg.0;
    let bg = [(bgc & 0xFF) as f32, ((bgc >> 8) & 0xFF) as f32, ((bgc >> 16) & 0xFF) as f32];
    let edge = [78f32, 82.0, 90.0];
    for i in 0..n {
        let p = px_f(c1[i]);
        let loss = match c2 {
            Some(c2) => bg_frac(c1[i], c2[i]) * (1.0 - k),
            None => 0.0,
        };
        dst[i] = pack_pre([p[0] - bg[0] * loss, p[1] - bg[1] * loss, p[2] - bg[2] * loss], 1.0 - loss);
    }
    let r = r.min(w / 2).min(h / 2);
    if r <= 0 {
        return;
    }
    let rf = r as f32;
    let ri = (rf - 1.0).max(0.0);
    for cy in 0..r {
        for cx in 0..r {
            let dx = rf - (cx as f32 + 0.5);
            let dy = rf - (cy as f32 + 0.5);
            let d = (dx * dx + dy * dy).sqrt();
            let co = (rf - d + 0.5).clamp(0.0, 1.0);
            let ci = (ri - d + 0.5).clamp(0.0, 1.0);
            if ci >= 1.0 {
                continue;
            }
            let a_in = (1.0 - ci) + ci * k;
            let c_in = [
                edge[0] * (1.0 - ci) + bg[0] * ci * k,
                edge[1] * (1.0 - ci) + bg[1] * ci * k,
                edge[2] * (1.0 - ci) + bg[2] * ci * k,
            ];
            for (x, y) in [(cx, cy), (w - 1 - cx, cy), (cx, h - 1 - cy), (w - 1 - cx, h - 1 - cy)] {
                let i = (y * w + x) as usize;
                dst[i] = pack_pre([c_in[0] * co, c_in[1] * co, c_in[2] * co], a_in * co);
            }
        }
    }
}

/// 컨트롤 바 창을 화소별 알파로 화면에 올린다
unsafe fn ctl_present(hwnd: HWND, redraw: bool) {
    let s = get();
    let r = ctl_radius(cdpi(s.dpi));
    let alpha = CTL_ALPHA.with(|c| c.get());
    layer_present(
        &CTL_DIB,
        hwnd,
        redraw,
        card_k(),
        alpha,
        &|hdc, rc| paint_ctl(hdc, rc, &s),
        &|dst, c1, c2, k, w, h| match skin::current() {
            skin::Skin::Basic => ctl_compose(dst, c1, c2, k, w, h, r),
            skin::Skin::Slim | skin::Skin::Button => {
                ctl_compose(dst, c1, c2, k, w, h, 0);
                // 창 모드에서는 둥근 창의 아래 모서리를 벗어나지 않게 깎는다
                if caption_style() && !s.fullscreen && !IsZoomed(s.main).as_bool() {
                    bar_slim::round_bottom_corners(dst, w, h, sc(7, s.dpi));
                }
            }
        },
    );
}

/// 컨트롤 바 창 전체의 투명도(페이드, 0~255)를 바꾼다
unsafe fn ctl_set_alpha(hwnd: HWND, a: u8) {
    CTL_ALPHA.with(|c| c.set(a));
    ctl_present(hwnd, false);
}

/// 전체 화면 제목 줄의 그림에서 바탕만 불투명도 k 로 투명하게 만들어 premultiplied 알파로 dst 에 쓴다
fn round_top_corners(dst: &mut [u32], w: i32, h: i32, r: i32) {
    if dst.len() < (w.max(0) as usize) * (h.max(0) as usize) {
        return;
    }
    for y in 0..r.min(h) {
        for x in 0..r.min(w / 2) {
            let (dx, dy) = (r as f32 - x as f32 - 0.5, r as f32 - y as f32 - 0.5);
            let cov = (r as f32 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            if cov < 1.0 {
                for px in [x, w - 1 - x] {
                    let i = (y * w + px) as usize;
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

fn top_compose(dst: &mut [u32], c1: &[u32], c2: Option<&[u32]>, k: f32, w: i32, h: i32) {
    let n = (w as usize) * (h as usize);
    if dst.len() < n || c1.len() < n {
        return;
    }
    let c2 = c2.filter(|c| c.len() >= n);
    let k = if c2.is_some() { k } else { 1.0 };
    let bg = if boxed_skin() { [32f32, 32.0, 32.0] } else { [27f32, 27.0, 27.0] };
    for i in 0..n {
        let p = px_f(c1[i]);
        let loss = match c2 {
            Some(c2) => bg_frac(c1[i], c2[i]) * (1.0 - k),
            None => 0.0,
        };
        dst[i] = pack_pre([p[0] - bg[0] * loss, p[1] - bg[1] * loss, p[2] - bg[2] * loss], 1.0 - loss);
    }
}

/// 타이틀 바 창을 화소별 알파로 화면에 올린다
unsafe fn top_present(hwnd: HWND, redraw: bool) {
    let s = get();
    let alpha = TOP_ALPHA.with(|c| c.get());
    layer_present(
        &TOP_DIB,
        hwnd,
        redraw,
        card_k(),
        alpha,
        &|hdc, rc| paint_top(hdc, rc, &s),
        &|dst, c1, c2, k, w, h| {
            top_compose(dst, c1, c2, k, w, h);
            if caption_style() && !s.fullscreen && !IsZoomed(s.main).as_bool() {
                round_top_corners(dst, w, h, sc(7, s.dpi));
            }
        },
    );
}

/// 전체 화면 제목 줄 창 전체의 투명도(페이드, 0~255)를 바꾼다
unsafe fn top_set_alpha(hwnd: HWND, a: u8) {
    TOP_ALPHA.with(|c| c.set(a));
    top_present(hwnd, false);
}

// 컨트롤 바: 도형은 3배 크기로 그린 뒤 부드럽게 줄여서(안티앨리어싱) 가장자리가 매끄럽게 보이게 하고, 글자는 원래 크기로 그 위에 그려서 또렷하게 유지한다
unsafe fn blend_alpha(hdc: HDC, alpha: &[u8], x: i32, y: i32, w: i32, h: i32, col: COLORREF) {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        return;
    };
    if !bits.is_null() {
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
        let (cr, cg, cb) = ((col.0 & 0xFF) as u32, ((col.0 >> 8) & 0xFF) as u32, ((col.0 >> 16) & 0xFF) as u32);
        for (i, px) in buf.iter_mut().enumerate() {
            let a = alpha[i] as u32;
            *px = (a << 24) | ((cr * a / 255) << 16) | ((cg * a / 255) << 8) | (cb * a / 255);
        }
        let mem = CreateCompatibleDC(hdc);
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = AlphaBlend(hdc, x, y, w, h, mem, 0, 0, w, h, bf);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
    }
    let _ = DeleteObject(HGDIOBJ(bmp.0));
}

/// 화소 중심 (x, y) 가 둥근 사각형(왼쪽 l, 위 top, 폭 rw, 높이 rh, 모서리 rad)에 덮이는 비율
fn round_cover(x: f32, y: f32, l: i32, top: i32, rw: i32, rh: i32, rad: f32) -> f32 {
    let (hw, hh) = (rw as f32 / 2.0, rh as f32 / 2.0);
    let rad = rad.max(0.0).min(hw).min(hh);
    let qx = (x - (l as f32 + hw)).abs() - (hw - rad);
    let qy = (y - (top as f32 + hh)).abs() - (hh - rad);
    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
    (0.5 - d).clamp(0.0, 1.0)
}

/// 둥근 테두리 아이콘(디자인 전환, 화면 비율)이 함께 쓰는 틀
unsafe fn draw_frame_icon(hdc: HDC, btn: RECT, wide: i32, side: i32, col: COLORREF, inner: impl Fn(f32, f32, i32, i32, i32) -> f32) {
    if SKIP_SHAPES.with(|f| f.get()) || side < 8 {
        return;
    }
    let px = |v: f32| v.round() as i32;
    let base = px(side as f32 * 0.9);
    let mut w = px(wide as f32 * 0.8);
    let bw = btn.right - btn.left;
    w += (bw - w) & 1;
    let h = px(base as f32 * 130.0 / 144.0);
    let t = px(base as f32 * 0.1).max(1);
    let r = base as f32 * 25.0 / 144.0;
    let mut alpha = vec![0u8; (w * h) as usize];
    for (i, a) in alpha.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % w) as f32 + 0.5, (i as i32 / w) as f32 + 0.5);
        let ring = round_cover(x, y, 0, 0, w, h, r) - round_cover(x, y, t, t, w - 2 * t, h - 2 * t, r - t as f32);
        *a = (ring.max(inner(x, y, w, h, t)).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    blend_alpha(hdc, &alpha, btn.left + (bw - w) / 2, (btn.top + btn.bottom) / 2 - h / 2, w, h, col);
}

/// 컨트롤 바 디자인 전환 아이콘("떠 있는 바": 둥근 사각형 안에 아래쪽 막대)
unsafe fn draw_skin_icon(hdc: HDC, btn: RECT, wide: i32, side: i32, col: COLORREF) {
    draw_frame_icon(hdc, btn, wide, side, col, |x, y, w, h, t| {
        let px = |v: f32| v.round() as i32;
        let bx = px(w as f32 * 28.0 / 144.0);
        let bh = px(h as f32 * 25.0 / 130.0).max(2);
        let gap = px(h as f32 * 12.5 / 130.0).max(1); // 막대와 아래 테두리 사이를 반드시 띄운다
        let by = h - t - gap - bh;
        round_cover(x, y, bx, by, w - 2 * bx, bh, bh as f32 / 2.0)
    });
}

/// 화면 비율 아이콘: 둥근 사각형 안의 왼쪽 위(┌)와 오른쪽 아래(┘) 모서리 표시
unsafe fn draw_aspect_icon(hdc: HDC, btn: RECT, wide: i32, side: i32, col: COLORREF) {
    draw_frame_icon(hdc, btn, wide, side, col, |x, y, w, h, t| {
        let px = |v: f32| v.round() as i32;
        let gx = px(w as f32 * 0.17).max(t + 1);
        let gy = px(h as f32 * 0.22).max(t + 1);
        let ax = px(w as f32 * 0.26).max(t + 3);
        let ay = px(h as f32 * 0.3).max(t + 3);
        let rad = t as f32 * 0.4;
        let corner = |x: f32, y: f32| round_cover(x, y, gx, gy, ax, t, rad).max(round_cover(x, y, gx, gy, t, ay, rad));
        corner(x, y).max(corner(w as f32 - x, h as f32 - y))
    });
}

/// 화소 중심 (x, y) 가 둥근 삼각형에 덮이는 비율
fn tri_cover(x: f32, y: f32, tri: [(f32, f32); 3], rad: f32) -> f32 {
    let mut d = f32::MAX;
    let mut inside = true;
    for i in 0..3 {
        let (ax, ay) = tri[i];
        let (bx, by) = tri[(i + 1) % 3];
        let (ex, ey, vx, vy) = (bx - ax, by - ay, x - ax, y - ay);
        let k = ((vx * ex + vy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        d = d.min((vx - ex * k).hypot(vy - ey * k));
        inside &= ex * vy - ey * vx >= 0.0;
    }
    let d = if inside { -d } else { d };
    (0.5 - (d - rad)).clamp(0.0, 1.0)
}

/// 재생 목록 아이콘의 side x side 알파 모양: 가로줄 세 개와 셋째 줄 오른쪽의 재생 삼각형
fn list_icon_alpha(side: i32) -> Vec<u8> {
    let px = |v: f32| v.round() as i32;
    let sf = side as f32;
    let t = px(sf * 0.085).max(1);
    let mut w = px(sf * 0.76);
    w += (side - w) & 1;
    let pitch = px(sf * 0.25);
    let mut ext = px(sf * 0.08).max(1);
    ext += (side - (2 * pitch + t + ext)) & 1;
    let x0 = (side - w) / 2;
    let y0 = (side - (2 * pitch + t + ext)) / 2;
    let y2 = y0 + 2 * pitch;
    let tw = px(sf * 0.23).max(t + 2);
    let gap = px(sf * 0.09).max(1);
    let short = w - tw - gap;
    let r = t as f32 / 2.0;
    let rad = sf * 0.02;
    let (tx0, tx1) = ((x0 + w - tw) as f32, (x0 + w) as f32);
    let (ty0, ty1) = ((y2 - ext) as f32, (y2 + t + ext) as f32);
    let tri = [(tx0 + rad, ty0 + rad), (tx1 - rad, (ty0 + ty1) / 2.0), (tx0 + rad, ty1 - rad)];
    let mut alpha = vec![0u8; (side * side) as usize];
    for (i, a) in alpha.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % side) as f32 + 0.5, (i as i32 / side) as f32 + 0.5);
        let v = round_cover(x, y, x0, y0, w, t, r)
            .max(round_cover(x, y, x0, y0 + pitch, w, t, r))
            .max(round_cover(x, y, x0, y2, short, t, r))
            .max(tri_cover(x, y, tri, rad));
        *a = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    alpha
}

/// 재생 목록 아이콘을 (cx, cy) 가운데에 한 변 side 픽셀로 그린다
unsafe fn draw_list_icon(hdc: HDC, cx: i32, cy: i32, side: i32, col: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) || side < 8 {
        return;
    }
    blend_alpha(hdc, &list_icon_alpha(side), cx - side / 2, cy - side / 2, side, side, col);
}

/// 스피커 아이콘의 side x side 알파 모양
fn volume_icon_alpha(waves: u8, side: i32) -> Vec<u8> {
    let px = |v: f32| v.round() as i32;
    let sf = side as f32;
    let even = |v: i32| v + ((side - v) & 1);
    let (bh, ch) = (even(px(sf * 0.2)), even(px(sf * 0.47)));
    let (by, top) = ((side - bh) / 2, (side - ch) / 2);
    let (x0, x1, x2) = (px(sf * 0.18), px(sf * 0.31), px(sf * 0.49));
    let horn = [(x1 as f32, by as f32), (x2 as f32, top as f32), (x2 as f32, (top + ch) as f32), (x1 as f32, (by + bh) as f32)];
    let t = px(sf * 0.065).max(2) as f32;
    let mid = sf / 2.0;
    let seg = |x: f32, y: f32, a: (f32, f32), b: (f32, f32)| {
        let (ex, ey, vx, vy) = (b.0 - a.0, b.1 - a.1, x - a.0, y - a.1);
        let k = ((vx * ex + vy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        (vx - ex * k).hypot(vy - ey * k)
    };
    let wx = (sf * 0.45 + t / 2.0).round() - t / 2.0;
    let (sin, cos) = 44f32.to_radians().sin_cos();
    let arc = |x: f32, y: f32, r: f32| {
        let (dx, dy) = (x - wx, (y - mid).abs());
        if dy.atan2(dx).abs() <= 44f32.to_radians() {
            (dx.hypot(dy) - r).abs()
        } else {
            (dx - r * cos).hypot(dy - r * sin)
        }
    };
    let xc = (sf * 0.645 * 2.0).round() / 2.0;
    let xh = px(sf * 0.085).max(2) as f32;
    let mut alpha = vec![0u8; (side * side) as usize];
    for (i, a) in alpha.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % side) as f32 + 0.5, (i as i32 / side) as f32 + 0.5);
        let mut d = f32::MAX;
        let mut inside = true;
        for k in 0..4 {
            let (p, q) = (horn[k], horn[(k + 1) % 4]);
            d = d.min(seg(x, y, p, q));
            inside &= (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0) >= 0.0;
        }
        let body = (0.5 - if inside { -d } else { d }).clamp(0.0, 1.0);
        let neck = round_cover(x, y, x0, by, x1 - x0, bh, sf * 0.02);
        let mark = if waves == 0 {
            seg(x, y, (xc - xh, mid - xh), (xc + xh, mid + xh)).min(seg(x, y, (xc - xh, mid + xh), (xc + xh, mid - xh)))
        } else {
            let first = arc(x, y, px(sf * 0.17) as f32);
            if waves > 1 { first.min(arc(x, y, px(sf * 0.29) as f32)) } else { first }
        };
        let line = (0.5 - (mark - t / 2.0)).clamp(0.0, 1.0);
        *a = (body.max(neck).max(line) * 255.0).round() as u8;
    }
    alpha
}

/// 음량 상태에 맞는 스피커 아이콘을 (cx, cy) 가운데에 한 변 side 픽셀로 그린다
unsafe fn draw_volume_icon(hdc: HDC, mute: bool, vol: f64, cx: i32, cy: i32, side: i32, col: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) || side < 8 {
        return;
    }
    let waves = if mute || vol < 1.0 { 0 } else if vol <= 50.0 { 1 } else { 2 };
    blend_alpha(hdc, &volume_icon_alpha(waves, side), cx - side / 2, cy - side / 2, side, side, col);
}

/// 볼륨 조절 바(원래 크기 좌표)
unsafe fn draw_volume_bar(hdc: HDC, vx0: i32, vx1: i32, cy: i32, vt: i32, knob: i32, s: &St) {
    let th = bar_theme(s.dark);
    let (vt, w) = (vt.max(1), vx1 - vx0);
    if w <= 0 {
        return;
    }
    let vm = vol_max();
    let shown = if s.mute { 0.0 } else { s.vol.clamp(0.0, vm) };
    let fill = (w as f64 * shown / vm).round() as i32;
    let top = cy - vt / 2;
    let bar = |len: i32, col: COLORREF| {
        if len <= 0 {
            return;
        }
        let mut alpha = vec![0u8; (len * vt) as usize];
        for (i, a) in alpha.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % len) as f32 + 0.5, (i as i32 / len) as f32 + 0.5);
            *a = (round_cover(x, y, 0, 0, len, vt, vt as f32 / 2.0) * 255.0).round() as u8;
        }
        blend_alpha(hdc, &alpha, vx0, top, len, vt, col);
    };
    bar(w, th.track);
    bar(fill, th.text);
    let d = knob * 2 + (vt & 1);
    let ox = (vx0 + fill) as f32 + (d & 1) as f32 / 2.0;
    fill_circle_smooth(hdc, ox, top as f32 + vt as f32 / 2.0, d as f32 / 2.0, th.text, 1);
}

/// 자막 아이콘의 카드 높이가 화면 비율 아이콘의 높이와 같아지는 아이콘 한 변
fn cc_icon_side(frame_side: i32) -> i32 {
    let base = (frame_side as f32 * 0.9).round();
    let h = (base * 130.0 / 144.0).round() as i32;
    (h..h * 3).filter(|s| (s - h) % 2 == 0 && s * 58 <= h * 100 + 49).last().unwrap_or(h)
}

/// 직접 그리는 아이콘의 side x side 알파 모양
fn vector_icon_alpha(item: Item, paused: bool, side: i32) -> Vec<u8> {
    let px = |v: f32| v.round() as i32;
    let sf = side as f32;
    let even = |v: i32| v + ((side - v) & 1);
    let h = even(px(sf * 0.5));
    let top = (side - h) / 2;
    let rad = sf * 0.04;
    let right_tri = |x0: f32, x1: f32| [(x0 + rad, top as f32 + rad), (x1 - rad, sf / 2.0), (x0 + rad, (top + h) as f32 - rad)];
    let pw = px(sf * 0.13).max(2);
    let pg = even(2 * pw + px(sf * 0.12).max(2)) - 2 * pw;
    let pl = (side - (2 * pw + pg)) / 2;
    let sq = even(px(sf * 0.58));
    let sl = (side - sq) / 2;
    let total = even(px(sf * 0.58));
    let left = (side - total) / 2;
    let bw = px(sf * 0.13).max(2);
    let gap = px(sf * 0.045).max(1);
    let next = |x: f32, y: f32| -> f32 {
        let tri = right_tri(left as f32, (left + total - bw - gap) as f32);
        let bar = round_cover(x, y, left + total - bw, top, bw, h, sf * 0.025);
        tri_cover(x, y, tri, rad).max(bar)
    };
    let t = px(sf * 0.066).max(1);
    let (ax, ay, ar, ab) = (px(sf * 0.17), px(sf * 0.32), px(sf * 0.48), px(sf * 0.62));
    let half = t as f32 / 2.0;
    let mut curve: Vec<(f32, f32)> = Vec::new();
    if matches!(item, Item::Rewind | Item::Forward) {
        let start = (ax as f32 + half, ab as f32 - half);
        let apex = (sf * 0.5, sf * 0.37);
        let segs = [
            [start, (sf * 0.29, sf * 0.45), (sf * 0.38, sf * 0.37), apex],
            [apex, (sf * 0.66, sf * 0.37), (sf * 0.77, sf * 0.51), (sf * 0.80, sf * 0.69)],
        ];
        for p in segs {
            for n in 0..=24 {
                let u = n as f32 / 24.0;
                let v = 1.0 - u;
                let w = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
                let at = |f: fn((f32, f32)) -> f32| (0..4).map(|k| w[k] * f(p[k])).sum::<f32>();
                curve.push((at(|q| q.0), at(|q| q.1)));
            }
        }
    }
    let rewind = |x: f32, y: f32| -> f32 {
        let mut d = f32::MAX;
        for s in curve.windows(2) {
            let ((x0, y0), (x1, y1)) = (s[0], s[1]);
            let (ex, ey, vx, vy) = (x1 - x0, y1 - y0, x - x0, y - y0);
            let k = ((vx * ex + vy * ey) / (ex * ex + ey * ey).max(1e-6)).clamp(0.0, 1.0);
            d = d.min((vx - ex * k).hypot(vy - ey * k));
        }
        let line = (0.5 - (d - (sf * 0.066).max(1.4) / 2.0)).clamp(0.0, 1.0);
        let up = round_cover(x, y, ax, ay, t, ab - ay, t as f32 * 0.4);
        let across = round_cover(x, y, ax, ab - t, ar - ax, t, t as f32 * 0.4);
        line.max(up).max(across)
    };
    let ow = even(px(sf * 0.5));
    let ol = (side - ow) / 2;
    let oh = px(sf * 0.12).max(2);
    let og = px(sf * 0.07).max(1);
    let base = top + h - oh - og;
    let up_tri = [(sf / 2.0, top as f32 + rad), ((ol + ow) as f32 - rad, base as f32 - rad), (ol as f32 + rad, base as f32 - rad)];
    let fw = even(px(sf * 0.84));
    let fh = even(px(sf * 0.58));
    let (fl, ft) = ((side - fw) / 2, (side - fh) / 2);
    let ct = px(sf * 0.086).max(1);
    let cw = px(sf * 0.26).max(2 * ct + 2);
    let mut ch = px(sf * 0.34).max(2 * ct + 3);
    ch += (fh - ch) & 1;
    let mut cg = px(sf * 0.06).max(1);
    cg += (fw - (2 * cw + cg)) & 1;
    let mut co = px(sf * 0.09).max(1);
    co += (ch - co) & 1;
    let (c1, cty) = (fl + (fw - (2 * cw + cg)) / 2, ft + (fh - ch) / 2);
    let letter = |x: f32, y: f32, l: i32| -> f32 {
        let outer = round_cover(x, y, l, cty, cw, ch, sf * 0.1);
        let hole = round_cover(x, y, l + ct, cty + ct, cw - 2 * ct, ch - 2 * ct, sf * 0.025);
        let open = round_cover(x, y, l + ct, cty + (ch - co) / 2, cw, co, 0.0);
        outer * (1.0 - hole) * (1.0 - open)
    };
    let gr = even(px(sf * 0.70)) as f32 / 2.0;
    let gb = sf * 0.255;
    let gh = sf * 0.125;
    let (w_tip, w_base) = (sf * 0.050, sf * 0.070);
    let g_round = sf * 0.012;
    let in_gear = |x: f32, y: f32| -> bool {
        let (dx, dy) = (x - sf / 2.0, y - sf / 2.0);
        let r = dx.hypot(dy);
        if r <= gh {
            return false;
        }
        if r <= gb {
            return true;
        }
        let step = std::f32::consts::FRAC_PI_4;
        let ang = (dy.atan2(dx) / step).round() * step;
        let (sin, cos) = ang.sin_cos();
        let (u, v) = (dx * cos + dy * sin, (dy * cos - dx * sin).abs());
        if u > gr {
            return false;
        }
        let half = w_base + (w_tip - w_base) * ((u - gb) / (gr - gb)).clamp(0.0, 1.0);
        let (cu, cv) = (u - (gr - g_round), v - (half - g_round));
        v <= half && !(cu > 0.0 && cv > 0.0 && cu.hypot(cv) > g_round)
    };
    let mut alpha = vec![0u8; (side * side) as usize];
    for (i, a) in alpha.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % side) as f32 + 0.5, (i as i32 / side) as f32 + 0.5);
        let c = match item {
            Item::Play if paused => tri_cover(x, y, right_tri(px(sf * 0.31) as f32, sf * 0.75), rad),
            Item::Play => {
                let bar = |l: i32| round_cover(x, y, l, top, pw, h, sf * 0.025);
                bar(pl).max(bar(pl + pw + pg))
            }
            Item::Stop => round_cover(x, y, sl, sl, sq, sq, sf * 0.035),
            Item::Next => next(x, y),
            Item::Prev => next(sf - x, y),
            Item::OpenIco => tri_cover(x, y, up_tri, rad).max(round_cover(x, y, ol, top + h - oh, ow, oh, sf * 0.025)),
            Item::Cc => {
                let card = round_cover(x, y, fl, ft, fw, fh, sf * 0.08);
                card * (1.0 - letter(x, y, c1).max(letter(x, y, c1 + cw + cg)))
            }
            Item::Settings => {
                let mut n = 0;
                for k in 0..64 {
                    let sx = x - 0.5 + ((k % 8) as f32 + 0.5) / 8.0;
                    let sy = y - 0.5 + ((k / 8) as f32 + 0.5) / 8.0;
                    n += in_gear(sx, sy) as u32;
                }
                n as f32 / 64.0
            }
            Item::Rewind => rewind(x, y),
            Item::Forward => rewind(sf - x, y),
            _ => 0.0,
        };
        *a = (c * 255.0).round() as u8;
    }
    alpha
}

/// 직접 그리는 아이콘을 (cx, cy) 가운데에 한 변 side 픽셀로, 색 col 로 그린다
unsafe fn draw_vector_icon(hdc: HDC, item: Item, paused: bool, cx: i32, cy: i32, side: i32, col: COLORREF) {
    if SKIP_SHAPES.with(|f| f.get()) || side < 8 {
        return;
    }
    blend_alpha(hdc, &vector_icon_alpha(item, paused, side), cx - side / 2, cy - side / 2, side, side, col);
}

/// 진행 바 위의 챕터 눈금과 구간 반복(A-B) 표시
unsafe fn draw_seek_marks(hdc: HDC, s: &St, x0: i32, x1: i32, ty0: i32, ty1: i32, ss: i32, dpi: u32, mark: COLORREF) {
    let total = s.dur.max(0.0);
    let sx = |v: i32| sc(v, dpi);
    if total > 0.0 && cfg().show_chapters {
        let chs = CHAPTERS.with(|c| c.borrow().clone());
        for t in chs {
            if t <= 0.5 || t >= total - 0.5 {
                continue;
            }
            let x = x0 + (((x1 - x0) as f64) * (t / total)) as i32;
            fill_rect(hdc, &rect(x - ss / 2, ty0 - sx(3), x - ss / 2 + ss.max(1), ty1 + sx(3)), rgb(228, 232, 238));
        }
    }
    if s.ab_a >= 0.0 && total > 0.0 {
        let at = |t: f64| x0 + (((x1 - x0) as f64) * (t / total).clamp(0.0, 1.0)) as i32;
        let ax = at(s.ab_a);
        let bx = if s.ab_b >= 0.0 { at(s.ab_b) } else { ax };
        if bx > ax {
            fill_rect(hdc, &rect(ax, ty0, bx, ty1), rgb(255, 185, 0));
        }
        let mk = |x: i32| fill_rect(hdc, &rect(x - ss, ty0 - sx(5), x + 2 * ss, ty1 + sx(5)), mark);
        mk(ax);
        if s.ab_b >= 0.0 {
            mk(bx);
        }
    }
}

/// 진행 바 한 개의 모양
struct SeekBar {
    x0: i32,
    x1: i32,
    cy: i32,
    tk_ref: i32, // 두께(3배 좌표의 치수)
    knob_ref: i32, // 핸들 반지름(3배 좌표의 치수)
    round: bool, // 양 끝을 둥글게
    glow: Option<f32>, // 빛 번짐 크기
    track: COLORREF,
    fill: COLORREF,
}

/// 진행 바를 볼륨 바처럼 원래 크기 단계에서 바로 그린다
unsafe fn draw_seek_bar(hdc: HDC, s: &St, b: SeekBar, frac: f64, dpi: u32, mark: COLORREF) {
    let w = b.x1 - b.x0;
    if w <= 0 {
        return;
    }
    let tk = ((b.tk_ref + 1) / 3).max(1);
    let top = b.cy - tk / 2;
    let fill = (w as f64 * frac.clamp(0.0, 1.0)).round() as i32;
    let want = (b.knob_ref as f32 + 0.5) * 2.0 / 3.0;
    let mut d = want.round() as i32;
    if (d - tk) & 1 != 0 {
        d += if want > d as f32 { 1 } else { -1 };
    }
    let ox = (b.x0 + fill) as f32 + (d & 1) as f32 / 2.0;
    let oy = top as f32 + tk as f32 / 2.0;
    let skip = SKIP_SHAPES.with(|c| c.replace(false));
    let bar = |len: i32, col: COLORREF| {
        if len <= 0 {
            return;
        }
        if !b.round {
            fill_rect(hdc, &rect(b.x0, top, b.x0 + len, top + tk), col);
            return;
        }
        let mut alpha = vec![0u8; (len * tk) as usize];
        for (i, a) in alpha.iter_mut().enumerate() {
            let (x, y) = ((i as i32 % len) as f32 + 0.5, (i as i32 / len) as f32 + 0.5);
            *a = (round_cover(x, y, 0, 0, len, tk, tk as f32 / 2.0) * 255.0).round() as u8;
        }
        blend_alpha(hdc, &alpha, b.x0, top, len, tk, col);
    };
    bar(w, b.track);
    let playable = s.dur > 0.0;
    if let Some(scale) = b.glow {
        if playable {
            draw_seek_glow(hdc, b.x0, ox, oy, top, top + tk, d as f32 / 2.0, scale, b.fill);
        }
    }
    bar(fill, b.fill);
    draw_seek_marks(hdc, s, b.x0, b.x1, top, top + tk, 1, dpi, mark);
    if playable {
        fill_circle_smooth(hdc, ox, oy, d as f32 / 2.0, b.fill, 1);
    }
    SKIP_SHAPES.with(|c| c.set(skip));
}

unsafe fn paint_ctl(hdc: HDC, rc: RECT, s: &St) {
    const SS: i32 = 3;
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let big = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w * SS, h * SS);
    let old = SelectObject(big, HGDIOBJ(bmp.0));
    SKIP_TEXT.with(|f| f.set(true));
    paint_ctl_pass(big, rect(0, 0, w * SS, h * SS), s, SS);
    SKIP_TEXT.with(|f| f.set(false));
    SetStretchBltMode(hdc, HALFTONE);
    let _ = SetBrushOrgEx(hdc, 0, 0, None);
    let _ = StretchBlt(hdc, 0, 0, w, h, big, 0, 0, w * SS, h * SS, SRCCOPY);
    SelectObject(big, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(big);
    SKIP_SHAPES.with(|f| f.set(true));
    paint_ctl_pass(hdc, rc, s, 1);
    SKIP_SHAPES.with(|f| f.set(false));
}

/// 플로팅 바 버튼의 호버 원 반지름(96 DPI, 컨트롤 바 크기 100% 기준)
const HOVER_R: i32 = 16;

/// 플로팅 바 오른쪽 버튼 하나(호버 원 + 아이콘/글자)
unsafe fn draw_right_button(hdc: HDC, item: Item, r: RECT, hover: Option<COLORREF>, s: &St, font: HFONT) {
    let th = theme(s.dark);
    let cd = cdpi(s.dpi);
    let sx = |v: i32| sc(v, cd);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let even_out = |side: i32| side + ((w - side) & 1);
    let f = |k: f64| -> i32 { even_out((sc(8, cd * 3) as f64 * k / 3.0).round() as i32) };
    let icon = match item {
        Item::Settings => Some((f(3.1), th.icon_thin)),
        Item::List => {
            let side = even_out((20.0 * cd as f32 / 96.0).round() as i32);
            Some((side, if s.list_open { th.accent } else { th.icon_thin }))
        }
        _ => None,
    };
    let text = match item {
        Item::Speed => Some((speed_label(s.speed), th.text)),
        Item::SizeReset => Some(("원본".to_string(), th.accent)),
        _ => None,
    };
    let skip = SKIP_SHAPES.with(|c| c.replace(false));
    if let Some(col) = hover {
        let mut rad = sx(HOVER_R) as f32 + 0.2;
        if let Some((t, _)) = &text {
            let wide: Vec<u16> = t.encode_utf16().collect();
            let mut size = windows::Win32::Foundation::SIZE::default();
            let old = SelectObject(hdc, HGDIOBJ(font.0));
            let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
            SelectObject(hdc, old);
            rad = rad.max(size.cx as f32 / 2.0 + 1.0).min(h as f32 / 2.0);
        }
        let oy = match icon {
            Some((side, _)) => (cy - side / 2) as f32 + side as f32 / 2.0,
            None => cy as f32,
        };
        fill_circle_smooth(hdc, (r.left + r.right) as f32 / 2.0, oy, rad, col, 1);
    }
    if let Some((side, col)) = icon {
        match item {
            Item::List => draw_list_icon(hdc, cx, cy, side, col),
            _ => draw_vector_icon(hdc, item, false, cx, cy, side, col),
        }
    }
    if let Some((t, col)) = text {
        draw_text(hdc, font, &t, &r, col, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
    let (wide, side) = ((sx(8) as f64 * 2.9).round() as i32, (sx(8) as f64 * 2.2).round() as i32);
    if item == Item::Aspect {
        let col = if cfg().pic[Q_ASPECT] > 0 { th.accent } else { th.icon_thin };
        draw_aspect_icon(hdc, r, wide, side, col);
    }
    if item == Item::Skin {
        draw_skin_icon(hdc, r, wide, side, th.icon_thin);
    }
    SKIP_SHAPES.with(|c| c.set(skip));
}

unsafe fn paint_ctl_pass_basic(hdc: HDC, rc: RECT, s: &St, ss: i32) {
    let rdpi = s.dpi * ss as u32;
    let dpi = cdpi(s.dpi) * ss as u32;
    let w = rc.right - rc.left;
    let th = theme(s.dark);
    let sx = |v: i32| sc(v, dpi);
    let edge = rgb(78, 82, 90);
    fill_rect(hdc, &rc, edge);
    if !SKIP_SHAPES.with(|f| f.get()) {
        let rr = ctl_radius(cdpi(s.dpi)) * 2 * ss;
        let pen = CreatePen(PS_INSIDEFRAME, ss.max(1), edge);
        let br = CreateSolidBrush(pbg(th.bg));
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let ob = SelectObject(hdc, HGDIOBJ(br.0));
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rr, rr);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(br.0));
    }

    let f_small = mkfont(sx(13).max(sc(10, rdpi)), 400);
    let f_btn = mkfont(sx(14).max(sc(11, rdpi)), 400);
    let f_time = mkfont(sx(14).max(sc(11, rdpi)), 400);

    let (x0, x1, cy) = seek_track(w, dpi);
    let total = s.dur.max(0.0);
    let seeking = s.drag == Item::Seek;
    let frac = if seeking {
        s.drag_frac
    } else if total > 0.0 {
        (s.pos / total).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cur_t = if seeking { s.drag_frac * total } else { s.pos };
    let fl = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    if ss == 1 {
        let tr = time_rect(w, dpi);
        let head = format!("{} / ", fmt_time(cur_t));
        let tail = if TIME_REMAIN.with(|c| c.get()) {
            format!("- {}", fmt_time((total - cur_t).max(0.0)))
        } else {
            fmt_time(total)
        };
        let old = SelectObject(hdc, HGDIOBJ(f_time.0));
        let (mut s1, mut s2) = (windows::Win32::Foundation::SIZE::default(), windows::Win32::Foundation::SIZE::default());
        let a: Vec<u16> = head.encode_utf16().collect();
        let b: Vec<u16> = tail.encode_utf16().collect();
        let _ = GetTextExtentPoint32W(hdc, &a, &mut s1);
        let _ = GetTextExtentPoint32W(hdc, &b, &mut s2);
        SelectObject(hdc, old);
        let start = (tr.right - (s1.cx + s2.cx)).max(tr.left);
        let hx0 = start + s1.cx;
        draw_text(hdc, f_time, &head, &rect(start, tr.top, hx0 + 2, tr.bottom), th.text, fl | DT_LEFT);
        draw_time_tail(hdc, f_time, &tail, &rect(hx0, tr.top, tr.right, tr.bottom), th.sub, fl | DT_LEFT | DT_END_ELLIPSIS);
        TOTAL_HIT.with(|c| c.set(rect(hx0, tr.top, tr.right, tr.bottom)));
    }

    // 시크바: 선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
    if ss == 1 {
        let active = s.hover_ctl == Item::Seek || seeking;
        let big = |v: i32| sc(v, dpi * 3);
        let bar = SeekBar {
            x0,
            x1,
            cy,
            tk_ref: big(if active { 6 } else { 4 }),
            knob_ref: big(if active { 7 } else { 5 }),
            round: true,
            glow: Some(sx(10) as f32 / 10.0),
            track: rgb(74, 77, 82),
            fill: rgb(130, 210, 243), // 시크바 채움/핸들 색(밝은 하늘색)
        };
        draw_seek_bar(hdc, s, bar, frac, dpi, th.text);
    }
    let ic = th.icon_thin;
    let dim = rgb(105, 105, 105);
    // 배치는 항상 원래 크기로 계산한 뒤 ss 배 한다
    let items: Vec<(Item, RECT)> = ctl_items(w / ss, cdpi(s.dpi))
        .into_iter()
        .map(|(i, r)| (i, rect(r.left * ss, r.top * ss, r.right * ss, r.bottom * ss)))
        .collect();
    for (item, r) in items.iter().copied() {
        if item == Item::Seek {
            continue;
        }
        let hot = s.hover_ctl == item;
        let down = s.pressed == item;
        let cx = (r.left + r.right) / 2;
        let cyy = (r.top + r.bottom) / 2;
        if matches!(item, Item::Aspect | Item::Speed | Item::SizeReset | Item::Skin | Item::Settings | Item::List) {
            if ss == 1 {
                let col = hot.then_some(if down { th.press } else { th.hover });
                draw_right_button(hdc, item, r, col, s, f_btn);
            }
            continue;
        }
        if hot && !matches!(item, Item::Vol | Item::Play) {
            let col = if down { th.press } else { th.hover };
            let k = ss as f32;
            fill_circle_smooth(hdc, cx as f32 / k, cyy as f32 / k, sx(HOVER_R) as f32 / k + 0.2, col, ss);
        }
        let u = sx(8);
        let f = |k: f64| -> i32 { (u as f64 * k).round() as i32 };
        match item {
            Item::Play if ss == 1 => {
                let rr = sx(21);
                let bg = if down { rgb(72, 72, 72) } else if hot { rgb(60, 60, 60) } else { rgb(46, 46, 46) };
                let side = f(3.9);
                let off = side as f32 / 2.0 - (side / 2) as f32;
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                fill_circle_smooth(hdc, cx as f32 + off, cyy as f32 + off, rr as f32 + 0.5, bg, 1);
                draw_vector_icon(hdc, item, s.paused || s.idle, cx, cyy, side, th.text);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Play => {}
            // 정지 · 이전 · 다음 · 되감기 · 빨리 감기 · 파일 열기 · 자막은 직접 그린다
            Item::Stop | Item::Prev | Item::Next | Item::Rewind | Item::Forward | Item::OpenIco | Item::Cc if ss == 1 => {
                let (k, c) = match item {
                    Item::Stop => (2.85, th.text),
                    Item::Rewind | Item::Forward => (3.65, if s.idle { dim } else { ic }),
                    Item::OpenIco => (3.65, ic),
                    Item::Cc => (2.9, ic),
                    _ => (3.65, if s.plcount > 1 { ic } else { dim }),
                };
                let mut side = (sc(8, cdpi(s.dpi) * 3) as f64 * k / 3.0).round() as i32;
                if item == Item::Cc {
                    side = cc_icon_side((sx(8) as f64 * 2.2).round() as i32);
                }
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_vector_icon(hdc, item, false, cx, cyy, side, c);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Stop | Item::Prev | Item::Next | Item::Rewind | Item::Forward | Item::OpenIco | Item::Cc => {}
            // 직선이 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Mute if ss == 1 => {
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_volume_icon(hdc, s.mute, s.vol, cx, cyy, f(3.9), ic);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            Item::Mute => {}
            // 흐려지지 않게 원래 크기 단계(ss == 1)에서 바로 그린다
            Item::Vol if ss == 1 => {
                let knob = if hot || s.drag == Item::Vol { sx(6) } else { sx(5) };
                let skip = SKIP_SHAPES.with(|c| c.replace(false));
                draw_volume_bar(hdc, r.left + sx(3), r.right - sx(8), cyy, sx(3), knob, s);
                SKIP_SHAPES.with(|c| c.set(skip));
            }
            _ => {}
        }
    }
    if items.iter().any(|(i, _)| *i == Item::Cc) {
        if let Some((_, vr)) = items.iter().find(|(i, _)| *i == Item::Vol) {
            let dx = vr.right + sx(6);
            let dy = (vr.top + vr.bottom) / 2;
            polyline(hdc, &[(dx, dy - sx(9)), (dx, dy + sx(9))], ss.max(1), rgb(80, 80, 80));
        }
    }
    let _ = DeleteObject(HGDIOBJ(f_small.0));
    let _ = DeleteObject(HGDIOBJ(f_btn.0));
    let _ = DeleteObject(HGDIOBJ(f_time.0));
}

// --- 동작 (버튼 / 키보드)

/// 지금 화면 비율의 이름
fn aspect_name() -> &'static str {
    let i = cfg().pic[Q_ASPECT].max(0) as usize;
    settings::ASPECT_OPTS.get(i).copied().unwrap_or(settings::ASPECT_OPTS[0])
}

/// 컨트롤 바의 화면 비율 버튼: 누를 때마다 다음(dir = 1) / 이전(dir = -1) 비율로 바꾼다
fn change_aspect(dir: i32) {
    let n = settings::ASPECT_OPTS.len() as i32;
    let cur = cfg().pic[Q_ASPECT].clamp(0, n - 1);
    settings::set_aspect((cur + dir).rem_euclid(n) as usize);
    osd(&format!("화면 비율: {}", aspect_name()));
}

/// 컨트롤 바 재생 버튼과 재생/일시정지 단축키(Space)의 공통 동작
fn play_button(main: HWND) {
    if play_stopped() {
    } else if get().idle {
        let cnt = with_mpv_r(|m| m.get_property::<i64>("playlist/count").unwrap_or(0)).unwrap_or(0);
        if cnt > 0 {
            let sel = LIST_SEL.with(|c| c.get());
            let idx = if sel >= 0 && (sel as i64) < cnt { sel as i64 } else { 0 };
            mpv_cmd("playlist-play-index", &[&idx.to_string()]);
            poke();
        } else {
            open_file_dialog(main);
        }
    } else {
        toggle_pause();
    }
}

fn ctl_action(main: HWND, item: Item, right: bool) {
    match item {
        Item::OpenIco => open_file_dialog(main),
        Item::Stop => stop_play(),
        Item::Rewind => seek_key(-(cfg().play.skip_sec as f64)),
        Item::Forward => seek_key(cfg().play.skip_sec as f64),
        Item::Prev => mpv_cmd("playlist-prev", &[]),
        Item::Next => mpv_cmd("playlist-next", &[]),
        Item::Play => play_button(main),
        Item::Mute => toggle_mute(),
        Item::Speed => change_speed(if right { -1 } else { 1 }),
        Item::Skin => settings::toggle_skin(),
        Item::List => toggle_list(main),
        Item::Aspect => change_aspect(if right { -1 } else { 1 }),
        Item::SizeReset => vs_reset(true),
        Item::Cc => toggle_sub_visibility(),
        Item::Settings => unsafe { settings::open(main) },
        _ => {}
    }
}

/// 자막의 세로 위치를 옮긴다(0 = 맨 위, 100 = 맨 아래)
fn move_sub_pos(delta: i32) {
    let v = (cfg().pic[Q_SPOS] + delta).clamp(0, 100);
    settings::set_sub_pos(v);
    osd(&format!("자막 위치: {v}"));
}

/// 자막 스타일의 숫자 항목을 한 단계 바꾼다(dir: -1 / 1)
fn step_sub(i: usize, dir: i32) {
    let (q, name, step, ..) = SUB_STEPS[i];
    if q == Q_SPOS {
        move_sub_pos(dir * step);
        return;
    }
    let v = settings::step_picture_value(q, dir * step);
    let unit = if q == Q_SSCALE { "%" } else { "" };
    osd(&format!("자막 {name}: {v}{unit}"));
}

/// 자막의 선택 항목(정렬, 줄 맞춤, 색)을 v 번으로 바꾸고 알려 준다
fn set_sub_choice(q: usize, name: &str, v: usize) {
    let Some(label) = settings::sub_opts(q).get(v) else { return };
    settings::step_picture_value(q, v as i32 - cfg().pic[q]);
    osd(&format!("자막 {name}: {}", label.trim_end_matches(" (기본)")));
}

/// 단축키: 선택 항목을 다음 값으로 바꾼다
fn cycle_sub_choice(q: usize, name: &str) {
    let len = settings::sub_opts(q).len().max(1);
    set_sub_choice(q, name, (cfg().pic[q].max(0) as usize + 1) % len);
}

/// 우클릭 "자막 스타일" 메뉴의 명령 처리
fn sub_style_command(main: HWND, n: usize) {
    match n {
        0..=99 if n / 2 < SUB_STEPS.len() => step_sub(n / 2, if n % 2 == 0 { -1 } else { 1 }),
        100 | 101 => {
            let (q, name) = if n == 100 { (Q_SBOLD, "굵게") } else { (Q_SITALIC, "기울임") };
            let on = cfg().pic[q] == 0;
            settings::step_picture_value(q, if on { 1 } else { -1 });
            osd(&format!("자막 {name}: {}", if on { "켬" } else { "끔" }));
        }
        200..=299 => {
            let (q, name, i) = if n < 250 { (Q_SCOLOR, "글자 색", n - 200) } else { (Q_SBCOLOR, "외곽선 색", n - 250) };
            if i + 1 == settings::sub_opts(q).len() {
                unsafe { settings::pick_sub_color(main, q) };
            } else {
                set_sub_choice(q, name, i);
            }
        }
        300..=349 => set_sub_choice(Q_SALIGN, "가로 정렬", n - 300),
        350..=399 => set_sub_choice(Q_SJUSTIFY, "줄 맞춤", n - 350),
        _ => {}
    }
}

/// 우클릭 "OSD 메시지" 메뉴의 명령 처리
fn osd_menu_command(main: HWND, n: usize) {
    let (q, name) = match n / 100 {
        0 => (Q_OSD_TIME, "표시 시간"),
        1 => (Q_OSD_FONT, "글꼴"),
        2 => (Q_OSD_COLOR, "글자 색"),
        3 => (Q_OSD_BCOLOR, "테두리 색"),
        _ => {
            match n {
                400..=403 => step_ui(n - 400),
                404 => {
                    let on = cfg().pic[Q_OSD_BOLD] == 0;
                    settings::step_picture_value(Q_OSD_BOLD, if on { 1 } else { -1 });
                    osd(&format!("OSD 글자 굵게: {}", if on { "켬" } else { "끔" }));
                }
                _ => {}
            }
            return;
        }
    };
    let i = n % 100;
    let opts = settings::sub_opts(q);
    let Some(label) = opts.get(i) else { return };
    if (q == Q_OSD_COLOR || q == Q_OSD_BCOLOR) && i + 1 == opts.len() {
        unsafe { settings::pick_sub_color(main, q) };
        osd(&format!("OSD {name}: 직접 선택"));
    } else {
        settings::step_picture_value(q, i as i32 - cfg().pic[q]);
        osd(&format!("OSD {name}: {}", label.trim_end_matches(" (기본)")));
    }
}

/// 우클릭 "스크린샷" 메뉴의 설정 명령 처리
fn shot_menu_command(main: HWND, n: usize) {
    let (q, name) = match n / 100 {
        1 => (Q_SHOT_TPL, "파일 이름 형식"),
        2 => (Q_SHOT_FMT, "이미지 형식"),
        3 => (Q_SHOT_MODE, "스크린샷 내용"),
        _ => {
            match n {
                0..=2 => {
                    if unsafe { settings::set_shot_dir_choice(main, n) } {
                        osd(&format!("저장 폴더: {}", shot_dir_path()));
                    }
                }
                3 => unsafe { settings::open_shot_dir() },
                4 => {
                    let on = cfg().pic[Q_SHOT_HBD] == 0;
                    settings::step_picture_value(Q_SHOT_HBD, if on { 1 } else { -1 });
                    osd(&format!("고비트 색 유지: {}", if on { "켬" } else { "끔" }));
                }
                _ => {}
            }
            return;
        }
    };
    let i = n % 100;
    let Some(label) = settings::sub_opts(q).get(i) else { return };
    settings::step_picture_value(q, i as i32 - cfg().pic[q]);
    osd(&format!("{name}: {}", label.trim_end_matches(" (기본)")));
}

/// 우클릭 "컨트롤 바" 메뉴의 명령 처리
fn ctl_menu_command(n: usize) {
    let on_off = |on: bool| if on { "켬" } else { "끔" };
    match n {
        0..=199 => {
            let (q, name, presets, first) = if n < 100 {
                (Q_CTL_PCT, "컨트롤 바 크기", &CTL_SIZE_PRESETS, A_CTL_SIZE_DEC)
            } else {
                (Q_CTL_OPACITY, "컨트롤 바 불투명도", &CTL_OPACITY_PRESETS, A_CTL_OPA_DEC)
            };
            let i = n % 100;
            if i < 2 {
                step_ui(first - A_UI_FIRST + i);
            } else if let Some(&v) = i.checked_sub(10).and_then(|i| presets.get(i)) {
                settings::set_ctl_percent(q, v);
                osd(&format!("{name}: {v}%"));
            }
        }
        200..=299 => {
            let i = n - 200;
            let Some(label) = settings::HIDE_OPTS.get(i) else { return };
            settings::step_picture_value(Q_CTL_HIDE, settings::hide_stored(i) - cfg().pic[Q_CTL_HIDE]);
            osd(&format!("자동 숨김 시간: {}", label.trim_end_matches(" (기본)")));
        }
        300 => {
            let on = cfg().pic[Q_CTL_PAUSE] == 0;
            settings::step_picture_value(Q_CTL_PAUSE, if on { 1 } else { -1 });
            osd(&format!("일시정지 중에는 항상 표시: {}", on_off(on)));
        }
        304 => {
            let on = settings::toggle_win_fix();
            osd(&format!("컨트롤 바 고정: {}", on_off(on)));
        }
        303 => {
            let on = settings::toggle_hide_idle();
            osd(&format!("빈 화면에서도 자동 숨김: {}", on_off(on)));
        }
        301 => {
            let on = settings::toggle_thumbs();
            osd(&format!("시크바 미리보기: {}", on_off(on)));
        }
        302 => {
            let on = settings::toggle_show_chapters();
            osd(&format!("챕터 표시: {}", on_off(on)));
        }
        _ => {}
    }
}

/// Esc 옵션 "일시 정지 후 최소화": 재생 중이면 멈추고 창을 최소화한다
unsafe fn pause_and_minimize(hwnd: HWND) {
    if !get().idle {
        mpv_cmd("set", &["pause", "yes"]);
    }
    SendMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
}

/// 단축키: 확대/화면 채우기를 1% 바꾼다(설정창 영상 탭과 같은 값, 저장됨)
fn step_picture(i: usize, delta: i32) {
    let v = settings::step_picture_value(i, delta);
    let name = if i == Q_ZOOM { "확대" } else { "화면 채우기" };
    osd(&format!("{name}: {v}%"));
    poke();
}

/// 색 조절: n 은 COLOR_ITEMS 순서의 (낮추기, 올리기) 번호
fn step_color(n: usize) {
    let (q, name) = COLOR_ITEMS[n / 2];
    let v = settings::step_picture_value(q, if n % 2 == 0 { -1 } else { 1 });
    osd(&format!("{name}: {v}"));
    poke();
}

thread_local! {
    /// 지금 처리 중인 키 입력이 누르고 있어서 생긴 자동 반복인가
    static KEY_REPEATING: Cell<bool> = const { Cell::new(false) };
    /// 키를 떼면 적용할 오디오 싱크가 있는가
    static ADELAY_PENDING: Cell<bool> = const { Cell::new(false) };
}

/// 누르고 있는 동안 미뤄 둔 오디오 싱크를 적용한다
fn flush_audio_delay() {
    if ADELAY_PENDING.with(|c| c.replace(false)) {
        q_apply(Q_ADELAY);
    }
}

/// 키 입력 처리
fn on_key_msg(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    KEY_REPEATING.with(|c| c.set((lparam.0 & (1 << 30)) != 0));
    on_key(hwnd, VIRTUAL_KEY(wparam.0 as u16));
    KEY_REPEATING.with(|c| c.set(false));
}

/// 오디오 싱크를 delta(ms) 만큼 바꾼다(설정창 오디오 탭과 같은 값, 저장됨)
fn step_audio_delay(delta: i32) {
    // 한 번 누르면 바로 적용한다
    let v = if KEY_REPEATING.with(|c| c.get()) {
        ADELAY_PENDING.with(|c| c.set(true));
        settings::step_picture_value_later(Q_ADELAY, delta)
    } else {
        ADELAY_PENDING.with(|c| c.set(false));
        settings::step_picture_value(Q_ADELAY, delta)
    };
    osd(&format!("오디오 싱크: {v:+}ms"));
    poke();
}

/// OSD 글자·컨트롤 바 단축키: n 은 UI_STEPS 순서의 (줄이기, 늘리기) 번호
fn step_ui(n: usize) {
    let (q, name, unit) = UI_STEPS[n / 2];
    let v = settings::step_picture_value(q, if n % 2 == 0 { -1 } else { 1 });
    if q == Q_CTL_PCT {
        unsafe { apply_layout(true) }; // 바 크기는 배치를 다시 해야 바뀐다
    }
    osd(&format!("{name}: {v}{unit}"));
    poke();
}

fn on_key(hwnd: HWND, vk: VIRTUAL_KEY) {
    unsafe {
        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
        // Esc 는 고정: 전체 화면 해제
        if vk == VK_ESCAPE {
            if get().fullscreen {
                toggle_fullscreen(hwnd);
            } else if cfg().pic[Q_ESC] == 1 {
                pause_and_minimize(hwnd);
            }
            return;
        }
        if vk == VK_DELETE && get().list_open && LIST_ALPHA.with(|c| c.get()) > 0 {
            let sel = LIST_SEL.with(|c| c.get());
            if sel >= 0 {
                list_remove_sel(sel as usize);
                return;
            }
        }
        let alt = GetKeyState(VK_MENU.0 as i32) < 0;
        let Some(act) = find_action(vk.0 | if alt { KEY_ALT } else { 0 }, ctrl) else { return };
        let step = if ctrl { 30.0 } else if shift { 1.0 } else { cfg().play.seek_key as f64 };
        match act {
            A_PAUSE => {
                play_button(hwnd);
                let paused = with_mpv_r(|m| m.get_property::<bool>("pause").unwrap_or(false)).unwrap_or(false);
                osd_playing(if paused { "일시정지" } else { "재생" });
            }
            A_SEEK_BACK => seek_key(-step),
            A_SEEK_FWD => seek_key(step),
            A_VOL_UP => change_volume(get().vol + vol_step()),
            A_VOL_DOWN => change_volume(get().vol - vol_step()),
            A_MUTE => toggle_mute(),
            A_TOPMOST => {
                toggle_topmost(hwnd);
                osd(if get().topmost { "항상 위: 켬" } else { "항상 위: 끔" });
            }
            A_OPEN => open_file_dialog(hwnd),
            A_FILE_LOOP => toggle_file_loop(),
            A_AB_LOOP => ab_loop(),
            A_AB_CLEAR => clear_ab_loop(),
            A_ADELAY_DEC => step_audio_delay(-ADELAY_STEP),
            A_ADELAY_INC => step_audio_delay(ADELAY_STEP),
            A_ADELAY_RESET => step_audio_delay(-cfg().pic[Q_ADELAY]),
            A_COLOR1..=A_COLOR_LAST => step_color(act - A_COLOR1),
            A_SHOT => take_screenshot(),
            A_INFO => toggle_info_osd(),
            A_SNAPSHOT => snapshot::start(),
            A_LIST => toggle_list(hwnd),
            A_SUB_DEC => sub_delay(-0.1),
            A_SUB_INC => sub_delay(0.1),
            A_SUB_SYNC_RESET => reset_sub_delay(),
            A_SUB_VIS => toggle_sub_visibility(),
            A_SALIGN => cycle_sub_choice(Q_SALIGN, "가로 정렬"),
            A_SJUSTIFY => cycle_sub_choice(Q_SJUSTIFY, "줄 맞춤"),
            A_UI_FIRST..=A_UI_LAST => step_ui(act - A_UI_FIRST),
            A_SUB_UP => move_sub_pos(-SUB_POS_STEP),
            A_SUB_DOWN => move_sub_pos(SUB_POS_STEP),
            A_GEN_CANCEL => subgen::cancel(),
            A_GEN_START => subgen::start(false),
            A_TR_START => translate::start(false, false),
            A_TR_CANCEL => translate::cancel(),
            A_TR_LIVE => translate::start(true, false),
            A_TR_AUTO => {
                if let Some((settings::AudioMenu::Toggle { row, .. }, true)) = settings::sub_menu_row("생성 후 자동 번역") {
                    if let Some(msg) = settings::set_sub_menu(row, 0) {
                        osd(&msg);
                    }
                }
            }
            A_COMPONENTS => settings::open_components(hwnd),
            A_SUB_CYCLE => {
                mpv_cmd("cycle", &["sub"]);
                osd_track("sub", "자막");
                poke();
            }
            A_AUDIO_CYCLE => {
                mpv_cmd("cycle", &["audio"]);
                osd_track("audio", "오디오");
                poke();
            }
            A_PREV => {
                mpv_cmd("playlist-prev", &[]);
                if get().plcount > 1 {
                    osd_playing("이전 파일");
                }
            }
            A_NEXT => {
                mpv_cmd("playlist-next", &[]);
                if get().plcount > 1 {
                    osd_playing("다음 파일");
                }
            }
            A_FULL | A_FULL2 => toggle_fullscreen(hwnd),
            A_MAXIMIZE => toggle_maximize(hwnd),
            A_SPEED_DOWN => change_speed(-1),
            A_SPEED_UP => change_speed(1),
            A_SPEED_RESET => reset_speed(),
            A_FRAME_FWD => {
                mpv_cmd("frame-step", &[]);
                osd_playing("다음 프레임");
                poke();
            }
            A_FRAME_BACK => {
                mpv_cmd("frame-back-step", &[]);
                osd_playing("이전 프레임");
                poke();
            }
            A_SETTINGS => settings::open(hwnd),
            A_ABOUT => release::show_about(hwnd),
            A_HOME => {
                mpv_cmd("seek", &["0", "absolute"]);
                osd_playing("처음으로 이동");
                poke();
            }
            A_SIZE1..=A_SIZE5 => {
                let n = act - A_SIZE1;
                let v = cfg().sizes[n];
                apply_win_size(hwnd, v);
                if v >= SIZE_MAXIMIZE {
                    osd(&format!("화면 크기 {}: 최대화", n + 1));
                } else if v > SIZE_OFF {
                    osd(&format!("화면 크기 {}: {v}%", n + 1));
                }
            }
            A_ZOOM_IN => step_picture(Q_ZOOM, 1),
            A_ZOOM_OUT => step_picture(Q_ZOOM, -1),
            A_PANSCAN_UP => step_picture(Q_PANSCAN, 1),
            A_PANSCAN_DOWN => step_picture(Q_PANSCAN, -1),
            A_VS_H_UP => vs_step(0, 1),
            A_VS_H_DOWN => vs_step(0, -1),
            A_VS_W_UP => vs_step(1, 0),
            A_VS_W_DOWN => vs_step(-1, 0),
            A_VS_RESET => {
                vs_reset(true);
                poke();
            }
            _ => {
                if let Some(i) = SUB_STEPS.iter().position(|x| x.3 == act || x.4 == act) {
                    step_sub(i, if SUB_STEPS[i].3 == act { -1 } else { 1 });
                }
            }
        }
    }
}

/// 화면에 보이는 영상 크기(픽셀)
fn video_display_size() -> Option<(i32, i32)> {
    with_mpv_r(|m| {
        let w = m.get_property::<i64>("dwidth").unwrap_or(0);
        let h = m.get_property::<i64>("dheight").unwrap_or(0);
        if w <= 0 || h <= 0 {
            return None;
        }
        let rot = m.get_property::<i64>("video-out-params/rotate").unwrap_or(0);
        Some(if rot.rem_euclid(180) == 90 { (h as i32, w as i32) } else { (w as i32, h as i32) })
    })
    .flatten()
}

fn request_fit() {
    FIT_PENDING.with(|c| c.set(true));
}

/// "영상 크기에 창 크기 맞추기": 영상이 열려 크기를 알게 되면 창을 원본 크기로 맞춘다
unsafe fn fit_video_tick(hwnd: HWND) {
    if !FIT_PENDING.with(|c| c.get()) {
        return;
    }
    if !cfg().fit_video {
        FIT_PENDING.with(|c| c.set(false));
        return;
    }
    if get().modal || IsIconic(hwnd).as_bool() {
        return;
    }
    let loaded = with_mpv_r(|m| m.get_property::<f64>("time-pos").is_ok()).unwrap_or(false);
    if !loaded || video_display_size().is_none() {
        return;
    }
    FIT_PENDING.with(|c| c.set(false));
    let cover = with_mpv_r(|m| m.get_property::<bool>("current-tracks/video/albumart").unwrap_or(false)).unwrap_or(false);
    if cover || get().fullscreen || IsZoomed(hwnd).as_bool() {
        return;
    }
    apply_win_size(hwnd, 100);
}

/// "시작할 때 창 크기" 설정의 창 모드 크기(픽셀, 재생 목록 패널 폭 제외)
fn start_window_size() -> (i32, i32) {
    let c = cfg();
    match c.pic[Q_START_MODE] {
        0 => DEFAULT_WIN,
        4 => (c.pic[Q_START_W].max(610), c.pic[Q_START_H].max(270)),
        _ => c.win.map(|(_, _, w, h)| (w.max(610), h)).unwrap_or(DEFAULT_WIN),
    }
}

/// 창을 "시작할 때 창 크기" 설정대로 되돌린다(정지했을 때)
unsafe fn apply_start_size(hwnd: HWND) {
    if get().modal || IsIconic(hwnd).as_bool() {
        return;
    }
    let c = cfg();
    let mode = c.pic[Q_START_MODE];
    if mode == 3 {
        if !get().fullscreen {
            toggle_fullscreen(hwnd);
        }
        return;
    }
    if mode == 2 || (mode == 1 && c.maximized) {
        if get().fullscreen || !IsZoomed(hwnd).as_bool() {
            toggle_maximize(hwnd);
        }
        return;
    }
    if get().fullscreen {
        toggle_fullscreen(hwnd);
    }
    if IsZoomed(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    let (w, h) = start_window_size();
    let list_w = if get().list_open { get().list_grew.max(0) } else { 0 };
    resize_window_centered(hwnd, w + list_w, h);
}

/// 창의 중심을 유지하면서 크기를 바꾼다
unsafe fn resize_window_centered(hwnd: HWND, w: i32, h: i32) {
    let mut wr = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetWindowRect(hwnd, &mut wr).is_err()
        || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
    {
        return;
    }
    let work = mi.rcWork;
    let mut vis = RECT::default();
    let vis_ok = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut vis as *mut RECT as *mut std::ffi::c_void, std::mem::size_of::<RECT>() as u32).is_ok()
        && vis.right > vis.left
        && vis.bottom > vis.top;
    let (il, it, ir, ib) = if vis_ok {
        ((vis.left - wr.left).max(0), (vis.top - wr.top).max(0), (wr.right - vis.right).max(0), (wr.bottom - vis.bottom).max(0))
    } else {
        (0, 0, 0, 0)
    };
    let w = w.min(work.right - work.left + il + ir);
    let h = h.min(work.bottom - work.top + it + ib);
    let x = ((wr.left + wr.right - w) / 2).min(work.right - w + ir).max(work.left - il);
    let y = ((wr.top + wr.bottom - h) / 2).min(work.bottom - h + ib).max(work.top - it);
    prepare_grow(hwnd);
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    update_frame_margin(hwnd);
    apply_layout(true);
    poke();
}

/// 화면 크기 단축키: percent 는 원본 대비 %, SIZE_MAXIMIZE 면 최대화
unsafe fn apply_win_size(hwnd: HWND, percent: i32) {
    if get().modal || percent <= SIZE_OFF {
        return;
    }
    if percent >= SIZE_MAXIMIZE {
        toggle_maximize(hwnd);
        return;
    }
    let scale = percent as f64 / 100.0;
    let video = video_display_size();
    let idle = with_mpv_r(|m| m.get_property::<bool>("idle-active").unwrap_or(false)).unwrap_or(false);
    if video.is_none() && !idle {
        return;
    }
    if get().fullscreen {
        toggle_fullscreen(hwnd);
    }
    if IsZoomed(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }

    let (mut wr, mut cr) = (RECT::default(), RECT::default());
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetWindowRect(hwnd, &mut wr).is_err()
        || GetClientRect(hwnd, &mut cr).is_err()
        || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
    {
        return;
    }
    let work = mi.rcWork;
    let (dw, mut dh) = ((wr.right - wr.left) - cr.right, (wr.bottom - wr.top) - cr.bottom);
    // 윈도우 11 창 둘레의 보이지 않는 크기 조절 테두리
    let mut vis = RECT::default();
    let vis_ok = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut vis as *mut RECT as *mut std::ffi::c_void, std::mem::size_of::<RECT>() as u32).is_ok()
        && vis.right > vis.left
        && vis.bottom > vis.top;
    let (il, it, ir, ib) = if vis_ok {
        ((vis.left - wr.left).max(0), (vis.top - wr.top).max(0), (wr.right - vis.right).max(0), (wr.bottom - vis.bottom).max(0))
    } else {
        (0, 0, 0, 0)
    };

    let Some((vw, vh)) = video else {
        let (bw, bh) = start_window_size();
        let list_w = if get().list_open { get().list_grew.max(0) } else { 0 };
        let smallest = cfg().sizes.iter().copied().filter(|p| *p > SIZE_OFF && *p < SIZE_MAXIMIZE).min().unwrap_or(percent);
        let k = percent as f64 / smallest as f64;
        let (fw, fh) = (bw as f64 * k, bh as f64 * k);
        let max_w = (work.right - work.left + il + ir - list_w) as f64;
        let max_h = (work.bottom - work.top + it + ib) as f64;
        let fit = (max_w / fw).min(max_h / fh).min(1.0);
        resize_window_centered(hwnd, (fw * fit).round() as i32 + list_w, (fh * fit).round() as i32);
        return;
    };

    if bars_fixed() {
        dh += fixed_bars_h(GetDpiForWindow(hwnd).max(96));
    }

    let dpi = GetDpiForWindow(hwnd).max(96);
    let (fw, fh) = (vw as f64 * scale, vh as f64 * scale);
    let grow = ((sc(610, dpi) - dw) as f64 / fw).max((sc(270, dpi) - dh) as f64 / fh).max(1.0);
    let max_cw = (work.right - work.left) - (dw - il - ir);
    let max_ch = (work.bottom - work.top) - (dh - it - ib);
    let fit = (max_cw as f64 / (fw * grow)).min(max_ch as f64 / (fh * grow)).min(1.0);
    let w = (fw * grow * fit).round() as i32 + dw;
    let h = (fh * grow * fit).round() as i32 + dh;

    // 창의 중심을 유지하되 작업 영역 밖으로 나가지 않게 한다
    let x = ((wr.left + wr.right - w) / 2).min(work.right - w + ir).max(work.left - il);
    let y = ((wr.top + wr.bottom - h) / 2).min(work.bottom - h + ib).max(work.top - it);
    prepare_grow(hwnd);
    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    update_frame_margin(hwnd);
    apply_layout(true);
    poke();
}

// --- 주기 처리 (컨트롤 자동 숨김, 페이드, 재생 상태 갱신)

struct TickOut {
    alpha: f32,
    talpha: f32,
    dirty: bool,
    hide_cursor_now: bool,
    thumb: Option<(f64, i32)>,
}

unsafe fn on_tick() {
    let s0 = get();
    let main = s0.main;
    if let Some(t) = CLOAK_UNTIL.with(|c| c.get()) {
        if Instant::now() >= t {
            CLOAK_UNTIL.with(|c| c.set(None));
            cloak_overlays(false);
            if !IsIconic(main).as_bool() {
                let _ = DwmFlush();
                remove_bar_snapshots();
            }
        }
    }
    if main.0.is_null() || IsIconic(main).as_bool() {
        return;
    }
    let now = Instant::now();
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let under = WindowFromPoint(pt);
    let ours = under == s0.shield || under == s0.top || under == s0.ctl || under == s0.list || under == main || IsChild(main, under).as_bool();
    let polled = if s0.ctl_shown || s0.tick % 4 == 0 { poll_mpv() } else { None };
    let sysdark = if s0.tick % 30 == 0 { Some(app_dark()) } else { None };
    if polled.is_some() {
        if let Some(np) = poll_path() {
            let changed = CUR_PATH.with(|c| *c.borrow() != np);
            if changed {
                on_path_change(&np, &s0);
            }
        }
    }
    fit_video_tick(main);
    url_tick(main, s0.tick, s0.modal);
    if s0.tick % 8 == 3 && !s0.idle {
        fix_external_sub_encoding();
    }
    if s0.tick % 8 == 5 || s0.tick % 32 == 7 {
        let vi = if s0.idle { String::new() } else { poll_video_info() };
        let ch = if s0.idle || s0.tick % 32 != 7 { None } else { Some(poll_chapters()) };
        let mut changed = false;
        if VINFO.with(|c| *c.borrow() != vi) {
            VINFO.with(|c| *c.borrow_mut() = vi);
            changed = true;
        }
        if s0.idle && CHAPTERS.with(|c| !c.borrow().is_empty()) {
            CHAPTERS.with(|c| c.borrow_mut().clear());
            changed = true;
        }
        if let Some(ch) = ch {
            if CHAPTERS.with(|c| *c.borrow() != ch) {
                CHAPTERS.with(|c| *c.borrow_mut() = ch);
                changed = true;
            }
        }
        if changed {
            st(|s| s.title_ver = s.title_ver.wrapping_add(1));
        }
    }
    if subgen::tick() | translate::tick() {
        st(|s| s.title_ver = s.title_ver.wrapping_add(1));
    }
    if s0.tick % 450 == 449 && !s0.idle {
        let p = CUR_PATH.with(|c| c.borrow().clone());
        save_resume(&p, s0.pos, s0.dur);
    }
    if !s0.modal && GetForegroundWindow() == main && GetFocus() != main {
        let _ = SetFocus(main);
    }
    if vs_active() && s0.tick % 2 == 0 {
        let r = s0.lay.video;
        if VLAST.with(|c| c.get()) != (r.right - r.left, r.bottom - r.top) {
            vs_apply();
        }
    }

    let out = st(|s| {
        s.tick = s.tick.wrapping_add(1);
        if let Some((pos, dur, paused, idle, vol, mute, speed, plc, aa, ab)) = polled {
            s.plcount = plc;
            s.ab_a = aa;
            s.ab_b = ab;
            if s.drag != Item::Seek {
                s.pos = pos;
            }
            s.dur = dur;
            s.paused = paused;
            s.idle = idle;
            if s.drag != Item::Vol {
                s.vol = vol;
            }
            s.mute = mute;
            s.speed = speed;
            if idle {
                s.pos = 0.0;
                s.dur = 0.0;
            }
        }
        if let Some(d) = sysdark {
            s.dark = d;
        }

        let lay = s.lay;
        let dpi = s.dpi;
        let cw = lay.ctl.right - lay.ctl.left;
        let lx = pt.x - lay.ctl.left;
        let ly = pt.y - lay.ctl.top;
        let over_ctl = under == s.ctl;
        let over_top = under == s.top;
        let pt_in = |r: &RECT| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
        let top_zone = s.fullscreen && ours && pt_in(&lay.top);
        let bot_zone = s.fullscreen && ours && pt_in(&rect(lay.client.left, lay.ctl.top - sc(10, dpi), lay.client.right, lay.client.bottom));
        s.hover_ctl = if over_ctl && s.alpha > 0.05 { hit_ctl(lx, ly, cw, dpi) } else { Item::None };
        if over_ctl || s.drag != Item::None {
            s.hover_x = lx;
        }
        let tw = lay.top.right - lay.top.left;
        s.hover_top = if over_top { hit_top(pt.x - lay.top.left, pt.y - lay.top.top, tw, dpi) } else { Item::None };

        let moved = pt.x != s.last_cur.x || pt.y != s.last_cur.y;
        s.last_cur = pt;
        if moved && ours {
            s.mouse_at = now;
            s.last_move = now;
            s.cursor_hidden = false;
        }
        let cc = cfg();
        let hide_ms = Duration::from_millis(CTL_HIDE_MS[(cc.pic[Q_CTL_HIDE].max(0) as usize).min(CTL_HIDE_MS.len() - 1)]);
        let recent = now.duration_since(s.last_move) < hide_ms;
        let over_bar = over_ctl || bot_zone;
        let pinned = s.idle && !cc.hide_idle;
        let pause_keep = !s.idle && s.paused && cc.pic[Q_CTL_PAUSE] != 0;
        if s.fullscreen {
            if ours && over_bar {
                s.bar_seen = now;
            }
            if ours && (top_zone || over_top) {
                s.top_seen = now;
            }
            let want = pinned || s.drag != Item::None || (ours && over_bar) || now.duration_since(s.bar_seen) < hide_ms;
            if pinned {
                s.alpha = 1.0;
            } else if want {
                s.alpha = (s.alpha + 0.5).min(1.0);
            } else {
                s.alpha = 0.0;
            }
            if pinned {
                s.talpha = 1.0;
            } else if top_zone || over_top || now.duration_since(s.top_seen) < hide_ms {
                s.talpha = (s.talpha + 0.25).min(1.0);
            } else {
                s.talpha = (s.talpha - 0.1).max(0.0);
            }
        } else {
            // 창 모드/최대화: 마우스를 움직이면 보이고, 멈추거나 창을 벗어난 뒤 자동 숨김 시간이 지나면 숨긴다
            let fixed = cc.pic[Q_WIN_FIX] != 0;
            let want = fixed
                || pinned
                || pause_keep
                || over_top
                || over_ctl
                || s.drag != Item::None
                || s.pressed != Item::None
                || s.sizing
                || s.menu_open
                || s.modal
                || now.duration_since(s.mouse_at) < hide_ms;
            let a = if pinned || fixed {
                1.0
            } else if want {
                (s.alpha + 0.5).min(1.0)
            } else {
                (s.alpha - 0.2).max(0.0)
            };
            s.alpha = a;
            s.talpha = a;
        }
        let activity = if s.fullscreen { recent } else { recent || pause_keep || pinned };
        let hide = ours && !activity && s.drag == Item::None && !s.modal && !s.menu_open && under == s.shield;
        let hide_now = hide && !s.cursor_hidden;
        s.cursor_hidden = hide;

        let flags = (s.paused as u8) | ((s.idle as u8) << 1) | ((s.mute as u8) << 2) | ((s.dark as u8) << 3) | ((s.fullscreen as u8) << 4);
        let hx = if s.hover_ctl == Item::Seek || s.drag == Item::Seek { s.hover_x } else { 0 };
        let sig: Sig = (
            (s.pos * 4.0) as i64,
            s.dur as i64,
            flags,
            s.vol as i32,
            (s.speed * 100.0) as i32,
            s.hover_ctl as u8,
            s.hover_top as u8,
            hx,
            (s.pressed as u8) ^ ((s.drag as u8) << 4),
            s.title_ver,
            ((s.ab_a * 10.0) as i64) ^ (((s.ab_b * 10.0) as i64) << 20) ^ (s.plcount << 40),
        );
        let dirty = sig != s.sig;
        s.sig = sig;
        let thumb = if !s.idle
            && s.dur > 0.0
            && s.alpha > 0.5
            && (s.hover_ctl == Item::Seek || s.drag == Item::Seek)
        {
            let f = if s.drag == Item::Seek { s.drag_frac } else { seek_frac(s.hover_x, cw, dpi) };
            Some((f * s.dur, s.hover_x))
        } else {
            None
        };
        TickOut { alpha: s.alpha, talpha: s.talpha, dirty, hide_cursor_now: hide_now, thumb }
    });

    let s2 = get();
    if s2.pending >= 0.0 && s2.dur > 0.0 && !s2.idle {
        let p = s2.pending;
        st(|s| s.pending = -1.0);
        if p < s2.dur - 5.0 {
            seek_abs(p, false);
            osd(&format!("이어보기: {}", fmt_time(p)));
        }
    }

    {
        let o = cfg().pic[Q_CTL_OPACITY];
        if OPACITY_LAST.with(|c| c.replace(o)) != o {
            let s0 = get();
            if s0.ctl_shown {
                ctl_present(s0.ctl, false);
            }
            if !s0.list.0.is_null() && s0.list_open && IsWindowVisible(s0.list).as_bool() {
                list_present(s0.list);
            }
            if s0.top_shown {
                top_present(s0.top, false);
            }
        }
    }
    let s1 = get();
    let a = (out.alpha * 255.0) as u8;
    let ta = (out.talpha * 255.0) as u8;
    let want_ctl = a > 0;
    let want_top = ta > 0;
    let mut z = false;
    // 전체 화면용 바 창은 새로 크기가 정해진 뒤 처음 보일 때 아직 그려지지 않은 빈 화면이 잠깐 비친다(하얗게 보임)
    if want_ctl && !s1.ctl_shown {
        ctl_set_alpha(s1.ctl, 0);
        let _ = ShowWindow(s1.ctl, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(s1.ctl, None, false);
        let _ = UpdateWindow(s1.ctl);
    }
    if want_top && !s1.top_shown {
        top_set_alpha(s1.top, 0);
        let _ = ShowWindow(s1.top, SW_SHOWNOACTIVATE);
        let _ = InvalidateRect(s1.top, None, false);
        let _ = UpdateWindow(s1.top);
    }
    if want_ctl && (!s1.ctl_shown || a != s1.applied) {
        ctl_set_alpha(s1.ctl, a);
    }
    if want_top && (!s1.top_shown || ta != s1.applied_top) {
        top_set_alpha(s1.top, ta);
    }
    if want_ctl != s1.ctl_shown {
        let _ = ShowWindow(s1.ctl, if want_ctl { SW_SHOWNOACTIVATE } else { SW_HIDE });
        z |= want_ctl;
    }
    if want_top != s1.top_shown {
        let _ = ShowWindow(s1.top, if want_top { SW_SHOWNOACTIVATE } else { SW_HIDE });
        if want_top {
            let _ = InvalidateRect(s1.top, None, false);
        }
        z |= want_top;
    }
    st(|s| {
        s.ctl_shown = want_ctl;
        s.top_shown = want_top;
        s.applied = a;
        s.applied_top = ta;
    });
    sync_sub_margin(want_ctl);
    sync_osd_margin();
    if z {
        fix_zorder();
    }
    if out.dirty {
        if want_ctl {
            let _ = InvalidateRect(s1.ctl, None, false);
        }
        if want_top {
            let _ = InvalidateRect(s1.top, None, false);
        }
    }
    {
        let s3 = get();
        let mut shown = false;
        if let Some((t, hx)) = out.thumb {
            let dpi = s3.dpi;
            let inset = thumb_inset(dpi);
            let (tail_h, tail_half, rad) = (sc(8, dpi), sc(7, dpi), sc(14, dpi));
            let mut img_key: Option<i64> = None;
            let mut size: Option<(i32, i32)> = None;
            if cfg().thumbs {
                let step = (s3.dur / 200.0).max(1.0);
                let key = (t / step).round() as i64;
                thumb_request(key, key as f64 * step);
                if let Some(k) = thumb_nearest(key) {
                    if let Some((iw, ih)) = thumb_info(k) {
                        let dw = sc(170, dpi);
                        let dh = (dw as i64 * ih as i64 / (iw.max(1) as i64)) as i32;
                        size = Some((dw + 2 * inset, dh + 2 * inset));
                        img_key = Some(k);
                    }
                }
            } else {
                size = Some((sc(78, dpi), sc(28, dpi)));
            }
            if let Some((ww, body_h)) = size {
                let hh = body_h + tail_h;
                let lay = s3.lay;
                let minx = lay.video.left + 4;
                let maxx = (lay.video.right - ww - 4).max(minx);
                let want_x = lay.ctl.left + hx;
                let x = (want_x - ww / 2).clamp(minx, maxx);
                let y = lay.ctl.top - hh - sc(6, dpi);
                let tx = (want_x - x).clamp(rad + tail_half, (ww - rad - tail_half).max(rad + tail_half));
                let label = fmt_time(t);
                let ver = thumb_version();
                let mut redraw = false;
                if THUMB_TAIL.with(|c| c.replace(tx)) != tx {
                    redraw = true;
                }
                if THUMB_BODY_H.with(|c| c.replace(body_h)) != body_h {
                    redraw = true;
                }
                if THUMB_IMG.with(|c| c.replace(img_key.is_some())) != img_key.is_some() {
                    redraw = true;
                }
                if THUMB_TIME.with(|c| {
                    let same = *c.borrow() == label;
                    if !same {
                        *c.borrow_mut() = label.clone();
                    }
                    !same
                }) {
                    redraw = true;
                }
                if let Some(k) = img_key {
                    if k != s3.thumb_key || ver != s3.thumb_seen {
                        st(|s| {
                            s.thumb_key = k;
                            s.thumb_seen = ver;
                        });
                        redraw = true;
                    }
                }
                let geom = (ww, hh, tx, body_h);
                if THUMB_GEOM.with(|c| c.replace(geom)) != geom {
                    redraw = true;
                }
                let thumb_a = ((out.alpha * 255.0) as u8).max(1);
                thumb_present(s3.thumb, x, y, ww, hh, body_h, tx, tail_half, rad, inset, img_key.is_some(), thumb_a, redraw);
                shown = true;
            }
        }
        if shown != s3.thumb_shown {
            let _ = ShowWindow(s3.thumb, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
            st(|s| s.thumb_shown = shown);
        }
    }
    sync_video_child(get().idle);
    idle_osd_tick();
    info_osd_tick();
    snapshot::tick();
    list_hide_tick(under, pt, ours, now);
    list_tick(under, pt);
    update_tooltip();
    if out.hide_cursor_now {
        SetCursor(HCURSOR::default());
    }
}

thread_local! {
    static TIP_TEXT: RefCell<String> = RefCell::new(String::new());
    static TIP_KEY: Cell<u32> = const { Cell::new(0) };
    static TIP_SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIP_SHOWN: Cell<bool> = const { Cell::new(false) };
    static TIP_SUPPRESS: Cell<bool> = const { Cell::new(false) };
}

/// 타이틀 바/컨트롤 바 버튼에 마우스를 잠시 올려 두면 보이는 설명 글자
unsafe fn tip_text(top: bool, item: Item, s: &St) -> Option<String> {
    let t = if top {
        match item {
            Item::Full => (if s.fullscreen { "전체 화면 해제" } else { "전체 화면" }).to_string(),
            Item::Min => "최소화".to_string(),
            Item::Max => (if IsZoomed(s.main).as_bool() { "이전 크기로" } else { "최대화" }).to_string(),
            Item::Close => "닫기".to_string(),
            _ => return None,
        }
    } else {
        match item {
            Item::OpenIco => "파일 열기".to_string(),
            Item::Play => (if s.idle { "파일 열기" } else if s.paused { "재생" } else { "일시정지" }).to_string(),
            Item::Stop => "정지".to_string(),
            Item::Rewind => format!("{}초 되감기", cfg().play.skip_sec),
            Item::Forward => format!("{}초 빨리 감기", cfg().play.skip_sec),
            Item::Prev => "이전 파일".to_string(),
            Item::Next => "다음 파일".to_string(),
            Item::Mute => (if s.mute { "음소거 해제" } else { "음소거" }).to_string(),
            Item::Vol => "볼륨".to_string(),
            Item::Speed => "재생 속도 (클릭: 빠르게 / 오른쪽 클릭: 느리게)".to_string(),
            Item::Skin => format!("컨트롤 바 디자인: {} (클릭: 전환)", settings::skin_name()),
            Item::List => (if s.list_open { "재생 목록 닫기" } else { "재생 목록 열기" }).to_string(),
            Item::Aspect => format!("화면 비율: {} (클릭: 다음 / 오른쪽 클릭: 이전)", aspect_name()),
            Item::SizeReset => "영상 크기를 원본으로 (Ctrl+R)".to_string(),
            Item::Cc => "자막 표시/숨기기".to_string(),
            Item::Settings => "설정".to_string(),
            _ => return None,
        }
    };
    Some(t)
}

/// 설명 창을 띄울 대상: 타이틀/컨트롤 바 버튼, 또는 재생 목록 창 아래쪽 도구 버튼
#[derive(Clone, Copy)]
enum TipCand {
    Bar(bool, Item),
    List(ListTool),
    AddTab,
    Row(usize),
    Tab(usize),
}

fn list_tool_from(v: i32) -> Option<ListTool> {
    match v {
        0 => Some(ListTool::Up),
        1 => Some(ListTool::Down),
        2 => Some(ListTool::AddFile),
        3 => Some(ListTool::AddDir),
        4 => Some(ListTool::Delete),
        5 => Some(ListTool::Sort),
        6 => Some(ListTool::DeleteAll),
        _ => None,
    }
}

unsafe fn tip_cand_text(c: TipCand, s: &St) -> Option<String> {
    match c {
        TipCand::Bar(top, item) => tip_text(top, item, s),
        TipCand::List(tl) => Some(
            match tl {
                ListTool::Up => "위로 이동",
                ListTool::Down => "아래로 이동",
                ListTool::AddFile => "파일 추가",
                ListTool::AddDir => "폴더 추가",
                ListTool::Delete => "목록에서 제거",
                ListTool::Sort => "정렬",
                ListTool::DeleteAll => "목록에서 모두 제거",
            }
            .to_string(),
        ),
        TipCand::AddTab => Some("새 재생 목록".to_string()),
        TipCand::Row(i) => LIST_DATA.with(|d| d.borrow().names.get(i).cloned()),
        TipCand::Tab(i) => tabs::TABS.with(|t| t.borrow().get(i).map(|t| t.name.clone())),
    }
}

/// 재생 목록 항목 이름이 들어갈 수 있는 폭(paint_list 의 계산과 같다)
unsafe fn list_name_avail(s: &St, n: usize) -> i32 {
    let r = s.lay.list;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let dpi = s.dpi;
    let scroll = LIST_SCROLL.with(|c| c.get()).clamp(0, list_max_scroll(n, h, dpi));
    let right_pad = if list_thumb_rect(n, w, h, dpi, scroll).is_some() { sc(10, dpi) } else { sc(4, dpi) };
    let rr = w - right_pad - sc(30, dpi);
    let tx1 = rr - sc(52, dpi) - sc(6, dpi);
    tx1 - sc(44, dpi)
}

/// 이 항목의 이름이 목록에서 ... 로 잘려 보이는지
unsafe fn list_row_truncated(s: &St, i: usize) -> bool {
    let Some(name) = LIST_DATA.with(|d| d.borrow().names.get(i).cloned()) else {
        return false;
    };
    let n = LIST_DATA.with(|d| d.borrow().names.len());
    let avail = list_name_avail(s, n);
    let font = mkfont(sc(13, s.dpi), 400);
    let hdc = GetDC(s.list);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let buf: Vec<u16> = name.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &buf, &mut sz);
    SelectObject(hdc, old);
    ReleaseDC(s.list, hdc);
    let _ = DeleteObject(HGDIOBJ(font.0));
    sz.cx > avail
}

/// 이 탭의 이름이 탭 버튼에서 ... 로 잘려 보이는지(글꼴과 여백은 paint_list 와 같다)
unsafe fn list_tab_truncated(s: &St, i: usize) -> bool {
    let w = s.lay.list.right - s.lay.list.left;
    let Some((_, r)) = tabs::rects(w, s.dpi).0.into_iter().find(|(k, _)| *k == i) else {
        return false;
    };
    let Some(name) = tabs::TABS.with(|t| t.borrow().get(i).map(|t| t.name.clone())) else {
        return false;
    };
    let avail = (r.right - r.left) - 2 * sc(5, s.dpi);
    let font = mkfont(sc(12, s.dpi), 400);
    let hdc = GetDC(s.list);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let buf: Vec<u16> = name.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &buf, &mut sz);
    SelectObject(hdc, old);
    ReleaseDC(s.list, hdc);
    let _ = DeleteObject(HGDIOBJ(font.0));
    sz.cx > avail
}

unsafe fn hide_tooltip(s: &St) {
    if TIP_SHOWN.with(|c| c.replace(false)) {
        let _ = ShowWindow(s.tip, SW_HIDE);
    }
}

/// 버튼 위에 마우스를 0.5초쯤 올려 두면 설명 창을 띄우고, 벗어나거나 누르면 숨긴다
unsafe fn update_tooltip() {
    let s = get();
    if s.tip.0.is_null() {
        return;
    }
    let list_tool = if s.list_open { list_tool_from(LIST_TOOL_HOT.with(|c| c.get())) } else { None };
    let cand = if s.hover_ctl != Item::None && s.hover_ctl != Item::Seek {
        Some(TipCand::Bar(false, s.hover_ctl))
    } else if s.hover_top != Item::None && s.hover_top != Item::Drag {
        Some(TipCand::Bar(true, s.hover_top))
    } else {
        match list_tool {
            Some(tl) => Some(TipCand::List(tl)),
            None if s.list_open && LIST_TAB_HOT.with(|c| c.get()) == -2 => Some(TipCand::AddTab),
            None => {
                let tab = LIST_TAB_HOT.with(|c| c.get());
                let hv = LIST_HOVER.with(|c| c.get());
                if s.list_open && tab >= 0 && list_tab_truncated(&s, tab as usize) {
                    Some(TipCand::Tab(tab as usize))
                } else if s.list_open && hv >= 0 && list_row_truncated(&s, hv as usize) {
                    Some(TipCand::Row(hv as usize))
                } else {
                    None
                }
            }
        }
    };
    let key: u32 = match cand {
        Some(TipCand::Bar(t, i)) => ((t as u32) << 8) | (i as u32 + 1),
        Some(TipCand::List(tl)) => 0x4000 | (tl as u32 + 1),
        Some(TipCand::AddTab) => 0x8000,
        Some(TipCand::Row(i)) => 0x10000 | (i as u32 + 1),
        Some(TipCand::Tab(i)) => 0x20000 | (i as u32 + 1),
        None => 0,
    };
    let now = Instant::now();
    if key != TIP_KEY.with(|c| c.get()) {
        TIP_KEY.with(|c| c.set(key));
        TIP_SINCE.with(|c| c.set(Some(now)));
        TIP_SUPPRESS.with(|c| c.set(false));
        hide_tooltip(&s);
    }
    if s.pressed != Item::None || s.drag != Item::None || s.modal || s.menu_open || LIST_DRAG.with(|c| c.get()).is_some() {
        TIP_SUPPRESS.with(|c| c.set(true));
    }
    let Some(cand) = cand else {
        return;
    };
    if TIP_SUPPRESS.with(|c| c.get()) {
        hide_tooltip(&s);
        return;
    }
    if TIP_SHOWN.with(|c| c.get()) {
        if let Some(txt) = tip_cand_text(cand, &s) {
            if TIP_TEXT.with(|c| *c.borrow() != txt) {
                hide_tooltip(&s);
                TIP_SINCE.with(|c| c.set(Some(now - Duration::from_millis(1000))));
            }
        }
        return;
    }
    let due = TIP_SINCE.with(|c| c.get()).map(|t| now.duration_since(t) >= Duration::from_millis(500)).unwrap_or(false);
    if !due {
        return;
    }
    let Some(txt) = tip_cand_text(cand, &s) else {
        return;
    };
    let lay = s.lay;
    let dpi = s.dpi;
    let br = match cand {
        TipCand::Bar(true, item) => {
            let tw = lay.top.right - lay.top.left;
            top_items(tw, dpi).into_iter().find(|(i, _)| *i == item).map(|(_, r)| rect(r.left + lay.top.left, r.top + lay.top.top, r.right + lay.top.left, r.bottom + lay.top.top))
        }
        TipCand::Bar(false, item) => {
            let cw = lay.ctl.right - lay.ctl.left;
            ctl_rect_of(item, cw, cdpi(dpi)).map(|r| rect(r.left + lay.ctl.left, r.top + lay.ctl.top, r.right + lay.ctl.left, r.bottom + lay.ctl.top))
        }
        TipCand::List(tl) => {
            let (lw, lh) = (lay.list.right - lay.list.left, lay.list.bottom - lay.list.top);
            list_tool_rects(lw, lh, dpi)
                .into_iter()
                .find(|(t, _)| *t == tl)
                .map(|(_, r)| rect(r.left + lay.list.left, r.top + lay.list.top, r.right + lay.list.left, r.bottom + lay.list.top))
        }
        TipCand::AddTab => {
            let (_, r) = tabs::rects(lay.list.right - lay.list.left, dpi);
            Some(rect(r.left + lay.list.left, r.top + lay.list.top, r.right + lay.list.left, r.bottom + lay.list.top))
        }
        TipCand::Tab(i) => {
            let (v, _) = tabs::rects(lay.list.right - lay.list.left, dpi);
            v.into_iter()
                .find(|(k, _)| *k == i)
                .map(|(_, r)| rect(r.left + lay.list.left, r.top + lay.list.top, r.right + lay.list.left, r.bottom + lay.list.top))
        }
        TipCand::Row(i) => {
            let lh = lay.list.bottom - lay.list.top;
            let head = list_head_h(dpi);
            let row_h = list_row_h(dpi);
            let n = LIST_DATA.with(|d| d.borrow().names.len());
            let scroll = LIST_SCROLL.with(|c| c.get()).clamp(0, list_max_scroll(n, lh, dpi));
            let y0 = head + i as i32 * row_h - scroll;
            let top = y0.max(head);
            let bot = (y0 + row_h).min(lh - list_foot_h(dpi));
            if bot <= top {
                return;
            }
            Some(rect(lay.list.left + sc(44, dpi), lay.list.top + top, lay.list.right, lay.list.top + bot))
        }
    };
    let Some(br) = br else {
        return;
    };
    let font = mkfont(sc(12, dpi), 400);
    let hdc = GetDC(s.tip);
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let buf: Vec<u16> = txt.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &buf, &mut sz);
    SelectObject(hdc, old);
    ReleaseDC(s.tip, hdc);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let (w, h) = (sz.cx + sc(18, dpi), sz.cy + sc(10, dpi));
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let area = if GetMonitorInfoW(MonitorFromRect(&br, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() { mi.rcWork } else { lay.client };
    let w = w.min(area.right - area.left);
    let x = if matches!(cand, TipCand::Row(_)) {
        let mut cp = POINT::default();
        let _ = GetCursorPos(&mut cp);
        (cp.x + sc(14, dpi)).clamp(area.left, (area.right - w).max(area.left))
    } else {
        ((br.left + br.right) / 2 - w / 2).clamp(area.left, (area.right - w).max(area.left))
    };
    let below = br.bottom + sc(6, dpi);
    let y = if below + h <= area.bottom { below } else { br.top - h - sc(6, dpi) };
    TIP_TEXT.with(|c| *c.borrow_mut() = txt);
    let _ = SetWindowPos(s.tip, HWND_TOP, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let _ = InvalidateRect(s.tip, None, false);
    TIP_SHOWN.with(|c| c.set(true));
}

unsafe fn paint_tip(hdc: HDC, rc: RECT, s: &St) {
    let th = theme(s.dark);
    fill_rect(hdc, &rc, rgb(110, 110, 110));
    fill_rect(hdc, &rect(rc.left + 1, rc.top + 1, rc.right - 1, rc.bottom - 1), th.bg);
    let font = mkfont(sc(12, s.dpi), 400);
    let txt = TIP_TEXT.with(|c| c.borrow().clone());
    draw_text(hdc, font, &txt, &rc, th.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let s = get();
            paint_buffered(hwnd, |hdc, rc| paint_tip(hdc, rc, &s));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 창 프로시저: 영상 위 입력 받이(shield)

/// 바/입력 받이를 클릭했을 때 메인 창을 맨 앞으로 가져온다
unsafe fn activate_main_on_click() -> LRESULT {
    let main = get().main;
    if !main.0.is_null() && !get().modal {
        if IsIconic(main).as_bool() {
            let _ = ShowWindow(main, SW_RESTORE);
        }
        if GetForegroundWindow() != main {
            let _ = SetForegroundWindow(main);
        }
    }
    LRESULT(MA_NOACTIVATE as isize)
}

unsafe extern "system" fn shield_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => activate_main_on_click(),
        WM_SETCURSOR => {
            let s = get();
            if s.cursor_hidden {
                SetCursor(HCURSOR::default());
                return LRESULT(1);
            }
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let c = s.lay.client;
            let dir = if s.fullscreen || IsZoomed(s.main).as_bool() {
                0
            } else {
                no_right_dir(ctl_edge_dir(pt.x - c.left, pt.y - c.top, c.right - c.left, c.bottom - c.top, edge_px(s.dpi)), s.list_open)
            };
            set_edge_cursor(dir);
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            poke();
            let (x, y) = (lo(lparam), hi(lparam));
            let (c, v) = (s.lay.client, s.lay.video);
            if !s.fullscreen && !IsZoomed(s.main).as_bool() {
                let (cx, cy) = (x + v.left - c.left, y + v.top - c.top);
                let dir = no_right_dir(ctl_edge_dir(cx, cy, c.right - c.left, c.bottom - c.top, edge_px(s.dpi)), s.list_open);
                if dir != 0 {
                    let _ = ReleaseCapture();
                    SendMessageW(s.main, WM_SYSCOMMAND, WPARAM(0xF000 + dir as usize), LPARAM(0));
                    return LRESULT(0);
                }
            }
            st(|s| {
                s.shield_down = true;
                s.shield_moved = false;
                s.down_x = x;
                s.down_y = y;
            });
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let s = get();
            if s.shield_down && !s.shield_moved && !s.fullscreen && !IsZoomed(s.main).as_bool() {
                let (x, y) = (lo(lparam), hi(lparam));
                let t = sc(5, s.dpi);
                if (x - s.down_x).abs() >= t || (y - s.down_y).abs() >= t {
                    st(|s| {
                        s.shield_down = false;
                        s.shield_moved = true;
                    });
                    let _ = ReleaseCapture();
                    begin_window_drag(s.main);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let s = get();
            if s.shield_down {
                let _ = ReleaseCapture();
                st(|s| s.shield_down = false);
                if cfg().pic[Q_CLICK] == 1 && !s.modal && !s.idle {
                    toggle_pause();
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            let _ = ReleaseCapture();
            st(|s| s.shield_down = false);
            let c = cfg();
            if s.idle {
                open_file_dialog(s.main);
            } else {
                // 첫 번째 클릭이 일시정지를 바꿨다면 먼저 되돌린다
                if c.pic[Q_CLICK] == 1 {
                    toggle_pause();
                }
                match c.pic[Q_DBLCLICK] {
                    1 => toggle_pause(),
                    2 => {}
                    _ => toggle_fullscreen(s.main),
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !get().modal {
                show_context_menu(get().main);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !get().modal {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                match cfg().pic[Q_WHEEL] {
                    1 => {
                        let step = cfg().play.seek_key as f64;
                        seek_rel(if delta > 0 { step } else { -step });
                    }
                    2 => {}
                    _ => change_volume(get().vol + if delta > 0 { vol_step() } else { -vol_step() }),
                }
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            handle_drop(get().main, wparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 창 프로시저: 상단 타이틀 바

unsafe extern "system" fn top_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => activate_main_on_click(),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            top_present(hwnd, true);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let s = get();
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let t = s.lay.top;
            let dir = if s.fullscreen || IsZoomed(s.main).as_bool() {
                0
            } else {
                let d = edge_dir(pt.x - t.left, pt.y - t.top, t.right - t.left, t.bottom - t.top, edge_px(s.dpi));
                if d == 6 || d == 7 || d == 8 { 0 } else { d }
            };
            set_edge_cursor(dir);
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            let (x, y) = (lo(lparam), hi(lparam));
            let w = s.lay.top.right - s.lay.top.left;
            let h = s.lay.top.bottom - s.lay.top.top;
            let item = hit_top(x, y, w, s.dpi);
            // 창 가장자리·모서리의 크기 조절은 버튼보다 먼저 본다(오른쪽 위 모서리는 닫기 버튼과 겹친다)
            if !s.fullscreen && !IsZoomed(s.main).as_bool() {
                let d = edge_dir(x, y, w, h, edge_px(s.dpi));
                if d != 0 && d != 6 && d != 7 && d != 8 {
                    let _ = ReleaseCapture();
                    SendMessageW(s.main, WM_SYSCOMMAND, WPARAM(0xF000 + d as usize), LPARAM(0));
                    return LRESULT(0);
                }
            }
            if item == Item::Drag {
                let _ = ReleaseCapture();
                if s.fullscreen {
                    return LRESULT(0);
                }
                begin_window_drag(s.main);
            } else {
                st(|s| s.pressed = item);
                SetCapture(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let s = get();
            let w = s.lay.top.right - s.lay.top.left;
            let h = s.lay.top.bottom - s.lay.top.top;
            let (x, y) = (lo(lparam), hi(lparam));
            if hit_top(x, y, w, s.dpi) == Item::Drag && edge_dir(x, y, w, h, edge_px(s.dpi)) == 0 {
                toggle_maximize(s.main);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let s = get();
            if s.pressed != Item::None {
                let _ = ReleaseCapture();
                let w = s.lay.top.right - s.lay.top.left;
                let item = hit_top(lo(lparam), hi(lparam), w, s.dpi);
                let pressed = s.pressed;
                st(|s| s.pressed = Item::None);
                let _ = InvalidateRect(hwnd, None, false);
                if item == pressed {
                    match pressed {
                        Item::Min => {
                            SendMessageW(s.main, WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
                        }
                        Item::Max => toggle_maximize(s.main),
                        Item::Full => toggle_fullscreen(s.main),
                        Item::Close => {
                            let _ = PostMessageW(s.main, WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            handle_drop(get().main, wparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 창 프로시저: 하단 컨트롤 바

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => activate_main_on_click(),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            ctl_present(hwnd, true);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // 컨트롤 바는 영상 위에 떠 있는 카드라 가장자리 크기 조절은 영상 입력 받이(shield)가 맡는다
            SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default());
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            poke();
            let (x, y) = (lo(lparam), hi(lparam));
            if in_rect(&TOTAL_HIT.with(|c| c.get()), x, y) {
                TIME_REMAIN.with(|c| c.set(!c.get()));
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            let w = s.lay.ctl.right - s.lay.ctl.left;
            let item = hit_ctl(x, y, w, s.dpi);
            match item {
                Item::Seek if s.dur > 0.0 => {
                    let f = seek_frac(x, w, s.dpi);
                    st(|s| {
                        s.drag = Item::Seek;
                        s.drag_frac = f;
                        s.hover_x = x;
                        s.last_seek = Instant::now();
                    });
                    seek_abs(f * s.dur, true);
                    SetCapture(hwnd);
                }
                Item::Vol => {
                    st(|s| s.drag = Item::Vol);
                    change_volume(vol_from_x(x, w, s.dpi));
                    SetCapture(hwnd);
                }
                Item::None | Item::Seek => {}
                _ => {
                    st(|s| s.pressed = item);
                    SetCapture(hwnd);
                }
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let s = get();
            let (x, _y) = (lo(lparam), hi(lparam));
            let w = s.lay.ctl.right - s.lay.ctl.left;
            if s.drag == Item::Seek {
                let f = seek_frac(x, w, s.dpi);
                let due = Instant::now().duration_since(s.last_seek) >= Duration::from_millis(60);
                st(|s| {
                    s.drag_frac = f;
                    s.hover_x = x;
                    if due {
                        s.last_seek = Instant::now();
                    }
                });
                if due {
                    seek_abs(f * s.dur, true);
                }
            } else if s.drag == Item::Vol {
                change_volume(vol_from_x(x, w, s.dpi));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let s = get();
            let (x, y) = (lo(lparam), hi(lparam));
            let w = s.lay.ctl.right - s.lay.ctl.left;
            if s.drag != Item::None || s.pressed != Item::None {
                let _ = ReleaseCapture();
            }
            if s.drag == Item::Seek {
                seek_abs(s.drag_frac * s.dur, false);
                st(|s| {
                    s.pos = s.drag_frac * s.dur;
                    s.drag = Item::None;
                });
            } else if s.drag == Item::Vol {
                st(|s| s.drag = Item::None);
            }
            if s.pressed != Item::None {
                let item = hit_ctl(x, y, w, s.dpi);
                let pressed = s.pressed;
                st(|s| s.pressed = Item::None);
                if item == pressed {
                    ctl_action(s.main, pressed, false);
                }
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let s = get();
            let w = s.lay.ctl.right - s.lay.ctl.left;
            let item = hit_ctl(lo(lparam), hi(lparam), w, s.dpi);
            if matches!(item, Item::Speed | Item::Aspect) {
                ctl_action(s.main, item, true);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !get().modal {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                change_volume(get().vol + if delta > 0 { vol_step() } else { -vol_step() });
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            handle_drop(get().main, wparam);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 재생 목록 패널 (컨트롤 바의 "재생 목록" 버튼 → 창 오른쪽이 넓어지며 나타난다)

fn list_w(dpi: u32) -> i32 {
    sc(300, dpi)
}
fn list_head_h(dpi: u32) -> i32 {
    sc(66, dpi)
}
fn list_row_h(dpi: u32) -> i32 {
    sc(22, dpi)
}
fn list_foot_h(dpi: u32) -> i32 {
    sc(36, dpi)
}
fn list_view_h(h: i32, dpi: u32) -> i32 {
    (h - list_head_h(dpi) - list_foot_h(dpi)).max(1)
}
fn list_max_scroll(n: usize, h: i32, dpi: u32) -> i32 {
    (n as i32 * list_row_h(dpi) - list_view_h(h, dpi)).max(0)
}

/// 패널 아래쪽 도구 줄의 버튼들
#[derive(Clone, Copy, PartialEq)]
enum ListTool {
    Up,
    Down,
    AddFile,
    AddDir,
    Delete,
    Sort,
    DeleteAll,
}

#[derive(Clone, Copy, PartialEq)]
enum ListHit {
    None,
    Close,
    Tab(usize),
    AddTab,
    Scroll(bool),
    Bar,
    Row(usize),
    Remove(usize),
    Tool(ListTool),
}

fn list_tool_rects(w: i32, h: i32, dpi: u32) -> [(ListTool, RECT); 7] {
    let foot = list_foot_h(dpi);
    let (bw, bh) = (sc(33, dpi), sc(29, dpi));
    let y0 = h - foot + (foot - bh) / 2;
    let (gap, grp) = (0, sc(4, dpi));
    let seq = [ListTool::Up, ListTool::Down, ListTool::AddFile, ListTool::AddDir, ListTool::Sort];
    let mut out = [(ListTool::Up, rect(0, 0, 0, 0)); 7];
    let mut x = sc(8, dpi);
    for (k, tl) in seq.iter().enumerate() {
        out[k] = (*tl, rect(x, y0, x + bw, y0 + bh));
        x += bw + if k == 1 || k == 3 { grp } else { gap };
    }
    let rx = w - sc(8, dpi) - bw;
    out[5] = (ListTool::Delete, rect(rx - bw, y0, rx, y0 + bh));
    out[6] = (ListTool::DeleteAll, rect(rx, y0, rx + bw, y0 + bh));
    out
}

struct ListData {
    names: Vec<String>,
    paths: Vec<String>, // names 와 같은 순서의 파일 경로(길이 조회용)
    pos: i64,
    key: (i64, i64), // (항목 수, 재생 중인 번호) - 바뀌었는지 확인용
}

thread_local! {
    static LIST_DATA: RefCell<ListData> = RefCell::new(ListData { names: Vec::new(), paths: Vec::new(), pos: -1, key: (-1, -2) });
    static LIST_SCROLL: Cell<i32> = const { Cell::new(0) };
    static LIST_DURV: Cell<u64> = const { Cell::new(0) };
    static LIST_DUR_SAVE: Cell<bool> = const { Cell::new(false) };
    static LIST_HOVER: Cell<i32> = const { Cell::new(-1) };
    static LIST_SEL: Cell<i32> = const { Cell::new(-1) };
    static LIST_DRAG: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// 마우스 왼쪽 버튼을 누른 채로 있는 닫기(x)/항목 삭제(x) 버튼: -1 없음, -2 닫기, 0 이상은 삭제할 항목 번호
    static LIST_PRESS: Cell<i64> = const { Cell::new(-1) };
    /// 탭을 더블클릭했다: 버튼을 뗄 때 선택이 아니라 이름 변경을 한다
    static LIST_RENAME: Cell<bool> = const { Cell::new(false) };
    /// 재생 목록 창의 페이드 값(0~255)
    static LIST_ALPHA: Cell<u8> = const { Cell::new(255) };
    static LIST_DIRTY: Cell<bool> = const { Cell::new(true) };
    static LIST_FOLLOW: Cell<bool> = const { Cell::new(true) };
    static LIST_SELVIS: Cell<bool> = const { Cell::new(false) };
    static LIST_TOOL_HOT: Cell<i32> = const { Cell::new(-1) };
    /// 마우스가 올라가 있는 x 버튼: -1 없음, -2 머리글의 닫기(x), 0 이상은 그 줄의 삭제(x)
    static LIST_X_HOT: Cell<i32> = const { Cell::new(-1) };
    /// 마우스가 올라가 있는 머리글 버튼: -1 없음, -2 "+" 버튼, -3/-4 탭 왼쪽/오른쪽 이동 버튼, 0 이상은 그 번호의 탭
    static LIST_TAB_HOT: Cell<i32> = const { Cell::new(-1) };
}

/// 재생 목록 패널이 열려 있으면 오른쪽 가장자리는 창 가장자리가 아니므로(패널이 맡는다) 오른쪽 크기 조절은 뺀다
fn no_right_dir(dir: u32, _list_open: bool) -> u32 {
    dir
}

fn list_set_scroll(v: i32, n: usize, h: i32, dpi: u32) {
    let m = list_max_scroll(n, h, dpi);
    LIST_SCROLL.with(|c| c.set(v.clamp(0, m)));
}

/// 스크롤바 손잡이(패널 클라이언트 좌표)
fn list_thumb_rect(n: usize, w: i32, h: i32, dpi: u32, scroll: i32) -> Option<RECT> {
    let max = list_max_scroll(n, h, dpi);
    if max <= 0 {
        return None;
    }
    let view = list_view_h(h, dpi);
    let total = (n as i64 * list_row_h(dpi) as i64).max(1);
    let thh = ((view as i64 * view as i64 / total) as i32).max(sc(28, dpi)).min(view);
    let track = (view - thh).max(1);
    let ty = list_head_h(dpi) + (track as i64 * scroll.clamp(0, max) as i64 / max as i64) as i32;
    Some(rect(w - sc(8, dpi), ty, w - sc(2, dpi), ty + thh))
}

fn list_hit(x: i32, y: i32, w: i32, h: i32, dpi: u32, n: usize, scroll: i32) -> ListHit {
    let head = list_head_h(dpi);
    if y < 0 || y >= h {
        return ListHit::None;
    }
    if y < head {
        if y < sc(36, dpi) {
            return if x >= w - sc(38, dpi) { ListHit::Close } else { ListHit::None };
        }
        let (v, plus) = tabs::rects(w, dpi);
        if in_rect(&plus, x, y) {
            return ListHit::AddTab;
        }
        if let Some(a) = tabs::arrows(w, dpi) {
            if let Some(k) = a.iter().position(|(r, _)| in_rect(r, x, y)) {
                return ListHit::Scroll(k == 0);
            }
        }
        if let Some((i, _)) = v.iter().find(|(_, r)| in_rect(r, x, y)) {
            return ListHit::Tab(*i);
        }
        return ListHit::None;
    }
    if y >= h - list_foot_h(dpi) {
        for (tl, r) in list_tool_rects(w, h, dpi) {
            if in_rect(&r, x, y) {
                return ListHit::Tool(tl);
            }
        }
        return ListHit::None;
    }
    let bar = list_thumb_rect(n, w, h, dpi, scroll).is_some();
    if bar && x >= w - sc(10, dpi) {
        return ListHit::Bar;
    }
    let i = (y - head + scroll) / list_row_h(dpi);
    if i < 0 || i as usize >= n {
        return ListHit::None;
    }
    let right = w - if bar { sc(10, dpi) } else { sc(4, dpi) };
    if x >= right - sc(30, dpi) && x < right {
        return ListHit::Remove(i as usize);
    }
    ListHit::Row(i as usize)
}

/// mpv 의 재생 목록이 바뀌었으면 다시 읽어 온다
fn list_refresh() -> bool {
    if !tabs::viewing_play() {
        if !LIST_DIRTY.with(|c| c.replace(false)) {
            return false;
        }
        let paths = tabs::view_files();
        let names = paths
            .iter()
            .map(|f| {
                ytdl::known_title(f).unwrap_or_else(|| {
                    if ytdl::is_url(f) {
                        ytdl::display_name(f)
                    } else {
                        Path::new(f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.clone())
                    }
                })
            })
            .collect();
        save_cfg(&cfg());
        dur_request(&paths.iter().filter(|p| !ytdl::is_url(p)).cloned().collect::<Vec<_>>());
        let key = (paths.len() as i64, -1);
        LIST_DATA.with(|d| *d.borrow_mut() = ListData { names, paths, pos: -1, key });
        return true;
    }
    let (plc, pos) = with_mpv_r(|m| {
        (
            m.get_property::<i64>("playlist/count").unwrap_or(0),
            m.get_property::<i64>("playlist-pos").unwrap_or(-1),
        )
    })
    .unwrap_or((0, -1));
    let dirty = LIST_DIRTY.with(|c| c.replace(false));
    let (old_count, old_pos) = LIST_DATA.with(|d| {
        let d = d.borrow();
        (d.key.0, d.key.1)
    });
    if !dirty && old_count == plc && old_pos == pos {
        return false;
    }
    if dirty || old_count != plc {
        save_playlist();
        let (names, p) = playlist_items();
        let paths = playlist_paths();
        let local: Vec<String> = paths.iter().filter(|p| !ytdl::is_url(p)).cloned().collect();
        dur_request(&local);
        LIST_DATA.with(|d| {
            let mut d = d.borrow_mut();
            d.names = names;
            d.paths = paths;
            d.pos = p;
            d.key = (plc, pos);
        });
    } else {
        LIST_DATA.with(|d| {
            let mut d = d.borrow_mut();
            d.pos = pos;
            d.key = (plc, pos);
        });
    }
    if old_pos != pos {
        LIST_FOLLOW.with(|c| c.set(true));
    }
    true
}

/// 선택한 항목을 한 칸 위(-1)/아래(+1)로 옮긴다
fn list_move_sel(dir: i32) {
    let n = LIST_DATA.with(|d| d.borrow().names.len()) as i32;
    let sel = LIST_SEL.with(|c| c.get());
    let to = sel + dir;
    if sel < 0 || sel >= n || to < 0 || to >= n {
        return;
    }
    let target = if dir > 0 { to + 1 } else { to };
    tabs::cmd("playlist-move", &[&sel.to_string(), &target.to_string()]);
    LIST_SEL.with(|c| c.set(to));
    LIST_SELVIS.with(|c| c.set(true));
    LIST_DIRTY.with(|c| c.set(true));
}

/// 파일들을 재생 목록 끝에 붙인다
fn list_append(files: Vec<String>) {
    if files.is_empty() {
        return;
    }
    for f in &files {
        tabs::cmd("loadfile", &[f.as_str(), "append"]);
    }
    LIST_DIRTY.with(|c| c.set(true));
    poke();
}

fn list_add_files() {
    let main = get().main;
    st(|s| s.modal = true);
    let paths = unsafe { show_open_dialog(main, false) };
    st(|s| s.modal = false);
    poke();
    list_append(paths);
}

/// 폴더 고르기: 열기 창에서 폴더로 이동한 뒤 [열기]를 누르면 그 폴더를 돌려준다
unsafe fn pick_list_folder(owner: HWND) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let dummy: Vec<u16> = "여기를 추가".encode_utf16().collect();
    buf[..dummy.len()].copy_from_slice(&dummy);
    let filter: Vec<u16> = "폴더\0*.folder-select\0\0".encode_utf16().collect();
    let title: Vec<u16> = "추가할 폴더로 이동한 뒤 [열기]를 누르세요\0".encode_utf16().collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    st(|s| s.modal = true);
    let ok = GetOpenFileNameW(&mut ofn).as_bool();
    st(|s| s.modal = false);
    poke();
    if !ok {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    p.parent().map(|d| d.to_string_lossy().into_owned()).filter(|d| !d.is_empty())
}

fn list_add_folder() {
    let main = get().main;
    if let Some(d) = unsafe { pick_list_folder(main) } {
        let v = list_videos(Path::new(&d));
        if v.is_empty() {
            osd("이 폴더에는 재생할 영상이 없습니다");
        } else {
            list_append(v);
        }
    }
}

/// 재생 목록 순서를 정렬한다(재생은 끊기지 않는다)
fn list_sort(mode: u32) {
    let files = tabs::view_files();
    let n = files.len();
    if n < 2 {
        return;
    }
    let key = |i: usize| -> String {
        Path::new(&files[i]).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| files[i].clone())
    };
    let mut order: Vec<usize> = (0..n).collect();
    match mode {
        1 => order.sort_by(|&a, &b| natural_cmp(&key(a), &key(b))),
        2 => order.sort_by(|&a, &b| natural_cmp(&key(b), &key(a))),
        3 => {
            let mut x: u64 = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(88172645463325252)
                | 1;
            for i in (1..n).rev() {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let j = (x % (i as u64 + 1)) as usize;
                order.swap(i, j);
            }
        }
        4 => order.reverse(),
        5 | 6 => {
            let times: Vec<Option<std::time::SystemTime>> = files.iter().map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok()).collect();
            order.sort_by(|&a, &b| {
                let by_date = match (times[a], times[b]) {
                    (Some(x), Some(y)) => if mode == 5 { x.cmp(&y) } else { y.cmp(&x) },
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                };
                by_date.then_with(|| natural_cmp(&key(a), &key(b)))
            });
        }
        _ => return,
    }
    let mut cur: Vec<usize> = (0..n).collect();
    for tpos in 0..n {
        let j = cur.iter().position(|&v| v == order[tpos]).unwrap_or(tpos);
        if j != tpos {
            tabs::cmd("playlist-move", &[&j.to_string(), &tpos.to_string()]);
            let v = cur.remove(j);
            cur.insert(tpos, v);
        }
    }
    LIST_SEL.with(|c| c.set(-1));
    LIST_DIRTY.with(|c| c.set(true));
    LIST_FOLLOW.with(|c| c.set(true));
}

fn list_sort_menu() {
    unsafe {
        let main = get().main;
        let Ok(menu) = CreatePopupMenu() else { return };
        for (id, text) in [(1usize, "파일명 순"), (2, "파일명 역순"), (0, ""), (5, "날짜 순 (오래된 것부터)"), (6, "날짜 역순 (최신 것부터)"), (0, ""), (3, "무작위로 섞기"), (4, "순서 뒤집기")] {
            if id == 0 {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            } else {
                let _ = AppendMenuW(menu, MF_STRING, id, &HSTRING::from(text));
            }
        }
        st(|s| s.menu_open = true);
        let _ = SetForegroundWindow(main);
        let s = get();
        let r = s.lay.list;
        let button = list_tool_rects(r.right - r.left, r.bottom - r.top, s.dpi).into_iter().find(|(t, _)| *t == ListTool::Sort).map(|(_, b)| b);
        let mut pt = POINT::default();
        match button {
            Some(b) => pt = POINT { x: r.left + b.left, y: r.top + b.top },
            None => {
                let _ = GetCursorPos(&mut pt);
            }
        }
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, main, None).0;
        st(|s| s.menu_open = false);
        poke();
        let _ = DestroyMenu(menu);
        if let Some(b) = button {
            for message in [WM_LBUTTONDOWN, WM_LBUTTONDBLCLK] {
                let mut m = MSG::default();
                if PeekMessageW(&mut m, s.list, message, message, PM_NOREMOVE).as_bool() && in_rect(&b, lo(m.lParam), hi(m.lParam)) {
                    let _ = PeekMessageW(&mut m, s.list, message, message, PM_REMOVE);
                }
            }
        }
        if cmd > 0 {
            list_sort(cmd as u32);
        }
    }
}

fn list_tool_action(tl: ListTool) {
    match tl {
        ListTool::Up => list_move_sel(-1),
        ListTool::Down => list_move_sel(1),
        ListTool::AddFile => list_add_files(),
        ListTool::AddDir => list_add_folder(),
        ListTool::Delete => {
            let sel = LIST_SEL.with(|c| c.get());
            if sel >= 0 {
                list_remove_sel(sel as usize);
            }
        }
        ListTool::Sort => list_sort_menu(),
        ListTool::DeleteAll => list_remove_all(),
    }
    unsafe {
        let s = get();
        if !s.list.0.is_null() {
            list_present(s.list);
        }
    }
}

/// 보고 있는 탭의 목록을 모두 지운다(탭과 실제 파일은 남는다)
fn list_remove_all() {
    let main = get().main;
    if !unsafe { settings::confirm(main, "목록에서 모두 제거", "이 재생 목록의 항목을 모두 제거할까요?\n실제 파일은 삭제되지 않습니다.", "제거", "취소") } {
        return;
    }
    tabs::clear_view();
    LIST_SEL.with(|c| c.set(-1));
    LIST_SCROLL.with(|c| c.set(0));
    LIST_DIRTY.with(|c| c.set(true));
    poke();
}

fn list_scroll_to(idx: i32, n: usize, h: i32, dpi: u32) {
    if idx < 0 {
        return;
    }
    let rh = list_row_h(dpi);
    let view = list_view_h(h, dpi);
    let top = idx * rh;
    let mut cur = LIST_SCROLL.with(|c| c.get());
    if top < cur {
        cur = top;
    } else if top + rh > cur + view {
        cur = top + rh - view;
    }
    list_set_scroll(cur, n, h, dpi);
}

/// 선택한 항목을 지우고, 그 자리에 오게 된 항목(마지막이었으면 새 마지막 항목)을 자동으로 선택한다
fn list_remove_sel(i: usize) {
    let n = LIST_DATA.with(|d| d.borrow().names.len());
    list_remove(i);
    let new_n = n.saturating_sub(1);
    let next = if new_n == 0 { -1 } else { i.min(new_n - 1) as i32 };
    LIST_SEL.with(|c| c.set(next));
    LIST_SELVIS.with(|c| c.set(next >= 0));
}

fn list_remove(i: usize) {
    tabs::cmd("playlist-remove", &[&i.to_string()]);
    LIST_DIRTY.with(|c| c.set(true));
    LIST_SEL.with(|c| c.set(-1));
    unsafe {
        let s = get();
        if !s.list.0.is_null() {
            list_present(s.list);
        }
    }
}

/// 타이머 틱마다: 창 안에 뜬 재생 목록 창의 자동 숨김
unsafe fn list_hide_tick(under: HWND, pt: POINT, ours: bool, now: Instant) {
    let s = get();
    let lay = s.lay;
    if s.list.0.is_null() || !s.list_open || lay.list.right <= lay.list.left {
        return;
    }
    let cc = cfg();
    let mut a = 1.0f32;
    let pinned = s.idle && !cc.hide_idle;
    if cc.pic[Q_LIST_HIDE] != 0 && cc.pic[Q_LIST_POS] != 1 && !lay.list_ext && !pinned {
        let hide_ms = Duration::from_millis(CTL_HIDE_MS[(cc.pic[Q_CTL_HIDE].max(0) as usize).min(CTL_HIDE_MS.len() - 1)]);
        let over = if s.fullscreen {
            ours && pt.x >= lay.list.left && pt.x < lay.list.right && pt.y >= lay.list.top && pt.y < lay.list.bottom
        } else {
            under == s.list
        };
        let held = s.menu_open || s.modal || LIST_DRAG.with(|c| c.get()).is_some() || LIST_PRESS.with(|c| c.get()) != -1;
        if over || held {
            st(|v| v.list_seen = now);
        }
        let mut want = over || held || now.duration_since(get().list_seen) < hide_ms;
        if !s.fullscreen {
            want = want
                || (!s.idle && s.paused && cc.pic[Q_CTL_PAUSE] != 0)
                || under == s.top
                || under == s.ctl
                || s.drag != Item::None
                || s.pressed != Item::None
                || s.sizing
                || now.duration_since(s.mouse_at) < hide_ms;
        }
        a = if want {
            (s.list_alpha + 0.5).min(1.0)
        } else if s.fullscreen {
            0.0
        } else {
            (s.list_alpha - 0.2).max(0.0)
        };
    }
    st(|v| v.list_alpha = a);
    let a8 = (a * 255.0) as u8;
    let prev = LIST_ALPHA.with(|c| c.replace(a8));
    let visible = IsWindowVisible(s.list).as_bool();
    if a8 == 0 {
        if visible {
            let _ = ShowWindow(s.list, SW_HIDE);
        }
    } else if !visible {
        place_bar(s.list, &lay.list, true);
        list_present(s.list);
        let _ = ShowWindow(s.list, SW_SHOWNOACTIVATE);
        fix_zorder();
    } else if a8 != prev {
        list_present(s.list);
    }
}

/// 타이머 틱마다: 목록 갱신, 재생 중인 항목으로 스크롤, 마우스 아래 줄 표시
unsafe fn list_tick(under: HWND, pt: POINT) {
    let s = get();
    if s.list.0.is_null() || !s.list_open {
        return;
    }
    let r = s.lay.list;
    if r.right <= r.left {
        return;
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut dirty = list_refresh();
    if s.dur > 0.0 {
        let cur = LIST_DATA.with(|d| {
            let d = d.borrow();
            if d.pos >= 0 { d.paths.get(d.pos as usize).cloned() } else { None }
        });
        if let Some(p) = cur {
            dur_note(&p, s.dur);
        }
    }
    let dv = dur_version();
    if LIST_DURV.with(|c| c.replace(dv)) != dv {
        dirty = true;
        LIST_DUR_SAVE.with(|c| c.set(true));
    }
    if LIST_DUR_SAVE.with(|c| c.get()) && dur_idle() {
        LIST_DUR_SAVE.with(|c| c.set(false));
        save_cfg(&cfg());
    }
    let n = LIST_DATA.with(|d| d.borrow().names.len());
    if LIST_FOLLOW.with(|c| c.replace(false)) {
        let pos = LIST_DATA.with(|d| d.borrow().pos);
        list_scroll_to(pos as i32, n, h, s.dpi);
        dirty = true;
    }
    if LIST_SELVIS.with(|c| c.replace(false)) {
        list_scroll_to(LIST_SEL.with(|c| c.get()), n, h, s.dpi);
        dirty = true;
    }
    let hit = if under == s.list {
        let cur = LIST_SCROLL.with(|c| c.get());
        list_hit(pt.x - r.left, pt.y - r.top, w, h, s.dpi, n, cur)
    } else {
        ListHit::None
    };
    let hv = match hit {
        ListHit::Row(i) | ListHit::Remove(i) => i as i32,
        _ => -1,
    };
    let tv = match hit {
        ListHit::Tool(tl) => tl as i32,
        _ => -1,
    };
    if hv != LIST_HOVER.with(|c| c.get()) {
        LIST_HOVER.with(|c| c.set(hv));
        dirty = true;
    }
    if tv != LIST_TOOL_HOT.with(|c| c.get()) {
        LIST_TOOL_HOT.with(|c| c.set(tv));
        dirty = true;
    }
    let xv = match hit {
        ListHit::Close => -2,
        ListHit::Remove(i) => i as i32,
        _ => -1,
    };
    let th = match hit {
        ListHit::AddTab => -2,
        ListHit::Scroll(left) => if left { -3 } else { -4 },
        ListHit::Tab(i) => i as i32,
        _ => -1,
    };
    if th != LIST_TAB_HOT.with(|c| c.get()) {
        LIST_TAB_HOT.with(|c| c.set(th));
        dirty = true;
    }
    if xv != LIST_X_HOT.with(|c| c.get()) {
        LIST_X_HOT.with(|c| c.set(xv));
        dirty = true;
    }
    if dirty {
        list_present(s.list);
    }
}

/// "항상 창 오른쪽"일 때: 창 오른쪽에 재생 목록이 들어갈 자리가 모자라면 창을 모자란 만큼 왼쪽으로 옮긴다(크기는 그대로)
unsafe fn list_make_room(main: HWND) {
    if cfg().pic[Q_LIST_POS] != 1 || get().fullscreen || IsZoomed(main).as_bool() || IsIconic(main).as_bool() {
        return;
    }
    let dpi = GetDpiForWindow(main).max(96);
    let need_w = sc(2, dpi) + list_w(dpi);
    let mut wr = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetWindowRect(main, &mut wr).is_err() || !GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        return;
    }
    let work = mi.rcWork;
    let over = wr.right + need_w - work.right;
    if over > 0 && (wr.right - wr.left) + need_w <= work.right - work.left {
        let _ = SetWindowPos(main, None, wr.left - over, wr.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 설정창에서 재생 목록 위치를 바꿨을 때: 열려 있는 재생 목록에 바로 반영한다
fn list_pos_changed() {
    let s = get();
    if !s.list_open {
        return;
    }
    unsafe {
        list_make_room(s.main);
        apply_layout(true);
    }
}

/// 재생 목록 카드 열기/닫기
fn toggle_list(main: HWND) {
    let open = !get().list_open;
    unsafe {
        st(|v| {
            v.list_open = open;
            v.list_grew = 0;
            v.list_alpha = 1.0;
            v.list_seen = Instant::now();
        });
        LIST_ALPHA.with(|c| c.set(255));
        if open {
            LIST_DIRTY.with(|c| c.set(true));
            LIST_FOLLOW.with(|c| c.set(true));
            LIST_HOVER.with(|c| c.set(-1));
            LIST_X_HOT.with(|c| c.set(-1));
            LIST_TAB_HOT.with(|c| c.set(-1));
            LIST_SEL.with(|c| c.set(-1));
            list_make_room(main);
        }
        apply_layout(true);
        let s2 = get();
        let _ = InvalidateRect(s2.ctl, None, false);
    }
    poke();
}

/// 도구 줄의 가는 선 글리프 아이콘
unsafe fn draw_list_glyph(hdc: HDC, tl: ListTool, cx: i32, cy: i32, ss: i32, dpi: u32, c: COLORREF) {
    let f = dpi as f32 / 96.0;
    let lw_px = (f.round() as i32).max(1);
    let half = if lw_px % 2 == 1 { ss / 2 } else { 0 };
    let (ox, oy) = (cx * ss + half, cy * ss + half);
    let fg = f * 1.21;
    let p = |x: i32, y: i32| -> (i32, i32) { (ox + ((x as f32 * fg).round() as i32) * ss, oy + ((y as f32 * fg).round() as i32) * ss) };
    let line = |pts: &[(i32, i32)]| {
        let v: Vec<(i32, i32)> = pts.iter().map(|&(x, y)| p(x, y)).collect();
        polyline(hdc, &v, lw_px * ss, c);
    };
    match tl {
        ListTool::Up => line(&[(-3, 1), (0, -2), (3, 1)]),
        ListTool::Down => line(&[(-3, -1), (0, 2), (3, -1)]),
        ListTool::AddFile => {
            line(&[(-3, -4), (1, -4), (3, -2), (3, 4), (-3, 4), (-3, -4)]);
            line(&[(1, -4), (1, -2), (3, -2)]);
            line(&[(-1, 1), (1, 1)]);
            line(&[(0, 0), (0, 2)]);
        }
        ListTool::AddDir => {
            line(&[(-4, -3), (-1, -3), (0, -2), (4, -2), (4, 3), (-4, 3), (-4, -3)]);
            line(&[(-1, 1), (1, 1)]);
            line(&[(0, 0), (0, 2)]);
        }
        ListTool::Delete => {
            line(&[(-4, -3), (4, -3)]);
            line(&[(-1, -3), (-1, -4), (1, -4), (1, -3)]);
            line(&[(-3, -3), (-2, 4), (2, 4), (3, -3)]);
            line(&[(-1, -1), (-1, 2)]);
            line(&[(1, -1), (1, 2)]);
        }
        ListTool::DeleteAll => {
            line(&[(-4, -3), (4, -3)]);
            line(&[(-4, 0), (0, 0)]);
            line(&[(-4, 3), (0, 3)]);
            line(&[(2, 1), (5, 4)]);
            line(&[(5, 1), (2, 4)]);
        }
        ListTool::Sort => {
            line(&[(-4, -3), (4, -3)]);
            line(&[(-4, 0), (2, 0)]);
            line(&[(-4, 3), (0, 3)]);
        }
    }
}

/// 오른쪽을 가리키는 재생 삼각형을 매끄럽게 그린다
unsafe fn draw_play_aa(hdc: HDC, cx: i32, cy: i32, h: i32, c: COLORREF, bg: COLORREF) {
    const SS: i32 = 4;
    let w = (h as f32 * 0.87).round() as i32;
    let pad = 2;
    let (bw, bh) = (w + 2 * pad, h + 2 * pad);
    let (x0, y0) = (cx - w / 2 - pad, cy - h / 2 - pad);
    let big = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, bw * SS, bh * SS);
    let old = SelectObject(big, HGDIOBJ(bmp.0));
    fill_rect(big, &rect(0, 0, bw * SS, bh * SS), bg);
    fill_poly(big, &[(pad * SS, pad * SS), (pad * SS, (pad + h) * SS), ((pad + w) * SS, (pad * SS + (h * SS) / 2))], c);
    SetStretchBltMode(hdc, HALFTONE);
    let _ = SetBrushOrgEx(hdc, 0, 0, None);
    let _ = StretchBlt(hdc, x0, y0, bw, bh, big, 0, 0, bw * SS, bh * SS, SRCCOPY);
    SelectObject(big, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(big);
}

thread_local! {
    static LIST_DIB: RefCell<Option<LayerDib>> = const { RefCell::new(None) };
}

/// 그려 둔 재생 목록 그림에서 바탕만 불투명도 k 로 투명하게 만들고, 둥근 모서리와 1px 테두리를 화소 단위로 계산해(안티앨리어싱)
fn list_compose(dst: &mut [u32], c1: &[u32], c2: Option<&[u32]>, k: f32, w: i32, h: i32, r: i32, head: i32, foot: i32) {
    let n = (w as usize) * (h as usize);
    if dst.len() < n || c1.len() < n {
        return;
    }
    let c2 = c2.filter(|c| c.len() >= n);
    let k = if c2.is_some() { k } else { 1.0 };
    let rf = (r as f32).min(w as f32 / 2.0).min(h as f32 / 2.0).max(1.0);
    let ri = rf.ceil() as i32 + 1;
    let boxed = boxed_skin();
    let body = if boxed { [32f32, 32.0, 32.0] } else { [24f32, 24.0, 24.0] };
    let tb = bar_theme(true).bg.0;
    let band = [(tb & 0xFF) as f32, ((tb >> 8) & 0xFF) as f32, ((tb >> 16) & 0xFF) as f32];
    let edge = if boxed { [0f32, 0.0, 0.0] } else { [78f32, 82.0, 90.0] };
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        let bgc = if y < head || y >= h - foot { band } else { body };
        for x in 0..w {
            let i = (y * w + x) as usize;
            let p = px_f(c1[i]);
            let loss = match c2 {
                Some(c2) => bg_frac(c1[i], c2[i]) * (1.0 - k),
                None => 0.0,
            };
            let mut col = [p[0] - bgc[0] * loss, p[1] - bgc[1] * loss, p[2] - bgc[2] * loss];
            let mut a = 1.0 - loss;
            let near = x < ri || y < ri || x >= w - ri || y >= h - ri;
            let (mut co, mut ci) = (1.0f32, 1.0f32);
            if near {
                let sd = sd_round_box(x as f32 + 0.5, y as f32 + 0.5, wf / 2.0, hf / 2.0, wf / 2.0, hf / 2.0, rf);
                co = (0.5 - sd).clamp(0.0, 1.0);
                ci = (0.5 - (sd + 1.0)).clamp(0.0, 1.0);
            }
            if co <= 0.0 {
                dst[i] = 0;
                continue;
            }
            for c in 0..3 {
                col[c] = edge[c] * (1.0 - ci) + col[c] * ci;
            }
            a = (1.0 - ci) + a * ci;
            dst[i] = pack_pre([col[0] * co, col[1] * co, col[2] * co], a * co);
        }
    }
}

/// 재생 목록 카드 창을 화소별 알파로 화면에 올린다(다시 그려서)
unsafe fn list_present(hwnd: HWND) {
    let s = get();
    let k = if LIST_ON_VIDEO.with(|c| c.get()) { card_k() } else { 1.0 };
    let (head, foot) = (list_head_h(s.dpi), list_foot_h(s.dpi));
    let r = win_radius(s.dpi);
    layer_present(
        &LIST_DIB,
        hwnd,
        true,
        k,
        LIST_ALPHA.with(|c| c.get()),
        &|hdc, rc| paint_list(hdc, rc, &s),
        &|dst, c1, c2, kk, w, h| list_compose(dst, c1, c2, kk, w, h, r, head, foot),
    );
}

/// 재생 목록의 버튼 바탕과 항목 줄의 선택 표시줄: 4배 크기로 그린 뒤 줄여 붙여서(안티앨리어싱) 둥근 모서리와 테두리를 매끄럽게 만든다
unsafe fn list_head_button(hdc: HDC, r: &RECT, rad: i32, fill: COLORREF, edge: COLORREF, bg: COLORREF, dpi: u32, glyph: &dyn Fn(HDC, i32)) {
    const SS: i32 = 4;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let big = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w * SS, h * SS);
    let old = SelectObject(big, HGDIOBJ(bmp.0));
    fill_rect(big, &rect(0, 0, w * SS, h * SS), bg);
    let line = ((dpi as f32 / 96.0).round() as i32).max(1);
    let br = CreateSolidBrush(fill);
    let pen = CreatePen(PS_INSIDEFRAME, line * SS, edge);
    let ob = SelectObject(big, HGDIOBJ(br.0));
    let op = SelectObject(big, HGDIOBJ(pen.0));
    let _ = RoundRect(big, 0, 0, w * SS, h * SS, rad * 2 * SS, rad * 2 * SS);
    SelectObject(big, op);
    SelectObject(big, ob);
    let _ = DeleteObject(HGDIOBJ(pen.0));
    let _ = DeleteObject(HGDIOBJ(br.0));
    glyph(big, SS);
    SetStretchBltMode(hdc, HALFTONE);
    let _ = SetBrushOrgEx(hdc, 0, 0, None);
    let _ = StretchBlt(hdc, r.left, r.top, w, h, big, 0, 0, w * SS, h * SS, SRCCOPY);
    SelectObject(big, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(big);
}

unsafe fn paint_list(hdc: HDC, rc: RECT, s: &St) {
    let th = bar_theme(s.dark);
    let boxed = boxed_skin();
    let body = if boxed { th.bg } else { rgb(24, 24, 24) };
    let dpi = s.dpi;
    let sx = |v: i32| sc(v, dpi);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let line = if boxed { GROOVE_DARK } else { rgb(51, 51, 51) };
    let head = list_head_h(dpi);
    let row_h = list_row_h(dpi);
    let f_head = mkfont(sx(12), 600);
    let f_row = mkfont(sx(13), 400);
    let f_num = mkfont(sx(12), 400);
    let fl = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    fill_rect(hdc, &rc, pbg(body));
    LIST_DATA.with(|d| {
        let d = d.borrow();
        let n = d.names.len();
        let scroll = LIST_SCROLL.with(|c| c.get()).clamp(0, list_max_scroll(n, h, dpi));
        let hover = LIST_HOVER.with(|c| c.get());
        let x_hot = LIST_X_HOT.with(|c| c.get());
        let sel = LIST_SEL.with(|c| c.get());
        if n == 0 {
            draw_text(hdc, f_num, "재생 목록이 비어 있습니다", &rect(0, head + sx(24), w, head + sx(56)), th.sub, fl | DT_CENTER);
            draw_text(hdc, f_num, "파일을 끌어다 놓거나 열기 버튼을 누르세요", &rect(0, head + sx(56), w, head + sx(84)), rgb(120, 120, 120), fl | DT_CENTER);
        } else {
            let saved = SaveDC(hdc);
            let _ = IntersectClipRect(hdc, 0, head, w, h - list_foot_h(dpi));
            let first = (scroll / row_h).max(0) as usize;
            let last = (((scroll + list_view_h(h, dpi)) / row_h).max(0) as usize + 1).min(n);
            let thumb = list_thumb_rect(n, w, h, dpi, scroll);
            let right_pad = if thumb.is_some() { sx(10) } else { sx(4) };
            let lw = sx(2).max(1);
            for i in first..last {
                let y0 = head + i as i32 * row_h - scroll;
                let y1 = y0 + row_h;
                let cy = (y0 + y1) / 2;
                let cur = i as i64 == d.pos;
                let hot = hover == i as i32;
                let picked = sel == i as i32;
                let (hx0, hx1) = (sx(6), w - sx(6));
                let bar = if cur {
                    Some(rgb(32, 48, 74))
                } else if picked {
                    Some(th.press)
                } else if hot {
                    Some(th.hover)
                } else {
                    None
                };
                if let Some(c) = bar {
                    list_head_button(hdc, &rect(hx0, y0 + 1, hx1, y1 - 1), sx(6), c, c, pbg(body), dpi, &|_, _| {});
                }
                if cur {
                    draw_play_aa(hdc, sx(20), cy, (sx(13) as f32 * 0.729).round() as i32, th.accent, rgb(32, 48, 74));
                } else {
                    draw_text(hdc, f_num, &format!("{}", i + 1), &rect(sx(6), y0, sx(34), y1), rgb(130, 130, 130), fl | DT_RIGHT);
                }
                let dur_w = sx(52);
                let rr = if hot { w - right_pad - sx(30) } else { w - right_pad - sx(4) };
                if let Some(ds) = d.paths.get(i).and_then(|p| dur_lookup(p)) {
                    let dc = if cur { rgb(190, 200, 215) } else { rgb(140, 140, 140) };
                    draw_text(hdc, f_num, &fmt_dur(ds), &rect(rr - dur_w, y0, rr, y1), dc, fl | DT_RIGHT);
                }
                let tx1 = rr - dur_w - sx(6);
                let tc = if cur { rgb(255, 255, 255) } else { th.text };
                draw_text(hdc, f_row, &d.names[i], &rect(sx(44), y0, tx1, y1), tc, fl | DT_LEFT | DT_END_ELLIPSIS);
                if hot {
                    let cx = w - right_pad - sx(15);
                    let u = sx(4);
                    let c = if x_hot == i as i32 { rgb(255, 255, 255) } else { th.sub };
                    polyline(hdc, &[(cx - u, cy - u), (cx + u, cy + u)], lw, c);
                    polyline(hdc, &[(cx - u, cy + u), (cx + u, cy - u)], lw, c);
                }
            }
            if let Some(b) = thumb {
                let dragging = LIST_DRAG.with(|c| c.get()).is_some();
                fill_round(hdc, b.left, b.top, b.right, b.bottom, sx(3), if dragging { rgb(130, 130, 130) } else { rgb(85, 85, 85) });
            }
            let _ = RestoreDC(hdc, saved);
        }
        fill_rect(hdc, &rect(0, 0, w, head), pbg(th.bg));
        if boxed {
            fill_rect(hdc, &rect(0, head - 2, w, head - 1), line);
            fill_rect(hdc, &rect(0, head - 1, w, head), GROOVE_LIGHT);
        } else {
            fill_rect(hdc, &rect(0, head - 1, w, head), line);
        }
        let title = if n > 0 { format!("재생 목록  ({n})") } else { String::from("재생 목록") };
        draw_text(hdc, f_head, &title, &rect(sx(14), 0, w - sx(40), sx(36)), th.text, fl | DT_LEFT);
        let (v, plus) = tabs::rects(w, dpi);
        let tab_hot = LIST_TAB_HOT.with(|c| c.get());
        tabs::TABS.with(|t| {
            let t = t.borrow();
            for (i, r) in &v {
                let on = *i == tabs::VIEW.get();
                let hot = tab_hot == *i as i32;
                let bg = match (on, hot) {
                    (true, true) => rgb(46, 68, 104),
                    (true, false) => rgb(32, 48, 74),
                    (false, true) => th.press,
                    (false, false) => th.hover,
                };
                let edge = match (on, hot) {
                    (true, true) => th.accent,
                    (true, false) => rgb(64, 108, 176),
                    (false, true) => rgb(122, 122, 122),
                    (false, false) => rgb(84, 84, 84),
                };
                list_head_button(hdc, r, sx(6), bg, edge, pbg(th.bg), dpi, &|_, _| {});
                let c = if on || hot { rgb(255, 255, 255) } else { th.sub };
                draw_text(hdc, f_num, &t[*i].name, &rect(r.left + sx(5), r.top, r.right - sx(5), r.bottom), c, fl | DT_CENTER | DT_END_ELLIPSIS);
            }
        });
        if let Some(a) = tabs::arrows(w, dpi) {
            for (k, (r, on)) in a.iter().enumerate() {
                let hot = *on && tab_hot == -3 - k as i32;
                let fill = if hot { th.press } else { th.hover };
                let edge = if hot { rgb(122, 122, 122) } else if *on { rgb(84, 84, 84) } else { rgb(66, 66, 66) };
                let c = if *on { th.text } else { rgb(88, 88, 88) };
                list_head_button(hdc, r, sx(5), fill, edge, pbg(th.bg), dpi, &|big, ss| {
                    let (cx, cy, u) = ((r.right - r.left) * ss / 2, (r.bottom - r.top) * ss / 2, sx(3) * ss);
                    let d = if k == 0 { u / 2 } else { -(u / 2) };
                    polyline(big, &[(cx + d, cy - u), (cx - d, cy), (cx + d, cy + u)], sx(2).max(1) * ss * 3 / 4, c);
                });
            }
        }
        let plus_hot = tab_hot == -2;
        let fill = if plus_hot { th.hover } else { pbg(th.bg) };
        list_head_button(hdc, &plus, sx(6), fill, fill, pbg(th.bg), dpi, &|big, ss| {
            let (cx, cy, u) = ((plus.right - plus.left) * ss / 2, (plus.bottom - plus.top) * ss / 2, sx(4) * ss);
            let lw = sx(2).max(1) * ss * 3 / 4;
            polyline(big, &[(cx - u, cy), (cx + u, cy)], lw, th.text);
            polyline(big, &[(cx, cy - u), (cx, cy + u)], lw, th.text);
        });
        let (cx, cy, u) = (w - sx(20), sx(18), sx(4));
        let lw = sx(2).max(1);
        if x_hot == -2 {
            let hs = sx(12);
            list_head_button(hdc, &rect(cx - hs, cy - hs, cx + hs, cy + hs), sx(5), th.hover, th.hover, pbg(th.bg), dpi, &|big, ss| {
                let (m, a) = (hs * ss, u * ss);
                polyline(big, &[(m - a, m - a), (m + a, m + a)], lw * ss * 3 / 4, th.text);
                polyline(big, &[(m - a, m + a), (m + a, m - a)], lw * ss * 3 / 4, th.text);
            });
        } else {
            polyline(hdc, &[(cx - u, cy - u), (cx + u, cy + u)], lw, th.sub);
            polyline(hdc, &[(cx - u, cy + u), (cx + u, cy - u)], lw, th.sub);
        }
        let foot = list_foot_h(dpi);
        let hot_tool = LIST_TOOL_HOT.with(|c| c.get());
        const SS: i32 = 4;
        let big = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w * SS, foot * SS);
        let old = SelectObject(big, HGDIOBJ(bmp.0));
        fill_rect(big, &rect(0, 0, w * SS, foot * SS), pbg(th.bg));
        for (tl, r) in list_tool_rects(w, h, dpi) {
            let enabled = match tl {
                ListTool::Up => sel > 0 && (sel as usize) < n,
                ListTool::Down => sel >= 0 && (sel as usize) + 1 < n,
                ListTool::Delete => sel >= 0 && (sel as usize) < n,
                ListTool::Sort => n >= 2,
                ListTool::DeleteAll => n > 0,
                _ => true,
            };
            let ry = h - foot;
            if enabled && hot_tool == tl as i32 {
                fill_round(big, r.left * SS, (r.top - ry) * SS, r.right * SS - 1, (r.bottom - ry) * SS - 1, sx(4) * SS, th.hover);
            }
            let c = if enabled { th.icon_thin } else { rgb(88, 88, 88) };
            draw_list_glyph(big, tl, (r.left + r.right) / 2, (r.top + r.bottom) / 2 - ry, SS, dpi, c);
        }
        SetStretchBltMode(hdc, HALFTONE);
        let _ = SetBrushOrgEx(hdc, 0, 0, None);
        let _ = StretchBlt(hdc, 0, h - foot, w, foot, big, 0, 0, w * SS, foot * SS, SRCCOPY);
        SelectObject(big, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(big);
        fill_rect(hdc, &rect(0, h - foot, w, h - foot + 1), line);
        if boxed {
            fill_rect(hdc, &rect(0, h - foot + 1, w, h - foot + 2), GROOVE_LIGHT);
        }
    });
    let _ = DeleteObject(HGDIOBJ(f_head.0));
    let _ = DeleteObject(HGDIOBJ(f_row.0));
    let _ = DeleteObject(HGDIOBJ(f_num.0));
}

/// 버튼을 뗄 때 실행하는 것들의 LIST_PRESS 값: -2 닫기(x), 0 이상 항목 삭제(x), -3 "+" 버튼, -4/-5 탭 왼쪽/오른쪽 이동, -100 이하 도구 버튼, -1000 이하 탭
fn list_press_code(hit: ListHit) -> Option<i64> {
    match hit {
        ListHit::Close => Some(-2),
        ListHit::Remove(i) => Some(i as i64),
        ListHit::AddTab => Some(-3),
        ListHit::Scroll(left) => Some(if left { -4 } else { -5 }),
        ListHit::Tool(tl) => Some(-100 - tl as i64),
        ListHit::Tab(i) => Some(-1000 - i as i64),
        _ => None,
    }
}

unsafe extern "system" fn list_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => activate_main_on_click(),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let _ = EndPaint(hwnd, &ps);
            list_present(hwnd);
            LRESULT(0)
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default());
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            poke();
            let (x, y) = (lo(lparam), hi(lparam));
            let r = s.lay.list;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let n = LIST_DATA.with(|d| d.borrow().names.len());
            let cur = LIST_SCROLL.with(|c| c.get());
            LIST_PRESS.with(|c| c.set(-1));
            LIST_RENAME.with(|c| c.set(false));
            let hit = list_hit(x, y, w, h, s.dpi, n, cur);
            if let Some(code) = list_press_code(hit) {
                LIST_PRESS.with(|c| c.set(code));
                SetCapture(hwnd);
                return LRESULT(0);
            }
            match hit {
                ListHit::Row(i) => {
                    LIST_SEL.with(|c| c.set(i as i32));
                    list_present(hwnd);
                }
                ListHit::Bar => {
                    LIST_DRAG.with(|c| c.set(Some((y, cur))));
                    SetCapture(hwnd);
                    list_present(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let s = get();
            if s.modal {
                return LRESULT(0);
            }
            let (x, y) = (lo(lparam), hi(lparam));
            let r = s.lay.list;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let n = LIST_DATA.with(|d| d.borrow().names.len());
            let cur = LIST_SCROLL.with(|c| c.get());
            let hit = list_hit(x, y, w, h, s.dpi, n, cur);
            LIST_PRESS.with(|c| c.set(-1));
            LIST_RENAME.with(|c| c.set(matches!(hit, ListHit::Tab(_))));
            if let Some(code) = list_press_code(hit) {
                LIST_PRESS.with(|c| c.set(code));
                SetCapture(hwnd);
                return LRESULT(0);
            }
            match hit {
                ListHit::Row(i) => {
                    tabs::play(i);
                    LIST_DIRTY.with(|c| c.set(true));
                    LIST_SEL.with(|c| c.set(i as i32));
                    LIST_FOLLOW.with(|c| c.set(true));
                    poke();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let s = get();
            let r = s.lay.list;
            let n = LIST_DATA.with(|d| d.borrow().names.len());
            if !s.modal {
                if let ListHit::Tab(i) = list_hit(lo(lparam), hi(lparam), r.right - r.left, r.bottom - r.top, s.dpi, n, LIST_SCROLL.with(|c| c.get())) {
                    tabs::menu(i);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some((y0, s0)) = LIST_DRAG.with(|c| c.get()) {
                let s = get();
                let r = s.lay.list;
                let h = r.bottom - r.top;
                let n = LIST_DATA.with(|d| d.borrow().names.len());
                let view = list_view_h(h, s.dpi);
                let total = (n as i64 * list_row_h(s.dpi) as i64).max(1);
                let thh = ((view as i64 * view as i64 / total) as i32).max(sc(28, s.dpi)).min(view);
                let track = (view - thh).max(1) as i64;
                let max = list_max_scroll(n, h, s.dpi) as i64;
                let ns = s0 as i64 + (hi(lparam) - y0) as i64 * max / track;
                list_set_scroll(ns as i32, n, h, s.dpi);
                list_present(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if LIST_DRAG.with(|c| c.get()).is_some() {
                let _ = ReleaseCapture();
                LIST_DRAG.with(|c| c.set(None));
                list_present(hwnd);
            }
            let pressed = LIST_PRESS.with(|c| c.replace(-1));
            if pressed != -1 {
                let _ = ReleaseCapture();
                let s = get();
                if !s.modal {
                    let (x, y) = (lo(lparam), hi(lparam));
                    let r = s.lay.list;
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    let n = LIST_DATA.with(|d| d.borrow().names.len());
                    let cur = LIST_SCROLL.with(|c| c.get());
                    let hit = list_hit(x, y, w, h, s.dpi, n, cur);
                    if list_press_code(hit) == Some(pressed) {
                        match hit {
                            ListHit::Close => toggle_list(s.main),
                            ListHit::Remove(i) => list_remove(i),
                            ListHit::AddTab => tabs::add(),
                            ListHit::Scroll(left) => {
                                tabs::wheel(left, w, s.dpi);
                                list_present(hwnd);
                            }
                            ListHit::Tool(tl) => list_tool_action(tl),
                            ListHit::Tab(i) if LIST_RENAME.with(|c| c.replace(false)) => tabs::rename(i),
                            ListHit::Tab(i) => {
                                tabs::select(i);
                                list_refresh();
                                list_present(hwnd);
                            }
                            _ => {}
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !get().modal {
                let s = get();
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16;
                let r = s.lay.list;
                let h = r.bottom - r.top;
                let n = LIST_DATA.with(|d| d.borrow().names.len());
                let step = list_row_h(s.dpi) * 3;
                let cur = LIST_SCROLL.with(|c| c.get());
                let mut pt = POINT { x: lo(lparam), y: hi(lparam) };
                let _ = ScreenToClient(hwnd, &mut pt);
                if pt.y < list_head_h(s.dpi) {
                    tabs::wheel(delta > 0, r.right - r.left, s.dpi);
                } else {
                    list_set_scroll(cur + if delta > 0 { -step } else { step }, n, h, s.dpi);
                }
                list_present(hwnd);
            }
            LRESULT(0)
        }
        WM_DROPFILES => {
            if tabs::VIEW.get() == 0 {
                handle_drop(get().main, wparam);
            } else {
                list_append(dropped_files(wparam).into_iter().flat_map(|p| if Path::new(&p).is_dir() { list_videos(Path::new(&p)) } else if is_ext(&p, SUB_EXTS) { Vec::new() } else { vec![p] }).collect());
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

thread_local! {
    static THUMB_TAIL: Cell<i32> = const { Cell::new(0) }; // 말풍선 꼬리 끝의 가로 위치(창 안 좌표)
    static THUMB_BODY_H: Cell<i32> = const { Cell::new(0) }; // 꼬리를 뺀 말풍선 몸통 높이
    static THUMB_IMG: Cell<bool> = const { Cell::new(false) }; // true: 썸네일 + 시간, false: 시간만
    static THUMB_TIME: RefCell<String> = RefCell::new(String::new());
    static THUMB_GEOM: Cell<(i32, i32, i32, i32)> = const { Cell::new((0, 0, 0, 0)) };
    static THUMB_OPA: Cell<i32> = const { Cell::new(i32::MIN) }; // 마지막으로 합성한 불투명도 설정값(바뀌면 다시 합성한다)
}

/// 미리보기 말풍선의 두꺼운 유리 테두리 두께(썸네일 그림과 말풍선 바깥 사이)
fn thumb_inset(dpi: u32) -> i32 {
    sc(8, dpi)
}

unsafe fn paint_thumb(hdc: HDC, rc: RECT, s: &St) {
    let dpi = s.dpi;
    let sx = |v: i32| sc(v, dpi);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let body_h = THUMB_BODY_H.with(|c| c.get()).clamp(1, h);
    let tx = THUMB_TAIL.with(|c| c.get());
    let frame = theme(true).bg;
    fill_rect(hdc, &rc, frame);
    let inset = thumb_inset(dpi);
    let has_img = THUMB_IMG.with(|c| c.get());
    if has_img {
        let dw = w - 2 * inset;
        let dh = body_h - 2 * inset;
        let _ = thumb_with(s.thumb_key, |iw, ih, data| {
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: iw as i32,
                    biHeight: -(ih as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };
            SetStretchBltMode(hdc, HALFTONE);
            StretchDIBits(
                hdc, inset, inset, dw, dh, 0, 0, iw as i32, ih as i32,
                Some(data.as_ptr() as *const std::ffi::c_void), &bi, DIB_RGB_COLORS, SRCCOPY,
            );
        });
    }
    let f = mkfont(sx(12), 600);
    let label = THUMB_TIME.with(|c| c.borrow().clone());
    if has_img {
        let (pw, ph) = (sx(62), sx(18));
        let px0 = (w - pw) / 2;
        let py1 = body_h - inset - sx(6);
        fill_round(hdc, px0, py1 - ph, px0 + pw, py1, ph / 2, rgb(20, 22, 26));
        draw_text(hdc, f, &label, &rect(px0, py1 - ph, px0 + pw, py1), rgb(240, 240, 240), DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    } else {
        draw_text(hdc, f, &label, &rect(0, 0, w, body_h), rgb(240, 240, 240), DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
    let _ = DeleteObject(HGDIOBJ(f.0));
    let _ = (tx, h);
}

struct ThumbDib {
    bmp: HBITMAP,
    mem: HDC,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

thread_local! {
    static THUMB_DIB: RefCell<Option<ThumbDib>> = const { RefCell::new(None) };
}

/// 둥근 사각형까지의 부호 있는 거리(안쪽이 음수)
fn sd_round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

/// 삼각형까지의 부호 있는 거리(안쪽이 음수)
fn sd_triangle(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let (e0, e1, e2) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]], [a[0] - c[0], a[1] - c[1]]);
    let (v0, v1, v2) = ([p[0] - a[0], p[1] - a[1]], [p[0] - b[0], p[1] - b[1]], [p[0] - c[0], p[1] - c[1]]);
    let seg = |v: [f32; 2], e: [f32; 2]| -> [f32; 2] {
        let t = ((v[0] * e[0] + v[1] * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        [v[0] - e[0] * t, v[1] - e[1] * t]
    };
    let (q0, q1, q2) = (seg(v0, e0), seg(v1, e1), seg(v2, e2));
    let d = |q: [f32; 2]| q[0] * q[0] + q[1] * q[1];
    let s = (e0[0] * e2[1] - e0[1] * e2[0]).signum();
    let cr = |v: [f32; 2], e: [f32; 2]| s * (v[0] * e[1] - v[1] * e[0]);
    let m = d(q0).min(d(q1)).min(d(q2));
    let inside = cr(v0, e0) >= 0.0 && cr(v1, e1) >= 0.0 && cr(v2, e2) >= 0.0;
    let dist = m.sqrt();
    if inside { -dist } else { dist }
}

/// 두 거리 값을 부드럽게 합친다(꼬리와 몸통이 만나는 오목한 부분이 둥글게 이어진다)
fn smooth_union(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// 그려 둔 말풍선 그림(불투명)에 둥근 모서리·꼬리·테두리를 화소 단위로 계산해(안티앨리어싱) premultiplied 알파로 바꿔 쓴다
fn thumb_compose(px: &mut [u32], w: i32, h: i32, body_h: i32, tx: i32, th: i32, rad: i32, inset: i32, has_img: bool, bw: f32, k: f32) {
    let (wf, bhf, hf) = (w as f32, body_h as f32, h as f32);
    let rad = (rad as f32).min(wf / 2.0).min(bhf / 2.0).max(1.0);
    let (a, b, c) = ([tx as f32 - th as f32, bhf - 1.0], [tx as f32 + th as f32, bhf - 1.0], [tx as f32, hf]);
    let bgc = theme(true).bg.0;
    let dist = |p: [f32; 2], q: [f32; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    let (la, lb, lc) = (dist(b, c), dist(a, c), dist(a, b));
    let per = (la + lb + lc).max(1e-3);
    let inc = [(la * a[0] + lb * b[0] + lc * c[0]) / per, (la * a[1] + lb * b[1] + lc * c[1]) / per];
    let area = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
    let inr = (2.0 * area / per).max(1e-3);
    let rr = inr * 0.7;
    let sc_t = 1.0 - rr / inr;
    let shrink = |v: [f32; 2]| [inc[0] + (v[0] - inc[0]) * sc_t, inc[1] + (v[1] - inc[1]) * sc_t];
    let (ta, tb, tc) = (shrink(a), shrink(b), shrink(c));
    let frame = [(bgc & 0xFF) as f32, ((bgc >> 8) & 0xFF) as f32, ((bgc >> 16) & 0xFF) as f32];
    let border = [100f32, 106.0, 116.0];
    let ins = inset as f32;
    let rin = (rad - ins).max(2.0);
    let smk = (rad * 0.5).max(2.0);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let body = sd_round_box(fx, fy, wf / 2.0, bhf / 2.0, wf / 2.0, bhf / 2.0, rad);
            let tail = sd_triangle([fx, fy], ta, tb, tc) - rr;
            let sd = smooth_union(body, tail, smk);
            let co = (0.5 - sd).clamp(0.0, 1.0);
            if co <= 0.0 {
                px[i] = 0;
                continue;
            }
            let p = px[i];
            let mut col = [((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32];
            let bgf;
            if has_img {
                let sdi = sd_round_box(fx, fy, wf / 2.0, bhf / 2.0, wf / 2.0 - ins, bhf / 2.0 - ins, rin);
                let cin = (0.5 - sdi).clamp(0.0, 1.0);
                for c in 0..3 {
                    col[c] = frame[c] * (1.0 - cin) + col[c] * cin;
                }
                bgf = 1.0 - cin;
            } else {
                let mut best = 0.0f32;
                let mut f = 0.0f32;
                for c in 0..3 {
                    let dd = 240.0 - frame[c];
                    if dd.abs() > best {
                        best = dd.abs();
                        f = (col[c] - frame[c]) / dd;
                    }
                }
                bgf = if best < 8.0 { 1.0 } else { 1.0 - f.clamp(0.0, 1.0) };
            }
            let loss = bgf * (1.0 - k);
            let a_in = 1.0 - loss;
            let c_in = [col[0] - frame[0] * loss, col[1] - frame[1] * loss, col[2] - frame[2] * loss];
            let ci = (0.5 - (sd + bw)).clamp(0.0, 1.0);
            let a_out = (1.0 - ci) + ci * a_in;
            let mut pm = [0f32; 3];
            for c in 0..3 {
                pm[c] = border[c] * (1.0 - ci) + c_in[c] * ci;
            }
            px[i] = pack_pre([pm[0] * co, pm[1] * co, pm[2] * co], a_out * co);
        }
    }
}

/// 미리보기 말풍선 창을 화소별 알파로 화면에 올린다
unsafe fn thumb_present(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, body_h: i32, tx: i32, th: i32, rad: i32, inset: i32, has_img: bool, alpha: u8, redraw: bool) {
    if hwnd.0.is_null() || w <= 0 || h <= 0 {
        return;
    }
    let screen = GetDC(None);
    let need_new = THUMB_DIB.with(|c| c.borrow().as_ref().map_or(true, |d| d.w != w || d.h != h));
    if need_new {
        THUMB_DIB.with(|c| {
            if let Some(d) = c.borrow_mut().take() {
                SelectObject(d.mem, d.old);
                let _ = DeleteObject(HGDIOBJ(d.bmp.0));
                let _ = DeleteDC(d.mem);
            }
        });
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        match CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bmp) if !bits.is_null() => {
                let mem = CreateCompatibleDC(screen);
                let old = SelectObject(mem, HGDIOBJ(bmp.0));
                THUMB_DIB.with(|c| *c.borrow_mut() = Some(ThumbDib { bmp, mem, old, bits: bits as *mut u32, w, h }));
            }
            Ok(bmp) => {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                ReleaseDC(None, screen);
                return;
            }
            Err(_) => {
                ReleaseDC(None, screen);
                return;
            }
        }
    }
    let mem = THUMB_DIB.with(|c| c.borrow().as_ref().unwrap().mem);
    let opa = cfg().pic[Q_CTL_OPACITY];
    let opa_changed = THUMB_OPA.with(|c| c.replace(opa)) != opa;
    let recompose = redraw || need_new || opa_changed;
    if recompose {
        let s = get();
        paint_thumb(mem, rect(0, 0, w, h), &s);
        let _ = GdiFlush();
        let bw = (sc(1, s.dpi)).max(1) as f32;
        THUMB_DIB.with(|c| {
            let b = c.borrow();
            let d = b.as_ref().unwrap();
            let px = std::slice::from_raw_parts_mut(d.bits, (w as usize) * (h as usize));
            thumb_compose(px, w, h, body_h, tx, th, rad, inset, has_img, bw, card_k());
        });
    }
    let size = windows::Win32::Foundation::SIZE { cx: w, cy: h };
    let pt_dst = POINT { x, y };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = UpdateLayeredWindow(hwnd, screen, Some(&pt_dst as *const POINT), Some(&size as *const _), mem, Some(&pt_src as *const POINT), COLORREF(0), Some(&blend as *const BLENDFUNCTION), ULW_ALPHA);
    ReleaseDC(None, screen);
}

unsafe extern "system" fn thumb_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let s = get();
            paint_buffered(hwnd, |hdc, rc| paint_thumb(hdc, rc, &s));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 창 프로시저: 메인 창 (테두리 없는 커스텀 프레임)

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 && !get().fullscreen && IsZoomed(hwnd).as_bool() {
                let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(MonitorFromRect(&p.rgrc[0], MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    p.rgrc[0] = mi.rcWork;
                    return LRESULT(0);
                }
            }
            // 캡션 스타일(윈도우 11): 똑같이 기본 계산 뒤 위쪽만 1px 남기고 캡션 자리를 클라이언트로 쓴다
            if wparam.0 != 0 && caption_style() && !get().fullscreen {
                let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let orig_top = p.rgrc[0].top;
                let r = DefWindowProcW(hwnd, msg, wparam, lparam);
                if r.0 != 0 {
                    return r;
                }
                p.rgrc[0].top = orig_top + 1;
                return LRESULT(0);
            }
            if wparam.0 != 0 && caption_style() {
                return LRESULT(0);
            }
            // 클라이언트 영역 = 창 전체 (프레임 제거)
            LRESULT(0)
        }
        WM_ERASEBKGND => {
            main_erase_bg(hwnd, HDC(wparam.0 as *mut std::ffi::c_void));
            LRESULT(1)
        }
        WM_NCPAINT => {
            if get().fullscreen || !caption_style() {
                LRESULT(0)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_NCACTIVATE => {
            if get().fullscreen {
                LRESULT(1)
            } else if caption_style() {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, LPARAM(-1))
            }
        }
        WM_NCHITTEST => {
            // 캡션 스타일에서는 창 가장자리의 크기 조절 영역을 윈도우 기본 처리에 맡기고, 나머지는 모두 클라이언트로 본다
            if caption_style() && !get().fullscreen {
                let hit = DefWindowProcW(hwnd, msg, wparam, lparam);
                let h = hit.0 as u32;
                if h == HTLEFT || h == HTRIGHT || h == HTBOTTOM || h == HTBOTTOMLEFT || h == HTBOTTOMRIGHT {
                    return hit;
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let (mut wr, mut cr) = (RECT::default(), RECT::default());
            let mut frame = 0;
            if !IsIconic(hwnd).as_bool() && GetWindowRect(hwnd, &mut wr).is_ok() && GetClientRect(hwnd, &mut cr).is_ok() {
                frame = ((wr.right - wr.left) - (cr.right - cr.left)).max(0);
            }
            let min_w = ctl_min_w(dpi) + 2 * ctl_margin(cdpi(dpi)) + frame;
            mmi.ptMinTrackSize = POINT { x: min_w.max(sc(610, dpi)), y: sc(270, dpi) };
            // 최대화했을 때 창 크기를 작업 영역과 정확히 같게 한다
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                let (w, r) = (mi.rcWork, mi.rcMonitor);
                mmi.ptMaxPosition = POINT { x: w.left - r.left, y: w.top - r.top };
                mmi.ptMaxSize = POINT { x: w.right - w.left, y: w.bottom - w.top };
                mmi.ptMaxTrackSize = POINT {
                    x: mmi.ptMaxTrackSize.x.max(w.right - w.left),
                    y: mmi.ptMaxTrackSize.y.max(w.bottom - w.top),
                };
            }
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGED => {
            let r = DefWindowProcW(hwnd, msg, wparam, lparam);
            update_frame_margin(hwnd);
            // 최대화 <-> 복원이 바뀌면 윈도우가 창 그림을 확대/축소하는 애니메이션을 보여 준다
            let zoomed = IsZoomed(hwnd).as_bool();
            let zoom_changed = LAST_ZOOM.with(|c| {
                let old = c.get();
                c.set(zoomed);
                old != zoomed
            });
            if zoom_changed && !get().fullscreen && !IsIconic(hwnd).as_bool() {
                cloak_overlays(true);
                CLOAK_UNTIL.with(|c| c.set(Some(Instant::now() + Duration::from_millis(OVERLAY_CLOAK_MS))));
            }
            let iconic = IsIconic(hwnd).as_bool();
            if LAST_ICONIC.with(|c| c.replace(iconic)) != iconic {
                cloak_overlays(true);
                CLOAK_UNTIL.with(|c| c.set((!iconic).then(|| Instant::now() + Duration::from_millis(RESTORE_CLOAK_MS))));
            }
            // 최대화/복원/전체 화면으로 창이 크게 바뀔 때: 커진 부분을 이 메시지 안에서 바로 채워서 아직 안 그려진 투명한 부분 너머로 뒤에 있는 프로그램이 보이지 않게 한다
            let big = IsZoomed(hwnd).as_bool() || get().fullscreen;
            let changed = LAST_BIG.with(|c| {
                let old = c.get();
                c.set(big);
                old != big
            });
            if changed {
                fill_now(hwnd);
            }
            apply_layout(false);
            if changed {
                let s = get();
                let _ = UpdateWindow(s.shield);
                let _ = UpdateWindow(s.top);
                let _ = UpdateWindow(s.ctl);
            }
            r
        }
        WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
            let on = msg == WM_ENTERSIZEMOVE;
            st(|s| {
                s.sizing = on;
                s.mouse_at = Instant::now();
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let r = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE);
            apply_layout(true);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) != 0 {
                let _ = SetFocus(hwnd);
                fix_zorder();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            if wparam.0 == 1 {
                on_tick();
            } else if wparam.0 == 2 {
                let _ = KillTimer(hwnd, 2);
                let list: Vec<String> = PENDING_OPEN.with(|p| std::mem::take(&mut *p.borrow_mut()));
                if !list.is_empty() {
                    open_paths(hwnd, list);
                }
            }
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
            if cds.dwData == 0x4D44_5031 && !cds.lpData.is_null() {
                let n = cds.cbData as usize / 2;
                let sl = std::slice::from_raw_parts(cds.lpData as *const u16, n);
                let end = sl.iter().position(|&c| c == 0).unwrap_or(n);
                let text = String::from_utf16_lossy(&sl[..end]);
                PENDING_OPEN.with(|p| {
                    p.borrow_mut().extend(text.split('\n').filter(|x| !x.is_empty()).map(String::from));
                });
                SetTimer(hwnd, 2, 350, None);
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            LRESULT(1)
        }
        WM_SYSCOMMAND => {
            if (wparam.0 & 0xFFF0) == SC_MINIMIZE as usize {
                add_bar_snapshots(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DROPFILES => {
            handle_drop(hwnd, wparam);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !get().modal {
                show_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            // Esc 를 누르고 있을 때의 자동 반복은 무시한다(전체 화면 해제 직후 바로 최소화되지 않게)
            if wparam.0 as u16 == VK_ESCAPE.0 && (lparam.0 & (1 << 30)) != 0 {
                return LRESULT(0);
            }
            // 정보 표시·재생 목록 키를 누르고 있어도 켜짐/꺼짐이 반복되지 않게 한다
            if (lparam.0 & (1 << 30)) != 0 && matches!(find_action(wparam.0 as u16, GetKeyState(VK_CONTROL.0 as i32) < 0), Some(A_INFO | A_LIST)) {
                return LRESULT(0);
            }
            on_key_msg(hwnd, wparam, lparam);
            LRESULT(0)
        }
        WM_KEYUP | WM_SYSKEYUP | WM_KILLFOCUS => {
            flush_audio_delay();
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // Alt 조합: 단축키로 지정한 것만 처리하고 나머지(Alt+F4 등)는 Windows 에 맡긴다
        WM_SYSKEYDOWN if find_action(wparam.0 as u16 | KEY_ALT, GetKeyState(VK_CONTROL.0 as i32) < 0).is_some() => {
            on_key_msg(hwnd, wparam, lparam);
            LRESULT(0)
        }
        // Alt+글자를 지정했을 때 경고음이 나지 않게 삼킨다(Alt+Space 는 창 메뉴)
        WM_SYSCHAR if wparam.0 != ' ' as usize => LRESULT(0),
        WM_CLOSE => {
            // 설정창처럼 메인 창에 딸리지 않은 창은 뒤의 정리 작업이 끝날 때까지 남으므로 먼저 숨긴다
            let _ = EnumThreadWindows(GetWindowThreadProcessId(hwnd, None), Some(hide_other_window), LPARAM(hwnd.0 as isize));
            subgen::shutdown();
            translate::shutdown();
            comp::shutdown();
            save_all(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, 1);
            let _ = std::fs::remove_dir_all(thumb_dir());
            let _ = std::fs::remove_dir_all(subfix_dir());
            PLAYER.with(|p| {
                p.borrow_mut().take();
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- main

unsafe fn register(hinst: HINSTANCE, name: PCWSTR, proc: WNDPROC, style: WNDCLASS_STYLES, cursor: bool, bg: HBRUSH, icon: HICON) {
    let wc = WNDCLASSW {
        style,
        hIcon: icon,
        lpfnWndProc: proc,
        hInstance: hinst,
        hCursor: if cursor { LoadCursorW(None, IDC_ARROW).unwrap_or_default() } else { HCURSOR::default() },
        hbrBackground: bg,
        lpszClassName: name,
        ..Default::default()
    };
    RegisterClassW(&wc);
}

unsafe fn create_overlay(hinst: HINSTANCE, class: PCWSTR, owner: HWND, extra: WINDOW_EX_STYLE) -> windows::core::Result<HWND> {
    let h = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_ACCEPTFILES | extra,
        class,
        w!(""),
        WS_POPUP,
        0, 0, 100, 100,
        owner, None, hinst, None,
    )?;
    DragAcceptFiles(h, true);
    Ok(h)
}

/// 프로그램을 닫을 때 메인 창(keep)을 뺀 나머지 창을 바로 화면에서 감춘다
unsafe extern "system" fn hide_other_window(h: HWND, keep: LPARAM) -> BOOL {
    if h.0 as isize != keep.0 && IsWindowVisible(h).as_bool() {
        let _ = ShowWindow(h, SW_HIDE);
    }
    BOOL(1)
}

/// 영상 창(mpv 가 이 안에 그린다)
unsafe extern "system" fn video_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_buffered(hwnd, |hdc, rc| {
                fill_rect(hdc, &rc, rgb(0, 0, 0));
                if get().idle {
                    draw_idle_logo(hwnd, hdc, rc);
                }
                draw_idle_osd(hdc, rc);
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 빈 화면 로고의 크기 배율(1.0 이 원래 크기)
const IDLE_LOGO_SCALE: f32 = 0.9;

/// 재생 중인 영상이 없을 때 화면 가운데에 로고를 그린다(그림은 logo.rs)
unsafe fn draw_idle_logo(hwnd: HWND, hdc: HDC, rc: RECT) {
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let dpi = GetDpiForWindow(hwnd).max(96) as f32;
    let s = (dpi / 96.0 * IDLE_LOGO_SCALE).min(w as f32 * 0.9 / logo::WIDTH).min(h as f32 * 0.5 / logo::HEIGHT);
    if s < 0.25 {
        return;
    }
    let (bw, bh) = ((logo::WIDTH * s).ceil() as i32, (logo::HEIGHT * s).ceil() as i32);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    if let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let mem = CreateCompatibleDC(hdc);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let _ = GdiFlush();
            let px = std::slice::from_raw_parts_mut(bits as *mut u32, (bw * bh) as usize);
            logo::draw(px, bw as usize, bh as usize);
            let _ = BitBlt(hdc, rc.left + (w - bw) / 2, rc.top + (h - bh) / 2, bw, bh, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
}

/// 영상이 없는 동안에는 mpv 가 만든 검은 창이 있어도 가려서 검은 빈 화면이 보이게 하고, 재생이 시작되면 다시 보이게 한다
unsafe fn sync_video_child(idle: bool) {
    let v = get().video;
    if v.0.is_null() {
        return;
    }
    // 정지하면 mpv 가 자기 창을 먼저 없애기도 한다
    thread_local! {
        static LAST_IDLE: Cell<bool> = const { Cell::new(false) };
    }
    if LAST_IDLE.with(|c| c.replace(idle)) != idle {
        let _ = InvalidateRect(v, None, false);
    }
    if let Ok(c) = FindWindowExW(v, None, PCWSTR::null(), PCWSTR::null()) {
        if c.0.is_null() {
            return;
        }
        let vis = IsWindowVisible(c).as_bool();
        let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        if idle && vis {
            let _ = SetWindowPos(c, None, 0, 0, 0, 0, f | SWP_HIDEWINDOW);
            let _ = InvalidateRect(v, None, false);
        } else if !idle && !vis {
            let _ = SetWindowPos(c, None, 0, 0, 0, 0, f | SWP_SHOWWINDOW);
        }
    }
}

fn main() -> windows::core::Result<()> {
    release::install_panic_hook();
    // PE 등록용 명령줄: 등록만 하고 끝낸다(일반 Windows 에서는 아무것도 하지 않는다)
    let has = |name: &str| std::env::args().skip(1).any(|a| a.len() > 1 && a.starts_with(['/', '-']) && a[1..].eq_ignore_ascii_case(name));
    let (menu, assoc) = (has("regmenu"), has("regassoc"));
    if menu || assoc {
        if !explorer::is_winpe() {
            std::process::exit(1);
        }
        let mut ok = true;
        unsafe {
            if menu {
                ok = explorer::pe_register_menu() && ok;
            }
            if assoc {
                ok = explorer::pe_register_assoc() && ok;
            }
        }
        std::process::exit(if ok { 0 } else { 1 });
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        enable_dark_menus();
        apply_pending_import();
        let cfg0 = load_cfg();
        CFG.with(|c| c.set(cfg0));
        load_resume();
        subgen::load_settings();
        translate::load_settings();

        if cfg0.single {
            if let Ok(h) = FindWindowW(w!("MpvPlayerMain"), PCWSTR::null()) {
                let args0: Vec<String> = std::env::args().skip(1).map(|a| abs_path(&a)).collect();
                if !args0.is_empty() {
                    let joined = args0.join("\n");
                    let wbuf: Vec<u16> = joined.encode_utf16().chain(std::iter::once(0)).collect();
                    let cds = COPYDATASTRUCT {
                        dwData: 0x4D44_5031,
                        cbData: (wbuf.len() * 2) as u32,
                        lpData: wbuf.as_ptr() as *mut std::ffi::c_void,
                    };
                    SendMessageW(h, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const COPYDATASTRUCT as isize));
                }
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
                return Ok(());
            }
        }

        if !release::check_libmpv() {
            return Ok(());
        }

        explorer::fixup_at_start();

        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        let app_icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
        let no_icon = HICON::default();
        register(hinst, w!("MpvPlayerMain"), Some(wnd_proc), WNDCLASS_STYLES(0), true, black, app_icon);
        register(hinst, w!("MpvPlayerShield"), Some(shield_proc), CS_DBLCLKS, false, black, no_icon);
        register(hinst, w!("MpvPlayerTop"), Some(top_proc), CS_DBLCLKS, true, HBRUSH::default(), no_icon);
        register(hinst, w!("MpvPlayerCtl"), Some(ctl_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), no_icon);
        register(hinst, w!("MpvPlayerList"), Some(list_proc), CS_DBLCLKS, true, HBRUSH::default(), no_icon);
        register(hinst, w!("MpvPlayerThumb"), Some(thumb_proc), WNDCLASS_STYLES(0), false, HBRUSH::default(), no_icon);
        register(hinst, w!("MpvPlayerTip"), Some(tip_proc), WNDCLASS_STYLES(0), false, HBRUSH::default(), no_icon);
        register(hinst, w!("MpvPlayerVideo"), Some(video_proc), CS_HREDRAW | CS_VREDRAW, false, black, no_icon);

        let (mut ww, mut wh) = DEFAULT_WIN;
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (mut wx, mut wy) = (((sw - ww) / 2).max(0), ((sh - wh) / 2).max(0));
        let start_mode = cfg0.pic[Q_START_MODE];
        let saved_win = if start_mode == 0 || start_mode == 4 { None } else { cfg0.win };
        let start_max = match start_mode {
            1 => cfg0.maximized,
            2 => true,
            _ => false,
        };
        if start_mode == 4 {
            // 사용자 지정: 입력한 가로·세로 크기(최소 크기 이상, 화면보다 크지 않게)로 화면 중앙에
            ww = cfg0.pic[Q_START_W].clamp(610, sw.max(610));
            wh = cfg0.pic[Q_START_H].clamp(270, sh.max(270));
            wx = ((sw - ww) / 2).max(0);
            wy = ((sh - wh) / 2).max(0);
        }
        if let Some((x, y, w, h)) = saved_win {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if x + 100 < vx + vw && x + w > vx + 100 && y + 50 < vy + vh && y + h > vy + 50 {
                wx = x;
                wy = y;
                ww = w.max(610);
                wh = h;
            }
        }

        let hwnd = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            w!("MpvPlayerMain"),
            w!("MD 플레이어"),
            WINDOW_STYLE(main_style().0 & !WS_VISIBLE.0),
            wx, wy, ww, wh,
            None, None, hinst, None,
        )?;
        DragAcceptFiles(hwnd, true);

        set_frame_top(hwnd, if DWM_SHADOW && !caption_style() { 1 } else { 0 });
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);

        let video = {
            let mut crc = RECT::default();
            let _ = GetClientRect(hwnd, &mut crc);
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("MpvPlayerVideo"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0, 0, (crc.right - crc.left).max(1), (crc.bottom - crc.top).max(1),
                hwnd, None, hinst, None,
            )?
        };
        st(|s| s.video = video);

        let extra_init = parse_extra(&extra_opts()).0;
        let mpv = Mpv::with_initializer(|init| {
            init.set_property("wid", video.0 as i64)?;
            init.set_property("input-default-bindings", "no")?;
            init.set_property("input-vo-keyboard", "no")?;
            init.set_property("input-cursor", "no")?;
            init.set_property("cursor-autohide", "no")?;
            init.set_property("osc", "no")?;
            init.set_property("idle", "yes")?;
            init.set_property("keep-open", "yes")?;
            let vd = cfg0.video;
            let pick = |list: &[&'static str], i: u8| list[(i as usize).min(list.len() - 1)];
            if !pick(&PROFILES, vd.profile).is_empty() {
                let _ = init.set_property("profile", pick(&PROFILES, vd.profile));
            }
            if !pick(&VO_NAMES, vd.vo).is_empty() {
                let _ = init.set_property("vo", pick(&VO_NAMES, vd.vo));
            }
            if !pick(&GPU_APIS, vd.gpu_api).is_empty() {
                let _ = init.set_property("gpu-api", pick(&GPU_APIS, vd.gpu_api));
            }
            if !pick(&GPU_CTXS, vd.gpu_ctx).is_empty() {
                let _ = init.set_property("gpu-context", pick(&GPU_CTXS, vd.gpu_ctx));
            }
            if cfg0.pic[Q_LOG] > 0 {
                let lp = exe_dir().join("MD_Player_mpv.log").to_string_lossy().into_owned();
                let _ = init.set_property("log-file", lp.as_str());
                let _ = init.set_property("msg-level", if cfg0.pic[Q_LOG] == 1 { "all=v" } else { "all=debug" });
            }
            if cfg0.pic[Q_SCRIPTS] != 0 {
                let sl = script_list();
                if !sl.is_empty() {
                    let _ = init.set_property("scripts", sl.as_str());
                }
            }
            for (k, v) in &extra_init {
                let _ = init.set_property(k.as_str(), v.as_str());
            }
            Ok(())
        });
        match mpv {
            Ok(m) => {
                // 선택 옵션은 실패해도 재생에 지장이 없으므로 결과를 무시한다
                let shots = shot_dir_path();
                for (k, v) in [
                    ("sub-auto", "fuzzy"),
                    ("sub-codepage", "cp949"),
                    ("sub-font", "Malgun Gothic"),
                    ("osd-font", "Malgun Gothic"),
                    ("screenshot-format", "png"),
                    ("screenshot-template", "%F_%P"),
                    ("screenshot-directory", shots.as_str()),
                ] {
                    let _ = m.set_property(k, v);
                }
                let _ = m.set_property("hwdec", hwdec_value(&cfg0));
                if cfg0.tonemap > 0 {
                    let _ = m.set_property("tone-mapping", TONEMAPS[cfg0.tonemap as usize].1);
                }
                let vmax0 = vol_max_of(&cfg0);
                let _ = m.set_property("volume-max", vmax0 as i64);
                let v0 = (if cfg0.play.vol_remember { cfg0.vol } else { cfg0.play.start_vol as f64 }).min(vmax0 as f64);
                let _ = m.set_property("volume", v0.round() as i64);
                if cfg0.mute {
                    let _ = m.set_property("mute", true);
                }
                let sp0 = SPEEDS[(cfg0.play.start_speed as usize).min(SPEEDS.len() - 1)];
                if (sp0 - 1.0).abs() > 1e-9 {
                    let _ = m.set_property("speed", sp0);
                }
                ytdl::apply(&m, true);
                prefetch::install(&m);
                PLAYER.with(|p| *p.borrow_mut() = Some(m));
                st(|s| {
                    s.vol = v0;
                    s.mute = cfg0.mute;
                    s.speed = sp0;
                });
                apply_play_opts();
                apply_loop_mode();
                settings::cache_versions();
                apply_video_opts();
                q_apply_all(false);
                // 출력 채널의 기본값은 스테레오(mpv 기본값 auto-safe 와 다르다)
                q_apply(Q_CHANNELS);
                q_apply(Q_ANORM);
                q_apply(Q_SBOLD);
                q_apply(Q_SFSIZE);
                q_apply(Q_SBSIZE);
                q_apply(Q_SMARGIN_X);
                q_apply(Q_OSD_SIZE);
                q_apply(Q_OSD_BOLD);
                q_apply(Q_OSD_COLOR);
                q_apply(Q_OSD_BSIZE);
                apply_audio_device_startup();
                let _ = apply_extra_runtime(); // 직접 적은 옵션(조용히 적용, 오류는 설정창에서 알려 준다)
                apply_yt_quality(false);
            }
            Err(e) => {
                release::mpv_init_failed(hwnd, &format!("{e:?}"));
                return Ok(());
            }
        }

        let shield = create_overlay(hinst, w!("MpvPlayerShield"), hwnd, WINDOW_EX_STYLE(0))?;
        let top = create_overlay(hinst, w!("MpvPlayerTop"), hwnd, WINDOW_EX_STYLE(0))?;
        let ctl = create_overlay(hinst, w!("MpvPlayerCtl"), hwnd, WINDOW_EX_STYLE(0))?;
        let list_dk = create_overlay(hinst, w!("MpvPlayerList"), hwnd, WINDOW_EX_STYLE(0))?;
        let thumb = create_overlay(hinst, w!("MpvPlayerThumb"), hwnd, WS_EX_TRANSPARENT)?;
        let tip = create_overlay(hinst, w!("MpvPlayerTip"), hwnd, WS_EX_TRANSPARENT)?;
        let _ = SetLayeredWindowAttributes(tip, COLORREF(0), 255, LWA_ALPHA);
        let _ = SetLayeredWindowAttributes(shield, COLORREF(0), 1, LWA_ALPHA);
        // 전체 화면 제목 줄(top)도 화소별 알파로 올리므로 여기서 SetLayeredWindowAttributes 를 부르지 않는다
        st(|s| {
            s.main = hwnd;
            s.shield = shield;
            s.list = list_dk;
            s.top = top;
            s.ctl = ctl;
            s.thumb = thumb;
            s.tip = tip;
            s.dark = app_dark();
        });
        apply_layout(true);
        // 창과 타이틀 바·컨트롤 바를 준비가 끝난 뒤 한꺼번에 보여 준다(첫 타이머 틱을 기다리지 않는다)
        set_dwm_transitions_off(hwnd, true);
        set_dwm_transitions_off(shield, true);
        set_dwm_transitions_off(top, true);
        set_dwm_transitions_off(ctl, true);
        set_dwm_transitions_off(thumb, true);
        set_dwm_transitions_off(list_dk, true);
        set_dwm_transitions_off(tip, true);
        cloak_all(hwnd, true);
        if start_max {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        let _ = ShowWindow(shield, SW_SHOWNOACTIVATE);
        if start_mode != 3 {
            let a0 = 255u8;
            ctl_set_alpha(ctl, a0);
            let _ = ShowWindow(ctl, SW_SHOWNOACTIVATE);
            top_set_alpha(top, a0);
            let _ = ShowWindow(top, SW_SHOWNOACTIVATE);
            st(|s| {
                s.alpha = 1.0;
                s.talpha = 1.0;
                s.applied = a0;
                s.applied_top = 255;
                s.ctl_shown = true;
                s.top_shown = true;
            });
        }
        fix_zorder();
        // 메시지 루프가 돌기 전에 바를 미리 그려 둔다(검은 창만 먼저 보이는 것을 막는다)
        let _ = UpdateWindow(hwnd);
        let _ = UpdateWindow(top);
        let _ = UpdateWindow(ctl);
        let _ = DwmFlush();
        cloak_all(hwnd, false);
        set_dwm_transitions_off(hwnd, false);
        let _ = SetFocus(hwnd);
        SetTimer(hwnd, 1, 33, None);

        if cfg0.topmost {
            toggle_topmost(hwnd);
        }
        if start_mode == 3 {
            toggle_fullscreen(hwnd);
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        if !args.is_empty() {
            open_paths(hwnd, args);
        } else {
            restore_playlist();
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // 저장·임시 파일 삭제·자식 프로세스 종료·mpv 정리는 WM_CLOSE / WM_DESTROY 에서 끝났으므로 바로 끝낸다
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    Ok(())
}
