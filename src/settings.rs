// 설정창 — 뼈대 + "일반", "탐색기 연동", "재생", "영상", "화질·색", "오디오", "자막", "컨트롤 바", "스크린샷", "YouTube", "캐시·네트워크", "고급" 탭 구조 - TABS 표에 탭과 항목(Row)을 등록하면 화면과 동작이 자동으로 만들어진다

use super::*;
use crate::explorer;
use crate::subgen;
use crate::translate;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::UI::Controls::{SetWindowTheme, ShowScrollBar, DRAWITEMSTRUCT};

mod argwin;
mod compwin;
mod dwtext;
mod namewin;
mod subicon;
use dwtext::draw_text;

/// 재생 목록 이름 입력 창
pub(crate) unsafe fn ask_name(owner: HWND, title: &str, init: &str, with_src: bool) -> Option<(String, bool)> {
    namewin::open(owner, title, init, with_src)
}
pub(crate) use compwin::open as open_components;
pub(crate) use compwin::open_recog as open_recog_components;
pub(crate) use compwin::open_translate as open_translate_components;
pub(crate) use compwin::open_youtube as open_youtube_components;

// 설정창에 보내는 "구성 요소 관리 창을 열어라" 메시지
const WM_OPEN_COMPONENTS: u32 = 0x8000 + 71;

// --- 크기(96 DPI 기준 논리 픽셀)
const CLIENT_W: i32 = 820;
const CLIENT_H: i32 = 608;
const NAV_W: i32 = 200;
const HEAD_H: i32 = 72;
const PAD: i32 = 28;
const ROW_H: i32 = 52; // 카드 최소 높이
const SEC_H: i32 = 36;
const GAP: i32 = 8;
const SS: i32 = 2; // 도형 슈퍼샘플링 배율
const AA_K: i32 = 8; // 스위치·버튼처럼 작은 도형을 부드럽게 그리기 위한 확대 배율

// WM_MOUSELEAVE는 가져오기 목록에 없어서 직접 정의한다(없으면 아무 값에나 일치하는 변수로 처리되어 버림)
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_SIZE: u32 = 0x0005;
const EN_KILLFOCUS_: u32 = 0x0200; // 입력 박스가 키보드 초점을 잃었다(WM_COMMAND 알림)
const EM_SETSEL_: u32 = 0x00B1;
const EM_SETLIMITTEXT_: u32 = 0x00C5;
const ES_CENTER_: u32 = 0x0001;
const ES_AUTOHSCROLL_: u32 = 0x0080;
const ES_NUMBER_: u32 = 0x2000;

// 선택 상자(콤보 박스) 펼친 목록: 치수
const COMBO_ITEM_H: i32 = 32;
const COMBO_PAD: i32 = 4;
const COMBO_ITEM_H_LONG: i32 = 24; // 긴 목록(설치된 글꼴)은 줄 간격을 좁게
const COMBO_LONG: usize = 30; // 항목이 이보다 많으면 긴 목록
const COMBO_BAR_W: i32 = 16; // 스크롤 막대를 잡을 수 있는 폭
const COMBO_GAP: i32 = 4; // 상자와 목록 사이 간격
const COMBO_EDGE: i32 = 6; // 목록과 창 가장자리 사이 최소 간격
const COMBO_MAX_VIS: usize = 15; // 한 번에 보이는 최대 항목 수(넘으면 스크롤)
/// 펼친 목록이 항목 수와 상관없이 좁은 줄 간격을 쓰는가
static COMBO_COMPACT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// --- 항목 표
#[derive(Clone, Copy)]
enum Row {
    /// 구역 제목
    Section(&'static str),
    /// 켬/끔 스위치
    Toggle { label: &'static str, desc: &'static str, get: fn() -> bool, set: fn(bool) },
    /// 동작 버튼
    Button { label: &'static str, desc: &'static str, btn: &'static str, run: unsafe fn(HWND) },
    /// 숫자: [−] 값 [+] edit 가 true 이면 값 칸을 눌러 직접 입력할 수 있다(입력 박스)
    Number { label: &'static str, desc: &'static str, min: i32, max: i32, step: i32, edit: bool, unit: &'static str, get: fn() -> i32, set: fn(i32), enabled: Option<fn() -> bool> },
    /// 선택: 누르면 목록이 펼쳐지는 상자
    Choice { label: &'static str, desc: &'static str, opts: &'static [&'static str], get: fn() -> usize, set: fn(usize) },
    /// 단축키: 누르면 새 키를 입력받는다
    Key { label: &'static str, desc: &'static str, act: usize },
    /// 화면 크기 단축키: 크기 선택 상자 + 키 버튼 (idx 0~4)
    Size { label: &'static str, idx: usize },
    /// 파일 연결: 확장자 하나(explorer::EXTS 의 번호)
    Ext { idx: usize },
    /// 읽기 전용 정보: 오른쪽에 값을 보여준다
    Info { label: &'static str, desc: &'static str, value: fn() -> String },
}

struct Tab {
    name: &'static str,
    rows: &'static [Row],
}

static START_WIN_OPTS: &[&str] = &["기본 창 크기 (기본)", "이전 크기", "최대화", "전체 화면", "사용자 지정"];

static ESC_OPTS: &[&str] = &["동작 없음", "일시 정지 후 최소화 (기본)"];

static GENERAL: &[Row] = &[
    Row::Section("화면"),
    Row::Toggle { label: "재생 중 화면 보호기 방지", desc: "영상을 보는 동안 절전 · 화면 보호기가 켜지지 않게 합니다.", get: g_q_saver, set: s_q_saver },
    Row::Section("시작과 창"),
    Row::Toggle {
        label: "이어보기",
        desc: "이전에 보던 위치부터 이어서 재생합니다.",
        get: g_resume,
        set: s_resume,
    },
    Row::Toggle {
        label: "같은 폴더 파일을 재생 목록으로",
        desc: "파일을 열면 같은 폴더의 영상 · 음악을 재생 목록에 함께 넣습니다.",
        get: g_auto_folder,
        set: s_auto_folder,
    },
    Row::Toggle {
        label: "단일 실행",
        desc: "이미 열린 창이 있으면 그 창에서 재생합니다. (다음 실행부터 적용)",
        get: g_single,
        set: s_single,
    },
    Row::Toggle {
        label: "항상 위",
        desc: "다른 창 위에 항상 표시합니다.",
        get: g_topmost,
        set: s_topmost,
    },
    Row::Toggle {
        label: "창 위치와 크기 기억",
        desc: "종료할 때의 창 위치, 크기, 최대화 상태를 다음 실행에 사용합니다.",
        get: g_remember_win,
        set: s_remember_win,
    },
    Row::Choice {
        label: "시작할 때 창 크기",
        desc: "프로그램을 실행하거나 정지했을 때의 창 크기입니다. 이전 크기는 위의 \"창 위치와 크기 기억\"이 켜져 있어야 합니다.",
        opts: START_WIN_OPTS,
        get: g_q_start_mode,
        set: s_q_start_mode,
    },
    Row::Number { label: "사용자 지정 가로", desc: "시작할 때 창 크기를 사용자 지정으로 했을 때의 가로 크기 (최소 610)", min: 610, max: 7680, step: 10, edit: true, unit: "px", get: g_q_start_w, set: s_q_start_w, enabled: Some(start_size_enabled) },
    Row::Number { label: "사용자 지정 세로", desc: "시작할 때 창 크기를 사용자 지정으로 했을 때의 세로 크기 (최소 270)", min: 270, max: 4320, step: 10, edit: true, unit: "px", get: g_q_start_h, set: s_q_start_h, enabled: Some(start_size_enabled) },
    Row::Toggle {
        label: "영상 크기에 창 크기 맞추기",
        desc: "영상을 열면 창을 원본 크기로 바꿉니다. 화면보다 크면 줄입니다. 최대화 · 전체 화면에서는 바꾸지 않습니다.",
        get: g_fit_video,
        set: s_fit_video,
    },
    Row::Choice { label: "Esc 키 동작", desc: "일반 창 · 최대화 상태에서 Esc 를 눌렀을 때의 동작입니다. 전체 화면에서는 항상 전체 화면을 해제합니다.", opts: ESC_OPTS, get: g_q_esc, set: s_q_esc },
    Row::Section("재생 목록 창"),
    Row::Choice { label: "재생 목록 창 위치", desc: "자동은 화면에 공간이 있으면 창 오른쪽, 없으면 창 안에 둡니다.\n항상 창 오른쪽은 자리가 모자라면 창을 왼쪽으로 옮깁니다. (최대화 · 전체 화면에서는 창 안)", opts: LIST_POS_OPTS, get: g_q_list_pos, set: s_q_list_pos },
    Row::Toggle { label: "재생 목록 창 자동 숨김", desc: "창 안에 뜬 재생 목록 창을 컨트롤 바처럼 자동으로 숨깁니다.\n시간은 컨트롤 바 탭의 '자동 숨김 시간'을 함께 씁니다. ('항상 창 오른쪽'에서는 사용할 수 없음)", get: g_q_list_hide, set: s_q_list_hide },
    Row::Section("설정 파일"),
    Row::Button {
        label: "설정 파일 위치",
        desc: "MD_Player.ini가 있는 폴더를 엽니다.",
        btn: "열기",
        run: run_open_ini,
    },
    Row::Section("테마"),
    Row::Choice { label: "화면 밝기", desc: "설정창과 안내 창의 색을 어둡게 / 밝게 설정합니다.\n(타이틀 바 · 컨트롤 바 · 재생 목록은 항상 어둡게)", opts: THEME_OPTS, get: g_q_theme, set: s_q_theme },
    Row::Choice { label: "컨트롤 바 디자인", desc: "화면 아래 컨트롤 바의 모양과 배치를 고릅니다.", opts: SKIN_OPTS, get: g_q_skin, set: s_q_skin },
];

// ---- 탐색기 연동 탭: 파일 연결(확장자별) + 탐색기 우클릭 메뉴 ----
unsafe fn run_assoc_all_on(hwnd: HWND) {
    explorer::assoc_all(hwnd, true);
}

unsafe fn run_assoc_all_off(hwnd: HWND) {
    explorer::assoc_all(hwnd, false);
}

fn g_shell_folder() -> bool {
    explorer::shell_folder_on()
}

fn s_shell_folder(_v: bool) {
    unsafe { explorer::shell_toggle(windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow(), true) }
}

fn g_shell_file() -> bool {
    explorer::shell_file_on()
}

fn s_shell_file(_v: bool) {
    unsafe { explorer::shell_toggle(windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow(), false) }
}

// ---- PE 명령줄 탭: 명령줄 안내와 복사 버튼 ----
unsafe fn copy_pe_cmd(hwnd: HWND, cmd: &str) {
    if explorer::copy_text(hwnd, cmd) {
        notify(hwnd, "PE 명령줄", &format!("복사했습니다.\n{cmd}"));
    } else {
        notify(hwnd, "PE 명령줄", "클립보드에 복사하지 못했습니다.");
    }
}

unsafe fn run_pe_copy_menu(hwnd: HWND) {
    copy_pe_cmd(hwnd, "MD_Player.exe /regmenu");
}

unsafe fn run_pe_copy_assoc(hwnd: HWND) {
    copy_pe_cmd(hwnd, "MD_Player.exe /regassoc");
}

unsafe fn run_pe_copy_both(hwnd: HWND) {
    copy_pe_cmd(hwnd, "MD_Player.exe /regmenu /regassoc");
}

static PE_CMDS: &[Row] = &[
    Row::Section("WinPE 전용 (일반 Windows 에서는 실행해도 아무것도 하지 않습니다)"),
    Row::Button { label: "우클릭 메뉴 등록 - MD_Player.exe /regmenu", desc: "폴더와 동영상 · 음악 파일의 우클릭 메뉴를 등록합니다.", btn: "복사", run: run_pe_copy_menu },
    Row::Button { label: "파일 확장자 연결 - MD_Player.exe /regassoc", desc: "동영상 · 음악 형식을 MD 플레이어에 연결합니다.", btn: "복사", run: run_pe_copy_assoc },
    Row::Button { label: "둘 다 한 번에 - MD_Player.exe /regmenu /regassoc", desc: "PE 시작 스크립트에는 이 한 줄만 넣으면 됩니다.", btn: "복사", run: run_pe_copy_both },
];

static EXPLORER: &[Row] = &[
    Row::Section("탐색기 메뉴"),
    Row::Toggle { label: "폴더 우클릭 메뉴에 \"MD 플레이어로 재생\" 표시", desc: "폴더를 우클릭하면 나오는 메뉴에 넣습니다.\n폴더 안의 영상 · 음악을 재생 목록으로 엽니다.", get: g_shell_folder, set: s_shell_folder },
    Row::Toggle { label: "파일 우클릭 메뉴에 \"MD 플레이어로 재생\" 표시", desc: "동영상 · 음악 파일을 우클릭하면 나오는 메뉴에 넣습니다.\n(Windows 11은 \"추가 옵션 표시\")", get: g_shell_file, set: s_shell_file },
    Row::Section("파일 연결"),
    Row::Button { label: "모든 형식 연결", desc: "아래 동영상 · 음악 형식을 모두 MD 플레이어에 연결합니다.", btn: "연결", run: run_assoc_all_on },
    Row::Button { label: "모든 형식 해제", desc: "연결을 모두 풀고 원래 프로그램으로 되돌립니다.", btn: "해제", run: run_assoc_all_off },
    Row::Section("동영상 형식"),
    Row::Ext { idx: 0 },
    Row::Ext { idx: 1 },
    Row::Ext { idx: 2 },
    Row::Ext { idx: 3 },
    Row::Ext { idx: 4 },
    Row::Ext { idx: 5 },
    Row::Ext { idx: 6 },
    Row::Ext { idx: 7 },
    Row::Ext { idx: 8 },
    Row::Ext { idx: 9 },
    Row::Ext { idx: 10 },
    Row::Ext { idx: 11 },
    Row::Ext { idx: 12 },
    Row::Ext { idx: 13 },
    Row::Ext { idx: 14 },
    Row::Ext { idx: 15 },
    Row::Ext { idx: 16 },
    Row::Section("음악 형식"),
    Row::Ext { idx: 17 },
    Row::Ext { idx: 18 },
    Row::Ext { idx: 19 },
    Row::Ext { idx: 20 },
    Row::Ext { idx: 21 },
    Row::Ext { idx: 22 },
    Row::Ext { idx: 23 },
];

static SPEED_OPTS: &[&str] = &["0.25x", "0.5x", "0.75x", "1x", "1.25x", "1.5x", "1.75x", "2x", "2.5x", "3x", "4x"];
static LOOP_OPTS: &[&str] = &["안 함", "한 파일", "목록 전체"];
static SEEK_OPTS: &[&str] = &["자동", "정확하게", "빠르게"];
static LANG_OPTS: &[&str] = &["자동", "한국어", "영어", "일본어", "중국어", "스페인어", "프랑스어", "독일어", "이탈리아어", "포르투갈어", "러시아어", "광둥어", "태국어", "베트남어", "인도네시아어", "아랍어", "힌디어"];
static LANG_SUB_OPTS: &[&str] = &["없음", "한국어", "영어", "일본어", "중국어", "스페인어", "프랑스어", "독일어", "이탈리아어", "포르투갈어", "러시아어", "광둥어", "태국어", "베트남어", "인도네시아어", "아랍어", "힌디어"]; // 2·3순위 (LANG_OPTS 와 같은 순서)
static AUTO_OPTS: &[&str] = &["안 함", "같은 이름만", "비슷한 이름까지", "폴더의 모두"];

static PLAY: &[Row] = &[
    Row::Section("시작"),
    Row::Toggle { label: "마지막 볼륨 기억", desc: "끄면 아래 시작 볼륨으로 시작합니다.", get: g_vol_remember, set: s_vol_remember },
    Row::Number { label: "시작 볼륨", desc: "마지막 볼륨 기억을 끈 경우에 사용합니다.", min: 0, max: 100, step: 5, edit: true, unit: "%", get: g_start_vol, set: s_start_vol, enabled: None },
    Row::Choice { label: "기본 배속", desc: "실행할 때의 배속입니다. (다음 실행부터)", opts: SPEED_OPTS, get: g_start_speed, set: s_start_speed },
    Row::Toggle { label: "열자마자 일시정지", desc: "파일을 열면 재생하지 않고 멈춰 둡니다.", get: g_start_paused, set: s_start_paused },
    Row::Section("이동과 볼륨"),
    Row::Number { label: "방향키 이동 간격", desc: "← → 키 (Ctrl은 30초, Shift는 1초)", min: 1, max: 60, step: 1, edit: true, unit: "초", get: g_seek_key, set: s_seek_key, enabled: None },
    Row::Number { label: "되감기·빨리 감기 간격", desc: "컨트롤 바의 되감기 · 빨리 감기 버튼", min: 1, max: 300, step: 1, edit: true, unit: "초", get: g_skip_sec, set: s_skip_sec, enabled: None },
    Row::Number { label: "볼륨 단계", desc: "↑ ↓ 키와 마우스 휠로 바꾸는 크기", min: 1, max: 20, step: 1, edit: true, unit: "%", get: g_vol_step, set: s_vol_step, enabled: None },
    Row::Section("재생 동작"),
    Row::Toggle { label: "끝나면 마지막 화면 유지", desc: "끄면 재생이 끝난 뒤 검은 화면이 됩니다.", get: g_keep_open, set: s_keep_open },
    Row::Choice { label: "반복", desc: "한 파일 또는 재생 목록 전체를 반복합니다.", opts: LOOP_OPTS, get: g_loop_mode, set: s_loop_mode },
    Row::Choice { label: "탐색 방식", desc: "정확하게는 정밀하지만 느릴 수 있습니다.", opts: SEEK_OPTS, get: g_hr_seek, set: s_hr_seek },
];

static HWDEC_OPTS: &[&str] = &["자동 (안전한 것만)", "자동 (모두)", "d3d11va", "d3d11va-copy", "nvdec (NVIDIA)", "nvdec-copy (NVIDIA)", "dxva2-copy"];
static THREAD_OPTS: &[&str] = &["자동", "1개", "2개", "3개", "4개", "6개", "8개", "12개", "16개"];
static SKIP_OPTS: &[&str] = &["기본", "건너뛰지 않음", "비참조 프레임", "양방향 프레임", "키프레임 제외", "모두 건너뜀"];
static DROP_OPTS: &[&str] = &["출력 시 (기본)", "안 함", "디코더", "디코더와 출력"];
static VO_OPTS: &[&str] = &["기본 (mpv 자동)", "gpu", "gpu-next"];
static API_OPTS: &[&str] = &["자동", "d3d11", "vulkan", "opengl"];
static CTX_OPTS: &[&str] = &["자동", "d3d11", "winvk (Vulkan)", "win (OpenGL)", "angle"];
static PROFILE_OPTS: &[&str] = &["기본", "빠름 (저사양)", "고화질"];

static VIDEO: &[Row] = &[
    Row::Section("화면 배치"),
    Row::Choice { label: "화면 비율", desc: "영상의 가로세로 비율을 강제로 바꿉니다.", opts: ASPECT_OPTS, get: g_q_aspect, set: s_q_aspect },
    Row::Choice { label: "회전", desc: "영상을 시계 방향으로 돌립니다.", opts: ROTATE_OPTS, get: g_q_rotate, set: s_q_rotate },
    Row::Number { label: "확대", desc: "영상을 확대 · 축소해 보여줍니다. (100%가 원래 크기)", min: 50, max: 300, step: 1, edit: true, unit: "%", get: g_q_zoom, set: s_q_zoom, enabled: None },
    Row::Number { label: "화면 채우기", desc: "검은 여백을 없애도록 영상 가장자리를 잘라냅니다.", min: 0, max: 100, step: 1, edit: true, unit: "%", get: g_q_panscan, set: s_q_panscan, enabled: None },
    Row::Toggle { label: "좌우 반전", desc: "디코딩 탭에서 하드웨어 디코딩을 끄면 사용할 수 있습니다.", get: g_q_hflip, set: s_q_hflip },
    Row::Toggle { label: "상하 반전", desc: "디코딩 탭에서 하드웨어 디코딩을 끄면 사용할 수 있습니다.", get: g_q_vflip, set: s_q_vflip },
    Row::Section("디코딩"),
    Row::Toggle { label: "하드웨어 디코딩", desc: "그래픽 카드로 디코딩해 CPU 부담을 줄입니다.", get: g_hwdec, set: s_hwdec },
    Row::Choice { label: "하드웨어 디코딩 방식", desc: "켜져 있을 때 쓰는 방식입니다.", opts: HWDEC_OPTS, get: g_hwdec_mode, set: s_hwdec_mode },
    Row::Choice { label: "디코더 스레드", desc: "소프트웨어 디코딩 스레드 수 (다음 파일부터)", opts: THREAD_OPTS, get: g_threads, set: s_threads },
    Row::Toggle { label: "빠른 디코딩", desc: "화질을 낮춰 속도를 높입니다. (다음 파일부터)", get: g_fast, set: s_fast },
    Row::Choice { label: "루프 필터 건너뛰기", desc: "빠르지만 화질이 낮아집니다. (다음 파일부터)", opts: SKIP_OPTS, get: g_skip_loop, set: s_skip_loop },
    Row::Choice { label: "프레임 드롭", desc: "재생이 느릴 때 프레임을 건너뛰는 방식", opts: DROP_OPTS, get: g_framedrop, set: s_framedrop },
    Row::Section("렌더러 (다음 실행부터 적용)"),
    Row::Choice { label: "영상 출력 (vo)", desc: "영상을 화면에 그리는 방식", opts: VO_OPTS, get: g_vo, set: s_vo },
    Row::Choice { label: "그래픽 API", desc: "영상이 안 나오면 d3d11을 선택해 보세요.", opts: API_OPTS, get: g_gpu_api, set: s_gpu_api },
    Row::Choice { label: "그래픽 컨텍스트", desc: "고급 옵션입니다. 잘못 고르면 영상이 안 나옵니다.", opts: CTX_OPTS, get: g_gpu_ctx, set: s_gpu_ctx },
    Row::Choice { label: "화질 프리셋", desc: "여러 화질 옵션을 한 번에 바꿉니다.", opts: PROFILE_OPTS, get: g_profile, set: s_profile },
    Row::Section("초기화"),
    Row::Button { label: "영상 탭 전체 기본값으로", desc: "모든 하위 탭의 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_video },
];

static SCALE_OPTS: &[&str] = &["bilinear (기본, 빠름)", "spline36", "lanczos", "ewa_lanczos", "ewa_lanczossharp (고화질)"];
static CSCALE_OPTS: &[&str] = &["bilinear (기본)", "spline36", "lanczos", "ewa_lanczos"];
static DSCALE_OPTS: &[&str] = &["확대와 같음 (기본)", "bilinear", "mitchell", "catmull_rom", "lanczos"];
static TSCALE_OPTS: &[&str] = &["oversample (기본)", "linear", "mitchell", "catmull_rom"];
static DITHER_OPTS: &[&str] = &["끔 (기본)", "자동", "8비트"];
static VSYNC_OPTS: &[&str] = &["오디오 기준 (기본)", "화면 주사율에 맞춤"];
static LEVELS_OPTS: &[&str] = &["자동 (기본)", "제한 (16-235)", "전체 (0-255)"];
pub(crate) static ASPECT_OPTS: &[&str] = &["원본 (기본)", "16:9", "4:3", "21:9", "1:1", "2.35:1"];
pub(crate) static ROTATE_OPTS: &[&str] = &["0도", "90도", "180도", "270도"];
static TONE_OPTS: &[&str] = &["자동 (mpv 기본)", "BT.2390", "Spline", "Hable", "Reinhard", "Mobius"]; // main.rs TONEMAPS 와 같은 순서
static PEAK_COMP_OPTS: &[&str] = &["자동 (기본)", "켬", "끔"];
static TARGET_PEAK_OPTS: &[&str] = &["자동 (기본)", "100 nit", "203 nit", "400 nit", "600 nit", "1000 nit"];
static CS_HINT_OPTS: &[&str] = &["자동 (기본)", "끔", "켬"];

static PIC: &[Row] = &[
    Row::Section("스케일링"),
    Row::Choice { label: "확대 알고리즘 (scale)", desc: "영상을 키울 때 쓰는 방식", opts: SCALE_OPTS, get: g_q_scale, set: s_q_scale },
    Row::Choice { label: "축소 알고리즘 (dscale)", desc: "영상을 줄일 때 쓰는 방식", opts: DSCALE_OPTS, get: g_q_dscale, set: s_q_dscale },
    Row::Choice { label: "색 보간 (cscale)", desc: "색 정보를 키울 때 쓰는 방식", opts: CSCALE_OPTS, get: g_q_cscale, set: s_q_cscale },
    Row::Toggle { label: "축소 시 정확한 보정", desc: "영상을 줄일 때 화질 손실을 줄입니다.", get: g_q_correct_ds, set: s_q_correct_ds },
    Row::Toggle { label: "시그모이드 확대", desc: "확대할 때 가장자리 번짐(링잉)을 줄입니다.", get: g_q_sigmoid, set: s_q_sigmoid },
    Row::Section("화질 보정"),
    Row::Toggle { label: "밴딩 제거 (deband)", desc: "하늘 같은 그라데이션의 줄무늬를 줄입니다.", get: g_q_deband, set: s_q_deband },
    Row::Choice { label: "디더링 깊이", desc: "색 단계 표현을 부드럽게 하는 방식", opts: DITHER_OPTS, get: g_q_dither, set: s_q_dither },
    Row::Toggle { label: "디인터레이스", desc: "인터레이스 영상의 가로줄을 없앱니다.", get: g_q_deint, set: s_q_deint },
    Row::Section("프레임 부드러움"),
    Row::Choice { label: "프레임 동기화", desc: "보간을 쓰려면 주사율에 맞춤이 필요합니다.", opts: VSYNC_OPTS, get: g_q_vsync, set: s_q_vsync },
    Row::Toggle { label: "프레임 보간", desc: "움직임을 부드럽게 합니다. (주사율 맞춤 필요)", get: g_q_interp, set: s_q_interp },
    Row::Choice { label: "보간 필터 (tscale)", desc: "프레임 보간에 쓰는 방식", opts: TSCALE_OPTS, get: g_q_tscale, set: s_q_tscale },
    Row::Section("색 조절"),
    Row::Number { label: "밝기", desc: "-100 ~ 100 (0이 기본)", min: -100, max: 100, step: 5, edit: true, unit: "", get: g_q_bright, set: s_q_bright, enabled: None },
    Row::Number { label: "대비", desc: "-100 ~ 100 (0이 기본)", min: -100, max: 100, step: 5, edit: true, unit: "", get: g_q_contrast, set: s_q_contrast, enabled: None },
    Row::Number { label: "채도", desc: "-100 ~ 100 (0이 기본)", min: -100, max: 100, step: 5, edit: true, unit: "", get: g_q_sat, set: s_q_sat, enabled: None },
    Row::Number { label: "감마", desc: "-100 ~ 100 (0이 기본)", min: -100, max: 100, step: 5, edit: true, unit: "", get: g_q_gamma, set: s_q_gamma, enabled: None },
    Row::Number { label: "색조", desc: "-100 ~ 100 (0이 기본)", min: -100, max: 100, step: 5, edit: true, unit: "", get: g_q_hue, set: s_q_hue, enabled: None },
    Row::Choice { label: "출력 색 범위", desc: "영상이 뿌옇거나 너무 진하면 바꿔 보세요.", opts: LEVELS_OPTS, get: g_q_levels, set: s_q_levels },
    Row::Section("HDR"),
    Row::Choice { label: "HDR→SDR 톤매핑", desc: "HDR 영상이 어둡거나 색이 바랠 때 바꿔 보세요.", opts: TONE_OPTS, get: g_tonemap, set: s_tonemap },
    Row::Choice { label: "최대 밝기 자동 감지", desc: "장면마다 밝기를 분석해 톤매핑에 씁니다.", opts: PEAK_COMP_OPTS, get: g_q_peak_comp, set: s_q_peak_comp },
    Row::Choice { label: "목표 밝기 (target-peak)", desc: "톤매핑 결과의 최대 밝기", opts: TARGET_PEAK_OPTS, get: g_q_target_peak, set: s_q_target_peak },
    Row::Choice { label: "HDR 신호 출력", desc: "HDR 모니터에 HDR 신호를 그대로 보냅니다.", opts: CS_HINT_OPTS, get: g_q_cs_hint, set: s_q_cs_hint },
    Row::Section("초기화"),
    Row::Button { label: "화질 · 색 탭 전체 기본값으로", desc: "모든 하위 탭의 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_pic },
];

static CHANNEL_OPTS: &[&str] = &["자동", "스테레오 (기본)", "5.1", "7.1"];
static RATE_OPTS: &[&str] = &["자동 (기본)", "44100 Hz", "48000 Hz", "96000 Hz", "192000 Hz"];
static SPDIF_OPTS: &[&str] = &["끔 (기본)", "AC3, DTS", "AC3, DTS, E-AC3, DTS-HD, TrueHD"];
static VMAX_OPTS: &[&str] = &["100% (기본)", "130%", "150%", "200%"];
static ANORM_OPTS: &[&str] = &["끔", "loudnorm (방송 표준)", "dynaudnorm (빠른 보정, 기본)"];
static RGAIN_OPTS: &[&str] = &["끔 (기본)", "트랙 기준", "앨범 기준"];
static EQ_OPTS: &[&str] = &["끔 (기본)", "저음 강조", "고음 강조", "음성 강조", "저음 + 고음 강조"];
static GAPLESS_OPTS: &[&str] = &["약하게 (기본)", "켬", "끔"];
static ADISPLAY_OPTS: &[&str] = &["내장 우선 (기본)", "외부 우선", "표시 안 함"];

static AUDIO: &[Row] = &[
    Row::Section("출력"),
    Row::Choice { label: "출력 장치", desc: "소리를 내보낼 장치를 고릅니다. (바로 적용)", opts: AUDIO_DEV_OPTS, get: g_audio_dev, set: s_audio_dev },
    Row::Toggle { label: "WASAPI 독점 모드", desc: "장치를 독점해 음질을 높입니다. (다음 파일부터)", get: g_q_excl, set: s_q_excl },
    Row::Choice { label: "출력 채널", desc: "기본은 스테레오 다운믹스입니다.\n5.1/7.1 스피커를 쓸 때만 바꾸세요. (다음 파일부터)", opts: CHANNEL_OPTS, get: g_q_channels, set: s_q_channels },
    Row::Choice { label: "샘플레이트", desc: "자동이면 소리 원본에 맞춥니다. (다음 파일부터)", opts: RATE_OPTS, get: g_q_samplerate, set: s_q_samplerate },
    Row::Choice { label: "패스스루 (S/PDIF)", desc: "HDMI · 광 출력으로 원본을 보냅니다. (다음 파일부터)", opts: SPDIF_OPTS, get: g_q_spdif, set: s_q_spdif },
    Row::Toggle { label: "장치 오류 시 무음으로 계속", desc: "장치를 열지 못해도 영상은 계속 재생합니다.", get: g_q_afallback, set: s_q_afallback },
    Row::Toggle { label: "다운믹스 음량 보정", desc: "5.1 등을 스테레오로 섞을 때 음량을 맞춥니다.", get: g_q_downmix, set: s_q_downmix },
    Row::Section("언어와 외부 오디오"),
    Row::Choice { label: "선호 오디오 언어 1순위", desc: "오디오 트랙이 여러 개일 때 먼저 고를 언어", opts: LANG_OPTS, get: g_alang, set: s_alang },
    Row::Choice { label: "선호 오디오 언어 2순위", desc: "1순위 언어의 트랙이 없을 때 고를 언어", opts: LANG_SUB_OPTS, get: g_alang2, set: s_alang2 },
    Row::Choice { label: "선호 오디오 언어 3순위", desc: "2순위 언어의 트랙이 없을 때 고를 언어", opts: LANG_SUB_OPTS, get: g_alang3, set: s_alang3 },
    Row::Choice { label: "외부 오디오 자동 불러오기", desc: "영상 옆에서 오디오 파일을 찾는 범위", opts: AUTO_OPTS, get: g_audio_auto, set: s_audio_auto },
    Row::Section("음량"),
    Row::Choice { label: "최대 볼륨", desc: "볼륨 슬라이더와 키로 올릴 수 있는 한계", opts: VMAX_OPTS, get: g_q_vmax, set: s_q_vmax },
    Row::Choice { label: "음량 평준화", desc: "영상마다 다른 소리 크기를 맞춥니다.", opts: ANORM_OPTS, get: g_q_anorm, set: s_q_anorm },
    Row::Toggle { label: "컴프레서", desc: "큰 소리와 작은 소리의 차이를 줄입니다.", get: g_q_comp, set: s_q_comp },
    Row::Choice { label: "태그 음량 맞춤 (ReplayGain)", desc: "음악 파일 태그의 음량 정보를 따릅니다.", opts: RGAIN_OPTS, get: g_q_rgain, set: s_q_rgain },
    Row::Section("소리 효과"),
    Row::Choice { label: "이퀄라이저", desc: "자주 쓰는 음색 프리셋", opts: EQ_OPTS, get: g_q_eq, set: s_q_eq },
    Row::Section("싱크와 재생"),
    Row::Number { label: "오디오 싱크", desc: "+ 이면 영상이, - 이면 소리가 늦어집니다.", min: -2000, max: 2000, step: 50, edit: true, unit: "ms", get: g_q_adelay, set: s_q_adelay, enabled: None },
    Row::Toggle { label: "배속 시 음높이 유지", desc: "빠르게 또는 느리게 재생해도 음높이를 유지합니다.", get: g_q_pitch, set: s_q_pitch },
    Row::Choice { label: "곡 사이 끊김 없이 재생", desc: "음악 재생목록에서 곡 사이의 끊김을 줄입니다.", opts: GAPLESS_OPTS, get: g_q_gapless, set: s_q_gapless },
    Row::Choice { label: "앨범 아트 표시", desc: "음악 파일을 열었을 때 보여줄 그림 (다음 파일부터)", opts: ADISPLAY_OPTS, get: g_q_adisplay, set: s_q_adisplay },
    Row::Section("초기화"),
    Row::Button { label: "오디오 탭 전체 기본값으로", desc: "모든 하위 탭의 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_audio },
];

static SFONT_OPTS: &[&str] = &["맑은 고딕 (기본)", "굴림", "돋움", "바탕", "나눔고딕 (설치된 경우)", "Segoe UI", "Arial"];
/// 빈 목록은 "기본 글꼴 + 설치된 모든 글꼴"이라는 표시다(choice_opts 에서 실제 목록으로 바꾼다)
static SUB_FONT_OPTS: &[&str] = &[];

unsafe extern "system" fn collect_font(lf: *const LOGFONTW, _tm: *const TEXTMETRICW, _kind: u32, lparam: LPARAM) -> i32 {
    let set = &mut *(lparam.0 as *mut std::collections::BTreeSet<String>);
    let face = &(*lf).lfFaceName;
    let n = face.iter().position(|&c| c == 0).unwrap_or(face.len());
    let name = String::from_utf16_lossy(&face[..n]);
    if !name.is_empty() && !name.starts_with('@') {
        set.insert(name);
    }
    1
}

/// 자막 글꼴 목록: 앞은 기존 SFONT_OPTS, 그 아래는 설치된 글꼴(처음 쓸 때 한 번 읽는다)
fn sub_font_list() -> &'static [&'static str] {
    static LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let mut set = std::collections::BTreeSet::<String>::new();
        unsafe {
            let lf = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
            let dc = GetDC(None);
            EnumFontFamiliesExW(dc, &lf, Some(collect_font), LPARAM(&mut set as *mut _ as isize), 0);
            ReleaseDC(None, dc);
        }
        let preset = ["맑은 고딕", "Malgun Gothic", "굴림", "Gulim", "돋움", "Dotum", "바탕", "Batang", "나눔고딕", "NanumGothic", "Segoe UI", "Arial"];
        let mut v: Vec<&'static str> = SFONT_OPTS.to_vec();
        v.extend(set.into_iter().filter(|n| !preset.contains(&n.as_str())).map(|n| &*Box::leak(n.into_boxed_str())));
        v
    })
}

/// 출력 장치 선택 상자 표시: 실제 항목은 audio_dev_list() 가 돌려준다
static AUDIO_DEV_OPTS: &[&str] = &["(출력 장치 목록)"];

thread_local! {
    /// 출력 장치 선택 상자의 항목과 같은 순서의 mpv 장치 이름("auto" 가 맨 앞)
    static AUDIO_NAMES: RefCell<Vec<String>> = RefCell::new(Vec::new());
    /// 출력 장치 선택 상자에 보여줄 글자(장치 목록이 실제로 바뀔 때만 새로 만든다)
    static AUDIO_LABELS: RefCell<&'static [&'static str]> = RefCell::new(&[]);
}

/// mpv 에서 지금 연결된 출력 장치를 다시 읽는다
fn audio_dev_refresh() {
    let cur = audio_dev();
    let mut names: Vec<String> = vec!["auto".to_string()];
    let mut labels: Vec<String> = vec!["자동 (기본 장치)".to_string()];
    for d in audio_devices() {
        if d.name == "auto" {
            continue;
        }
        names.push(d.name);
        labels.push(d.desc);
    }
    if !cur.is_empty() && !names.contains(&cur) {
        labels.push(format!("{} (연결 안 됨)", cur));
        names.push(cur);
    }
    let same_names = AUDIO_NAMES.with(|n| *n.borrow() == names);
    let same_labels = AUDIO_LABELS.with(|l| {
        let l = l.borrow();
        l.len() == labels.len() && l.iter().zip(labels.iter()).all(|(a, b)| *a == b.as_str())
    });
    if same_names && same_labels {
        return;
    }
    let leaked: Vec<&'static str> = labels.into_iter().map(|t| &*Box::leak(t.into_boxed_str())).collect();
    let leaked: &'static [&'static str] = Box::leak(leaked.into_boxed_slice());
    AUDIO_NAMES.with(|n| *n.borrow_mut() = names);
    AUDIO_LABELS.with(|l| *l.borrow_mut() = leaked);
}

fn is_audio_opts(opts: &[&str]) -> bool {
    std::ptr::eq(opts, AUDIO_DEV_OPTS)
}

fn audio_dev_list() -> &'static [&'static str] {
    if AUDIO_NAMES.with(|n| n.borrow().is_empty()) {
        audio_dev_refresh();
    }
    AUDIO_LABELS.with(|l| *l.borrow())
}

fn g_audio_dev() -> usize {
    audio_dev_list();
    let cur = audio_dev();
    if cur.is_empty() {
        return 0;
    }
    AUDIO_NAMES.with(|n| n.borrow().iter().position(|x| *x == cur).unwrap_or(0))
}

/// 고른 출력 장치를 바로 적용하고 저장한다
fn s_audio_dev(k: usize) {
    let Some(name) = AUDIO_NAMES.with(|n| n.borrow().get(k).cloned()) else { return };
    if name == "auto" {
        set_audio_dev("");
        mpv_cmd("set", &["audio-device", "auto"]);
    } else {
        set_audio_dev(&name);
        mpv_cmd("set", &["audio-device", name.as_str()]);
    }
    apply(|_| {});
}

/// 선택 상자에 실제로 보여줄 항목
fn choice_opts(opts: &'static [&'static str]) -> &'static [&'static str] {
    if opts.is_empty() {
        sub_font_list()
    } else if std::ptr::eq(opts, AUDIO_DEV_OPTS) {
        audio_dev_list()
    } else if std::ptr::eq(opts, TPAR_OPTS) {
        parallel_list()
    } else if std::ptr::eq(opts, WLANG_OPTS) && subgen::settings().t2 {
        t2_lang_list()
    } else {
        opts
    }
}

/// Transcribe 를 골랐을 때의 인식 언어 목록(subgen::lang_list() 와 같은 순서)
fn t2_lang_list() -> &'static [&'static str] {
    static LIST: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| subgen::lang_list().into_iter().map(|i| subgen::LANG_LABELS[i]).collect())
}

fn parallel_list() -> &'static [&'static str] {
    macro_rules! list {
        ($n:literal) => {
            &[concat!("자동 (권장 ", $n, "줄)"), "1줄", "2줄", "4줄", "6줄", "8줄"]
        };
    }
    match translate::suggested_lines() {
        1 => list!("1"),
        2 => list!("2"),
        4 => list!("4"),
        6 => list!("6"),
        _ => list!("8"),
    }
}

// 색 목록은 주소(ptr::eq)로 구분한다
static SCOLOR_OPTS: [&str; 6] = ["흰색 (기본)", "노랑", "연두", "하늘", "연회색", "직접 선택..."];
static SUB_BCOLOR_OPTS: [&str; 5] = ["검정 (기본)", "진한 회색", "흰색", "남색", "직접 선택..."];
static SBCOLOR_OPTS: [&str; 5] = ["검정 (기본)", "진한 회색", "흰색", "남색", "직접 선택..."];
static SALIGN_OPTS: &[&str] = &["가운데 (기본)", "왼쪽", "오른쪽"];
static SJUSTIFY_OPTS: &[&str] = &["자동 (기본)", "왼쪽", "가운데", "오른쪽"];
static SASS_OPTS: &[&str] = &["파일의 스타일 우선 (기본)", "위 설정으로 덮어쓰기", "스타일 모두 제거"];
static SCP_OPTS: &[&str] = &["한국어 자동 (UTF-8, 아니면 CP949)", "UTF-8만", "일본어 (Shift_JIS)", "중국어 간체 (GBK)", "중국어 번체 (Big5)", "서유럽 (CP1252)"];
static WLANG_OPTS: &[&str] = &subgen::LANG_LABELS;
static WMODE_OPTS: &[&str] = &["사용 안 함", "사용 (직접 시작)", "자막 없으면 자동"]; // subgen::MODE_* 순서
static RECOG_OPTS: &[&str] = &["Transcribe (권장)", "Whisper"];
static TDEV_OPTS: &[&str] = &["자동 (권장)", "그래픽카드만", "CPU만"]; // translate::DEV_* 순서
// 첫 항목에 이 PC 의 권장 줄 수를 붙여 보여준다(choice_opts)
static TPAR_OPTS: &[&str] = &["자동", "1줄", "2줄", "4줄", "6줄", "8줄"]; // translate::PARALLEL 순서
static SEC_OPTS: &[&str] = &["끔 (기본)", "자동 선택"];

static SUBS: &[Row] = &[
    Row::Section("표시"),
    Row::Toggle { label: "자막 표시", desc: "끄면 자막을 숨긴 채 시작합니다. (V 키로 그때그때 전환)", get: g_q_sub_vis, set: s_q_sub_vis },
    Row::Number { label: "기본 자막 싱크", desc: "0이 아니면 파일을 열 때마다 이 값으로 시작합니다. (Z / X 키: 0.1초)", min: -5000, max: 5000, step: 100, edit: true, unit: "ms", get: g_q_sub_delay, set: s_q_sub_delay, enabled: None },
    Row::Choice { label: "보조 자막 (이중 자막)", desc: "자막 트랙이 둘 이상이면 두 번째 자막을 함께 보여줍니다.", opts: SEC_OPTS, get: g_q_sec_sub, set: s_q_sec_sub },
    Row::Number { label: "보조 자막 위치", desc: "0은 화면 맨 위, 100은 맨 아래", min: 0, max: 100, step: 5, edit: true, unit: "", get: g_q_sec_pos, set: s_q_sec_pos, enabled: None },
    Row::Section("언어와 외부 자막"),
    Row::Choice { label: "선호 자막 언어 1순위", desc: "자막 트랙이 여러 개일 때 먼저 고를 언어", opts: LANG_OPTS, get: g_slang, set: s_slang },
    Row::Choice { label: "선호 자막 언어 2순위", desc: "1순위 언어의 트랙이 없을 때 고를 언어", opts: LANG_SUB_OPTS, get: g_slang2, set: s_slang2 },
    Row::Choice { label: "선호 자막 언어 3순위", desc: "2순위 언어의 트랙이 없을 때 고를 언어", opts: LANG_SUB_OPTS, get: g_slang3, set: s_slang3 },
    Row::Choice { label: "외부 자막 자동 불러오기", desc: "영상 옆에서 자막 파일을 찾는 범위", opts: AUTO_OPTS, get: g_sub_auto, set: s_sub_auto },
    Row::Section("글꼴"),
    Row::Choice { label: "글꼴", desc: "설치되어 있지 않은 글꼴은 기본 글꼴로 대체됩니다.", opts: SUB_FONT_OPTS, get: g_q_sfont, set: s_q_sfont },
    Row::Number { label: "글자 크기", desc: "기본 38", min: 20, max: 120, step: 1, edit: true, unit: "", get: g_q_sfsize, set: s_q_sfsize, enabled: None },
    Row::Toggle { label: "굵게", desc: "자막을 굵은 글씨로 표시합니다. (기본 켬)", get: g_q_sbold, set: s_q_sbold },
    Row::Toggle { label: "기울임", desc: "자막을 기울여 표시합니다.", get: g_q_sitalic, set: s_q_sitalic },
    Row::Choice { label: "글자 색", desc: "자막 글자의 색", opts: &SCOLOR_OPTS, get: g_q_scolor, set: s_q_scolor },
    Row::Section("외곽선과 그림자"),
    Row::Choice { label: "외곽선 색", desc: "글자 둘레의 테두리 색", opts: &SUB_BCOLOR_OPTS, get: g_q_sbcolor, set: s_q_sbcolor },
    Row::Number { label: "외곽선 두께", desc: "0이면 외곽선을 그리지 않습니다.", min: 0, max: 10, step: 1, edit: true, unit: "", get: g_q_sbsize, set: s_q_sbsize, enabled: None },
    Row::Number { label: "그림자 거리", desc: "0이면 그림자가 없습니다.", min: 0, max: 10, step: 1, edit: true, unit: "", get: g_q_sshadow, set: s_q_sshadow, enabled: None },
    Row::Number { label: "흐림", desc: "외곽선과 그림자를 부드럽게 번지게 합니다.", min: 0, max: 10, step: 1, edit: true, unit: "", get: g_q_sblur, set: s_q_sblur, enabled: None },
    Row::Section("위치와 크기"),
    Row::Number { label: "세로 위치", desc: "100이 맨 아래, 0이 맨 위 (ASS 자막은 덮어쓰기를 켰을 때)", min: 0, max: 100, step: 1, edit: true, unit: "", get: g_q_spos, set: s_q_spos, enabled: None },
    Row::Number { label: "아래 여백", desc: "화면 아래쪽과 자막 사이의 간격 (기본 22)", min: 0, max: 200, step: 2, edit: true, unit: "", get: g_q_smargin_y, set: s_q_smargin_y, enabled: None },
    Row::Number { label: "좌우 여백", desc: "화면 양쪽과 자막 사이의 간격 (기본 19)", min: 0, max: 200, step: 5, edit: true, unit: "", get: g_q_smargin_x, set: s_q_smargin_x, enabled: None },
    Row::Number { label: "크기 배율", desc: "글자 크기에 곱하는 배율 (100%가 기본)", min: 30, max: 300, step: 10, edit: true, unit: "%", get: g_q_sscale, set: s_q_sscale, enabled: None },
    Row::Toggle { label: "창 크기에 맞춰 크기 조절", desc: "끄면 창 크기와 상관없이 같은 크기로 표시합니다.", get: g_q_sbywin, set: s_q_sbywin },
    Row::Choice { label: "가로 정렬", desc: "자막을 놓을 가로 위치", opts: SALIGN_OPTS, get: g_q_salign, set: s_q_salign },
    Row::Choice { label: "줄 맞춤", desc: "여러 줄 자막의 줄 정렬", opts: SJUSTIFY_OPTS, get: g_q_sjustify, set: s_q_sjustify },
    Row::Toggle { label: "자막을 영상에 합성", desc: "자막도 영상의 색 처리를 함께 거칩니다. (기본 끔)", get: g_q_sblend, set: s_q_sblend },
    Row::Toggle { label: "자막을 영상 안쪽에 표시", desc: "검은 여백을 쓰지 않고 영상 화면 안에 표시합니다.\nASS 자막에는 적용되지 않을 수 있습니다. (기본 끔)", get: g_q_sinside, set: s_q_sinside },
    Row::Section("자막 파일 처리"),
    Row::Choice { label: "ASS 자막 스타일", desc: "ASS/SSA 자막에 위 글꼴 · 색 설정을 적용할지 정합니다.", opts: SASS_OPTS, get: g_q_sass, set: s_q_sass },
    Row::Choice { label: "문자 인코딩", desc: "글자가 깨져 보이면 바꿔 보세요. (다음에 여는 자막부터)", opts: SCP_OPTS, get: g_q_scodepage, set: s_q_scodepage },
    Row::Toggle { label: "청각장애인용 설명 제거", desc: "[박수], (음악) 같은 소리 설명 줄을 숨깁니다.", get: g_q_ssdh, set: s_q_ssdh },
    Row::Section("자막 자동 생성"),
    Row::Choice { label: "자막 자동 생성", desc: "직접 시작은 G 키나 메뉴, 자동은 자막이 없는 영상을 열 때 시작합니다.", opts: WMODE_OPTS, get: g_w_mode, set: s_w_mode },
    Row::Choice { label: "인식 엔진", desc: "Transcribe는 한국어·영어 등 14개 언어만 지원하며 엔진과 모델은 구성 요소 관리에서 받습니다.", opts: RECOG_OPTS, get: g_w_recog, set: s_w_recog },
    Row::Toggle { label: "실시간 자막 표시", desc: "재생 위치부터 짧은 구간씩 인식해 만들어지는 대로 표시합니다. 그래픽 카드 사용을 권장합니다.", get: g_w_live, set: s_w_live },
    Row::Button { label: "구성 요소 관리", desc: "엔진, 모델, ffmpeg를 내려받고 고릅니다.", btn: "열기", run: run_components },
    Row::Button { label: "인식 모델", desc: "지금 고른 인식 엔진의 음성 인식 모델을 고릅니다.", btn: "선택", run: run_pick_whisper_model },
    Row::Choice { label: "인식 언어", desc: "영상 속 말의 언어. 잘못 인식하면 직접 고르세요.", opts: WLANG_OPTS, get: g_w_lang, set: s_w_lang },
    Row::Toggle { label: "무음 구간 감지 (VAD)", desc: "소리 없는 구간을 건너뜁니다. VAD 모델(ggml-silero-*.bin)이 필요합니다.", get: g_w_vad, set: s_w_vad },
    Row::Button { label: "ffmpeg.exe 위치", desc: "자동으로 못 찾을 때 직접 지정합니다.", btn: "지정", run: run_pick_ffmpeg },
    Row::Button { label: "whisper-cli.exe 위치", desc: "자동으로 못 찾을 때 직접 지정합니다.", btn: "지정", run: run_pick_whisper },
    Row::Button { label: "필요한 파일 확인", desc: "ffmpeg, whisper-cli, 모델이 잘 찾아지는지 보여줍니다.", btn: "확인", run: run_whisper_report },
    Row::Button { label: "모델 폴더 열기", desc: "지금 고른 인식 엔진의 모델 폴더를 엽니다. (whisper 또는 transcribe 의 models)", btn: "열기", run: run_whisper_models_dir },
    Row::Section("자막 번역 (로컬 AI)"),
    Row::Toggle { label: "생성 후 자동 번역", desc: "자막 생성이 끝나면 한국어로 번역합니다. (기본 끔)", get: g_t_auto, set: s_t_auto },
    Row::Choice { label: "번역 연산 장치", desc: "자동은 그래픽 메모리가 모자라면 일반 메모리를 함께 씁니다.", opts: TDEV_OPTS, get: g_t_dev, set: s_t_dev },
    Row::Choice { label: "동시 번역 줄 수", desc: "많을수록 빠를 수 있지만 그래픽 메모리를 더 씁니다.", opts: TPAR_OPTS, get: g_t_par, set: s_t_par },
    Row::Button { label: "번역 구성 요소", desc: "번역 엔진과 모델을 내려받고 고릅니다.", btn: "열기", run: run_components },
    Row::Section("초기화"),
    Row::Button { label: "자막 탭 전체 기본값으로", desc: "모든 하위 탭의 설정을 처음 상태로 되돌립니다. (추가 인수는 유지)", btn: "초기화", run: run_reset_sub },
];

/// 하위 탭: (이름, 그 안에 넣을 구역 제목)
type SubPages = &'static [(&'static str, &'static [&'static str])];

static VIDEO_PAGES: SubPages = &[
    ("화면 배치", &["화면 배치"]),
    ("디코딩", &["디코딩"]),
    ("렌더러", &["렌더러 (다음 실행부터 적용)"]),
];
static PIC_PAGES: SubPages = &[
    ("색 조절", &["색 조절"]),
    ("HDR", &["HDR"]),
    ("스케일링 · 보정", &["스케일링", "화질 보정"]),
    ("부드러움", &["프레임 부드러움"]),
];
static AUDIO_PAGES: SubPages = &[
    ("출력", &["출력"]),
    ("언어 · 외부", &["언어와 외부 오디오"]),
    ("음량 · 효과", &["음량", "소리 효과"]),
    ("싱크 · 재생", &["싱크와 재생"]),
];
static KEY_PAGES: SubPages = &[
    ("단축키", &["재생과 이동", "소리와 속도", "자막", "OSD 메시지", "컨트롤 바", "화면과 기타", "영상 폭/높이 조절", "확대 / 화면 채우기", "색 조절", "오디오 싱크", "화면 크기", "바꿀 수 없는 키"]),
    ("마우스", &["마우스"]),
];
static SHOT_PAGES: SubPages = &[
    ("저장 · 화질", &["저장", "형식과 화질", "내용"]),
    ("전체 장면 스냅샷", &["전체 장면 스냅샷"]),
];
static GENERAL_PAGES: SubPages = &[
    ("화면 · 시작", &["화면", "시작과 창", "설정 파일"]),
    ("재생 목록 창", &["재생 목록 창"]),
    ("테마", &["테마"]),
];
static SUB_PAGES: SubPages = &[
    ("표시 · 언어", &["표시", "언어와 외부 자막"]),
    ("글꼴 · 모양", &["글꼴", "외곽선과 그림자"]),
    ("위치 · 파일", &["위치와 크기", "자막 파일 처리"]),
    ("자막 자동 생성", &["자막 자동 생성"]),
    ("자막 번역", &["자막 번역 (로컬 AI)"]),
];
/// 하위 탭이 있는 탭: (탭 이름, 항목 표, 하위 탭 목록)
static SUB_GROUPS: [(&str, &[Row], SubPages); SUB_GROUP_N] = [("일반", GENERAL, GENERAL_PAGES), ("영상", VIDEO, VIDEO_PAGES), ("화질 · 색", PIC, PIC_PAGES), ("오디오", AUDIO, AUDIO_PAGES), ("자막", SUBS, SUB_PAGES), ("스크린샷", SHOTS, SHOT_PAGES), ("단축키 · 마우스", KEYS, KEY_PAGES)];
const SUB_GROUP_N: usize = 7;
/// 하위 탭 줄의 높이(96 DPI 기준)
const SUB_H: i32 = 36;

static SUB_PAGE_ROWS: std::sync::OnceLock<Vec<Vec<Vec<Row>>>> = std::sync::OnceLock::new();

/// 탭별 · 하위 탭별 항목
fn sub_page_rows() -> &'static [Vec<Vec<Row>>] {
    SUB_PAGE_ROWS.get_or_init(|| {
        SUB_GROUPS
            .iter()
            .map(|&(_, rows, pages)| {
                pages
                    .iter()
                    .map(|(_, sections)| {
                        let mut take = false;
                        rows.iter()
                            .filter(|r| {
                                if let Row::Section(t) = r {
                                    take = *t == "초기화" || sections.contains(t);
                                }
                                take
                            })
                            .copied()
                            .collect()
                    })
                    .collect()
            })
            .collect()
    })
}

/// 하위 탭이 있는 탭이면 SUB_GROUPS 의 번호
fn sub_group(tab: usize) -> Option<usize> {
    let name = TABS[tab.min(TABS.len() - 1)].name;
    SUB_GROUPS.iter().position(|g| g.0 == name)
}

/// 지금 보고 있는 화면의 항목(줄 번호는 이 목록 기준)
fn rows_of(ui: &Ui) -> &'static [Row] {
    match sub_group(ui.tab) {
        Some(g) => {
            let pages = &sub_page_rows()[g];
            &pages[ui.sub[g].min(pages.len() - 1)]
        }
        None => TABS[ui.tab.min(TABS.len() - 1)].rows,
    }
}

/// 항목이 시작하는 높이(96 DPI 기준)
fn head_h(rows: &[Row]) -> i32 {
    let sub = SUB_PAGE_ROWS.get().is_some_and(|p| p.iter().flatten().any(|v| std::ptr::eq(v.as_ptr(), rows.as_ptr())));
    HEAD_H + if sub { SUB_H } else { 0 }
}

/// 하위 탭 버튼의 위치
fn sub_tab_rect(i: usize, n: usize, d: u32, cw: i32) -> RECT {
    let (x0, x1) = (sc(NAV_W + PAD, d), cw - sc(PAD, d));
    let n = n as i32;
    let gap = sc(4, d);
    let at = |k: i32| x0 + (x1 - x0 + gap) * k / n;
    rect(at(i as i32), sc(HEAD_H - 8, d), at(i as i32 + 1) - gap, sc(HEAD_H + 22, d))
}

pub(crate) static HIDE_OPTS: &[&str] = &["0.5초", "1초 (기본)", "1.5초", "2.5초", "4초", "6초", "10초"];
static CLICK_OPTS: &[&str] = &["아무것도 안 함 (기본)", "재생 / 일시정지"];
static DBL_OPTS: &[&str] = &["전체 화면 (기본)", "재생 / 일시정지", "아무것도 안 함"];
static WHEEL_OPTS: &[&str] = &["볼륨 조절 (기본)", "앞뒤로 이동", "아무것도 안 함"];
static SKIN_OPTS: &[&str] = &["플랫 바", "버튼 바", "플로팅 바"];
static THEME_OPTS: &[&str] = &["시스템 설정 (기본)", "항상 어둡게", "항상 밝게"];

static CTLBAR: &[Row] = &[
    Row::Section("컨트롤 바"),
    Row::Number { label: "크기", desc: "화면 아래 컨트롤 바 전체의 크기 (기본 100%)", min: 50, max: 176, step: 1, edit: true, unit: "%", get: g_q_ctl_pct, set: s_q_ctl_pct, enabled: None },
    Row::Number { label: "불투명도", desc: "영상 위에 겹치는 컨트롤 바 · 재생 목록 · 전체 화면 제목 줄 · 시크바 미리보기 말풍선의 바탕 불투명도. 바탕(미리보기는 썸네일 둘레의 테두리 띠)만 투명해지고 아이콘 · 글자 · 시크바 · 버튼 · 썸네일 · 윤곽선은 그대로 선명합니다. (기본 85%)", min: 30, max: 100, step: 1, edit: true, unit: "%", get: g_q_ctl_opacity, set: s_q_ctl_opacity, enabled: None },
    Row::Choice { label: "자동 숨김 시간", desc: "마우스를 움직이지 않거나 바 영역을 벗어나면 타이틀 바 · 컨트롤 바가 사라지기까지의 시간 (창 모드 · 최대화 · 전체 화면 공통)", opts: HIDE_OPTS, get: g_q_ctl_hide, set: s_q_ctl_hide },
    Row::Toggle { label: "창 모드에서 타이틀 바 · 컨트롤 바 고정", desc: "창 모드 · 최대화에서 두 바를 항상 표시하고, 영상은 바를 뺀 영역에 보여줍니다. 전체 화면은 그대로입니다. (기본 끔)", get: g_q_win_fix, set: s_q_win_fix },
    Row::Toggle { label: "빈 화면에서도 자동 숨김", desc: "영상을 불러오지 않은 상태에서도 재생 중처럼 타이틀 바 · 컨트롤 바를 자동으로 숨깁니다. (기본 켬)", get: g_hide_idle, set: s_hide_idle },
    Row::Toggle { label: "일시정지 중에는 항상 표시", desc: "끄면 일시정지 중에도 자동으로 숨깁니다.", get: g_q_ctl_pause, set: s_q_ctl_pause },
    Row::Toggle { label: "시크바 미리보기 (썸네일)", desc: "시크바에 마우스를 올리면 그 위치의 화면과 시간을 말풍선으로 보여줍니다. 끄면 시간만 보여줍니다.", get: g_thumbs, set: s_thumbs },
    Row::Toggle { label: "챕터 표시", desc: "영상에 챕터가 있으면 시크바에 눈금으로 표시합니다. (기본 끔)", get: g_show_chapters, set: s_show_chapters },
    Row::Section("초기화"),
    Row::Button { label: "컨트롤 바 탭 기본값으로", desc: "이 탭의 모든 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_ctl },
];

static OSD_TIME_OPTS: &[&str] = &["0.5초", "1초", "1.5초 (기본)", "2초", "3초", "5초", "10초"];
static OSD_COLOR_OPTS: [&str; 10] = ["흰색", "노랑 (기본)", "연두", "하늘", "주황", "분홍", "빨강", "연회색", "파랑", "직접 선택..."];

/// 색을 고르는 선택 상자의 항목 오른쪽에 보여줄 색 견본(항목 순서와 같다)
const OSD_COLOR_RGB: [(u8, u8, u8); 9] = [(255, 255, 255), (255, 255, 0), (0, 255, 0), (0, 255, 255), (255, 165, 0), (255, 128, 192), (255, 64, 64), (204, 204, 204), (64, 128, 255)];
const SCOLOR_RGB: [(u8, u8, u8); 5] = [(255, 255, 255), (255, 255, 0), (0, 255, 0), (0, 255, 255), (204, 204, 204)];
const SBCOLOR_RGB: [(u8, u8, u8); 4] = [(0, 0, 0), (51, 51, 51), (255, 255, 255), (16, 32, 96)];

fn opt_swatches(opts: &[&str]) -> Option<&'static [(u8, u8, u8)]> {
    if std::ptr::eq(opts, &OSD_COLOR_OPTS) {
        Some(&OSD_COLOR_RGB)
    } else if std::ptr::eq(opts, &SCOLOR_OPTS) {
        Some(&SCOLOR_RGB)
    } else if std::ptr::eq(opts, &SBCOLOR_OPTS) || std::ptr::eq(opts, &SUB_BCOLOR_OPTS) {
        Some(&SBCOLOR_RGB)
    } else {
        None
    }
}

/// 색을 직접 고른 상태면 그 색
fn custom_rgb(opts: &[&str]) -> Option<(u8, u8, u8)> {
    let q = custom_color_q(opts)?;
    let v = cfg().pic[q];
    if v < COLOR_CUSTOM {
        return None;
    }
    let c = u32::from_str_radix(q_value(&Q_DEFS[q], v).trim_start_matches('#'), 16).ok()?;
    Some(((c >> 16) as u8, (c >> 8) as u8, c as u8))
}

/// 접힌 색 상자(자막·OSD)에 보여 줄 색
fn closed_swatch(opts: &[&str], cur: usize) -> Option<(u8, u8, u8)> {
    custom_rgb(opts).or_else(|| opt_swatches(opts)?.get(cur).copied())
}

/// 접힌 선택 상자 왼쪽의 색 견본: 팝업 목록의 견본과 같은 크기(16)·모서리(4)·테두리
unsafe fn draw_swatch(hdc: HDC, cb: &RECT, color: (u8, u8, u8), bg: COLORREF, p: &Pal, dpi: u32) {
    let size = sc(16, dpi);
    let left = cb.left + sc(10, dpi);
    let top = (cb.top + cb.bottom - size) / 2;
    let k = AA_K;
    aa_box(hdc, rect(left, top, left + size, top + size), bg, |mem| {
        let (e, rad) = (size * k, 4 * dpi as i32 * k / 96);
        fill_round(mem, 0, 0, e - 1, e - 1, rad, p.sub);
        fill_round(mem, k, k, e - 1 - k, e - 1 - k, rad - k, rgb(color.0, color.1, color.2));
    });
}

/// 마지막 항목이 "직접 선택..."인 색 목록이면 그 설정 번호
fn custom_color_q(opts: &[&str]) -> Option<usize> {
    if std::ptr::eq(opts, &SCOLOR_OPTS) {
        Some(Q_SCOLOR)
    } else if std::ptr::eq(opts, &SUB_BCOLOR_OPTS) {
        Some(Q_SBCOLOR)
    } else if std::ptr::eq(opts, &OSD_COLOR_OPTS) {
        Some(Q_OSD_COLOR)
    } else if std::ptr::eq(opts, &SBCOLOR_OPTS) {
        Some(Q_OSD_BCOLOR)
    } else {
        None
    }
}

thread_local! {
    /// Windows 색상 창의 "사용자 정의 색" 16칸(프로그램이 켜져 있는 동안 유지)
    static CUSTOM_COLORS: RefCell<[COLORREF; 16]> = RefCell::new([COLORREF(0x00FF_FFFF); 16]);
}

/// Windows 색상 창을 띄워 q 번 색 설정을 고른다
unsafe fn pick_color(owner: HWND, q: usize) {
    use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CHOOSECOLORW, CC_FULLOPEN, CC_RGBINIT};
    let cur = q_value(&Q_DEFS[q], cfg().pic[q]);
    let rgb24 = u32::from_str_radix(cur.trim_start_matches('#'), 16).unwrap_or(0xFFFFFF);
    let swap = |c: u32| ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF);
    let mut custom = CUSTOM_COLORS.with(|c| *c.borrow());
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(swap(rgb24)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    st(|s| s.modal = true);
    let ok = ChooseColorW(&mut cc).as_bool();
    st(|s| s.modal = false);
    CUSTOM_COLORS.with(|c| *c.borrow_mut() = custom);
    if ok {
        set_q(q, COLOR_CUSTOM | swap(cc.rgbResult.0 & 0x00FF_FFFF) as i32);
    }
    let _ = InvalidateRect(owner, None, false);
}

/// 자막 선택 항목의 선택지(우클릭 메뉴가 설정창과 같은 목록을 쓴다)
pub(crate) fn sub_opts(q: usize) -> &'static [&'static str] {
    match q {
        Q_SCOLOR => &SCOLOR_OPTS,
        Q_SBCOLOR => &SUB_BCOLOR_OPTS,
        Q_SALIGN => SALIGN_OPTS,
        Q_SJUSTIFY => SJUSTIFY_OPTS,
        Q_OSD_TIME => OSD_TIME_OPTS,
        Q_OSD_FONT => SFONT_OPTS,
        Q_OSD_COLOR => &OSD_COLOR_OPTS,
        Q_OSD_BCOLOR => &SBCOLOR_OPTS,
        Q_SHOT_TPL => STPL_OPTS,
        Q_SHOT_FMT => SFMT_OPTS,
        Q_SHOT_MODE => SMODE_OPTS,
        _ => &[],
    }
}

/// 우클릭 메뉴의 "직접 선택...": 색상 창을 띄운다
pub(crate) unsafe fn pick_sub_color(main: HWND, q: usize) {
    pick_color(main, q);
    let hwnd = ui_get().hwnd;
    if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
        let _ = InvalidateRect(hwnd, None, false);
    }
}

unsafe fn run_osd_preview(_hwnd: HWND) {
    osd("OSD 메시지 미리보기: 가나다 ABC 123");
}

unsafe fn run_reset_osd(hwnd: HWND) {
    let r = confirm(hwnd, "OSD 메시지", "OSD 메시지 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        for i in Q_NET_END..Q_OSD_END {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    q_apply_range(Q_NET_END, Q_OSD_END, true);
    notify(hwnd, "OSD 메시지", "기본값으로 되돌렸습니다.");
}

static OSD: &[Row] = &[
    Row::Section("표시"),
    Row::Choice { label: "표시 시간", desc: "이어보기 · 자막 · 오디오 변경 같은 안내 문구가 화면에 머무는 시간", opts: OSD_TIME_OPTS, get: g_q_osd_time, set: s_q_osd_time },
    Row::Button { label: "미리보기", desc: "지금 설정으로 OSD 메시지를 한 번 띄웁니다. (영상이 열려 있어야 보입니다)", btn: "표시", run: run_osd_preview },
    Row::Section("글자"),
    Row::Choice { label: "글꼴", desc: "설치되어 있지 않은 글꼴은 기본 글꼴로 대체됩니다.", opts: SFONT_OPTS, get: g_q_osd_font, set: s_q_osd_font },
    Row::Number { label: "글자 크기", desc: "OSD 글자 크기 (기본 25)", min: 20, max: 120, step: 1, edit: true, unit: "", get: g_q_osd_size, set: s_q_osd_size, enabled: None },
    Row::Toggle { label: "굵게", desc: "OSD 글자를 굵게 표시합니다. (기본 켬)", get: g_q_osd_bold, set: s_q_osd_bold },
    Row::Choice { label: "글자 색", desc: "OSD 글자의 색", opts: &OSD_COLOR_OPTS, get: g_q_osd_color, set: s_q_osd_color },
    Row::Section("테두리"),
    Row::Choice { label: "테두리 색", desc: "글자 둘레 윤곽선의 색", opts: &SBCOLOR_OPTS, get: g_q_osd_bcolor, set: s_q_osd_bcolor },
    Row::Number { label: "테두리 두께", desc: "0이면 테두리를 그리지 않습니다. (기본 2)", min: 0, max: 10, step: 1, edit: true, unit: "", get: g_q_osd_bsize, set: s_q_osd_bsize, enabled: None },
    Row::Section("초기화"),
    Row::Button { label: "OSD 메시지 탭 기본값으로", desc: "이 탭의 모든 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_osd },
];

static SFMT_OPTS: &[&str] = &["PNG (기본, 무손실)", "JPEG (작은 용량)", "WebP"];
static SNAP_FMT_OPTS: &[&str] = &["JPG (기본)", "PNG (무손실)"];
static SMODE_OPTS: &[&str] = &["영상 + 자막 (기본)", "영상만", "창 그대로 (자막 · OSD 포함)"];
static STPL_OPTS: &[&str] = &["영상이름_재생시간 (기본)", "영상이름_재생시간_번호", "영상이름_번호", "shot_날짜시간_번호"];
static CACHE_OPTS: &[&str] = &["자동 (기본)", "항상 켬", "끔"];
static CSECS_OPTS: &[&str] = &["제한 없음 (기본)", "10초", "30초", "60초", "300초"];
static DMXB_OPTS: &[&str] = &["150 MB (기본)", "300 MB", "500 MB", "1 GB"];
static DMXBK_OPTS: &[&str] = &["150 MB (기본)", "50 MB", "300 MB", "500 MB"];
static DMXA_OPTS: &[&str] = &["1초 (기본)", "10초", "30초", "60초"];
static UA_OPTS: &[&str] = &["기본 (libmpv)", "Chrome 브라우저처럼", "Firefox 브라우저처럼"];

static SHOTS: &[Row] = &[
    Row::Section("저장"),
    Row::Button { label: "저장 폴더", desc: "스크린샷(S 키)이 저장되는 폴더를 고릅니다. (기본: 사진\\MD_Player)", btn: "선택", run: run_pick_shot_dir },
    Row::Button { label: "저장 폴더 열기", desc: "스크린샷이 저장된 폴더를 탐색기로 엽니다.", btn: "열기", run: run_open_shot_dir },
    Row::Choice { label: "파일 이름 형식", desc: "같은 이름이 있으면 번호가 붙는 형식을 고르세요.", opts: STPL_OPTS, get: g_q_shot_tpl, set: s_q_shot_tpl },
    Row::Section("형식과 화질"),
    Row::Choice { label: "이미지 형식", desc: "PNG는 무손실, JPEG · WebP는 용량이 작습니다.", opts: SFMT_OPTS, get: g_q_shot_fmt, set: s_q_shot_fmt },
    Row::Number { label: "JPEG · WebP 품질", desc: "높을수록 화질이 좋고 용량이 큽니다. (기본 90)", min: 10, max: 100, step: 5, edit: true, unit: "", get: g_q_shot_jpgq, set: s_q_shot_jpgq, enabled: None },
    Row::Number { label: "PNG 압축 수준", desc: "높을수록 용량이 작고 저장이 느립니다. (기본 7)", min: 0, max: 9, step: 1, edit: true, unit: "", get: g_q_shot_pngc, set: s_q_shot_pngc, enabled: None },
    Row::Toggle { label: "고비트 색 유지", desc: "10비트 영상이면 가능한 형식에서 색 정보를 줄이지 않고 저장합니다.", get: g_q_shot_hbd, set: s_q_shot_hbd },
    Row::Section("내용"),
    Row::Choice { label: "스크린샷 내용", desc: "자막을 넣을지, 영상만 저장할지 정합니다.", opts: SMODE_OPTS, get: g_q_shot_mode, set: s_q_shot_mode },
    Row::Section("전체 장면 스냅샷"),
    Row::Choice { label: "글꼴", desc: "파일 정보와 장면 시간에 쓰는 글꼴입니다. (기본: 맑은 고딕)", opts: SUB_FONT_OPTS, get: g_snap_font, set: s_snap_font },
    Row::Number { label: "열 개수", desc: "우클릭 메뉴의 전체 장면 스냅샷에서 가로로 놓을 장면 수 (기본 4)", min: 1, max: 10, step: 1, edit: true, unit: "", get: g_snap_cols, set: s_snap_cols, enabled: None },
    Row::Number { label: "행 개수", desc: "세로로 놓을 장면 줄 수 (기본 4)", min: 1, max: 20, step: 1, edit: true, unit: "", get: g_snap_rows, set: s_snap_rows, enabled: None },
    Row::Number { label: "이미지 가로 크기", desc: "저장할 이미지의 가로 픽셀 (기본 1280)", min: 640, max: 3840, step: 80, edit: true, unit: "px", get: g_snap_width, set: s_snap_width, enabled: None },
    Row::Choice { label: "저장 형식", desc: "저장 폴더에 영상 이름으로 저장합니다.\nJPG 품질은 저장 · 화질 탭의 JPEG · WebP 품질을 따릅니다.", opts: SNAP_FMT_OPTS, get: g_snap_fmt, set: s_snap_fmt },
    Row::Toggle { label: "파일 정보 표시", desc: "이미지 위쪽에 파일 이름 · 크기 · 해상도 · 코덱 · 재생 시간을 적습니다.", get: g_snap_info, set: s_snap_info },
    Row::Toggle { label: "장면 시간 표시", desc: "각 장면 아래에 재생 시간을 적습니다.", get: g_snap_time, set: s_snap_time },
    Row::Section("초기화"),
    Row::Button { label: "스크린샷 탭 전체 기본값으로", desc: "모든 하위 탭의 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_shot },
];

static YTQ_OPTS: &[&str] = &["최고 (기본)", "2160p (4K) 이하", "1440p 이하", "1080p 이하", "720p 이하", "480p 이하", "360p 이하"];

fn g_q_yt_quality() -> usize {
    cfg().pic[Q_YT_QUALITY].max(0) as usize
}
fn s_q_yt_quality(v: usize) {
    set_q(Q_YT_QUALITY, v as i32);
    apply_yt_quality(true);
}

static YOUTUBE: &[Row] = &[
    Row::Section("구성 요소"),
    Row::Button { label: "YouTube 구성 요소", desc: "yt-dlp 와 deno 를 내려받고 업데이트합니다.", btn: "열기", run: run_youtube_components },
    Row::Section("재생"),
    Row::Choice { label: "최대 화질", desc: "고른 화질 이하로 받습니다. 다음에 여는 영상부터 적용됩니다.", opts: YTQ_OPTS, get: g_q_yt_quality, set: s_q_yt_quality },
    Row::Section("초기화"),
    Row::Button { label: "YouTube 탭 기본값으로", desc: "이 탭의 모든 설정을 처음 상태로 되돌립니다. (받은 구성 요소는 유지)", btn: "초기화", run: run_reset_youtube },
];

static NETWORK: &[Row] = &[
    Row::Section("캐시"),
    Row::Choice { label: "캐시 사용", desc: "자동은 인터넷 주소일 때만 캐시를 씁니다.", opts: CACHE_OPTS, get: g_q_cache, set: s_q_cache },
    Row::Choice { label: "캐시 시간 한도", desc: "미리 읽어 둘 시간의 한도 (다음 파일부터)", opts: CSECS_OPTS, get: g_q_cache_secs, set: s_q_cache_secs },
    Row::Choice { label: "미리 읽기 메모리", desc: "앞쪽 데이터를 메모리에 보관하는 최대 크기 (다음 파일부터)", opts: DMXB_OPTS, get: g_q_dmx_bytes, set: s_q_dmx_bytes },
    Row::Choice { label: "되감기용 메모리", desc: "지나간 데이터를 보관해 두는 최대 크기 (다음 파일부터)", opts: DMXBK_OPTS, get: g_q_dmx_back, set: s_q_dmx_back },
    Row::Choice { label: "미리 읽을 시간", desc: "재생 위치보다 앞서 읽어 두는 시간 (다음 파일부터)", opts: DMXA_OPTS, get: g_q_dmx_ahead, set: s_q_dmx_ahead },
    Row::Toggle { label: "버퍼가 비면 일시정지", desc: "인터넷 재생 중 데이터가 부족하면 잠시 멈추고 채웁니다.", get: g_q_cache_pause, set: s_q_cache_pause },
    Row::Toggle { label: "디스크 캐시", desc: "캐시를 메모리 대신 임시 파일에 둡니다. (다음 파일부터)", get: g_q_cache_disk, set: s_q_cache_disk },
    Row::Section("네트워크"),
    Row::Number { label: "연결 제한 시간", desc: "응답이 없을 때 기다리는 시간 (기본 60초)", min: 1, max: 300, step: 5, edit: true, unit: "초", get: g_q_net_timeout, set: s_q_net_timeout, enabled: None },
    Row::Choice { label: "접속 프로그램 이름 (User-Agent)", desc: "일부 사이트는 기본값을 막습니다. (다음 접속부터)", opts: UA_OPTS, get: g_q_ua, set: s_q_ua },
    Row::Section("초기화"),
    Row::Button { label: "캐시 · 네트워크 탭 기본값으로", desc: "이 탭의 모든 설정을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_net },
];

static LOG_OPTS: &[&str] = &["기록 안 함 (기본)", "정보 (보통)", "자세히 (문제 추적용)"];

static ADVANCED: &[Row] = &[
    Row::Section("mpv 옵션 직접 입력"),
    Row::Button { label: "옵션 입력", desc: "자주 쓰는 옵션을 켜고 끕니다. 목록에 없는 것은 직접 적을 수 있습니다.", btn: "편집", run: run_open_mpv_args },
    Row::Button { label: "적어 둔 옵션 다시 적용", desc: "입력한 옵션을 지금 다시 적용하고 결과를 보여줍니다.", btn: "적용", run: run_apply_extra },
    Row::Button { label: "적어 둔 옵션 모두 지우기", desc: "입력한 옵션을 전부 삭제합니다. (이미 적용된 값은 다음 실행부터 풀립니다)", btn: "지우기", run: run_clear_extra },
    Row::Section("자막 자동 생성"),
    Row::Button { label: "Whisper 추가 인수", desc: "자주 쓰는 인수를 켜고 끕니다. 목록에 없는 것은 직접 적을 수 있습니다.", btn: "편집", run: run_edit_whisper_args },
    Row::Section("진단 로그"),
    Row::Choice { label: "mpv 로그 기록", desc: "프로그램 폴더의 MD_Player_mpv.log 에 기록합니다. (다음 실행부터)", opts: LOG_OPTS, get: g_q_log, set: s_q_log },
    Row::Button { label: "로그 파일 위치", desc: "MD_Player_mpv.log 가 있는 폴더를 엽니다.", btn: "열기", run: run_open_mpv_log },
    Row::Section("스크립트"),
    Row::Toggle { label: "mpv 스크립트 불러오기", desc: "프로그램 폴더의 scripts 폴더에 있는 .lua / .js 를 불러옵니다. (다음 실행부터)", get: g_q_scripts, set: s_q_scripts },
    Row::Button { label: "scripts 폴더 열기", desc: "스크립트 파일을 넣는 폴더를 엽니다. 없으면 만듭니다.", btn: "열기", run: run_open_scripts_dir },
    Row::Section("설정 파일"),
    Row::Button { label: "설정 파일 위치", desc: "MD_Player.ini가 있는 폴더를 엽니다.", btn: "열기", run: run_open_ini },
    Row::Section("초기화"),
    Row::Button { label: "고급 탭 기본값으로", desc: "입력한 옵션, 로그, 스크립트 설정을 지웁니다. (Whisper 추가 인수 포함)", btn: "초기화", run: run_reset_adv },
];

static KEYS: &[Row] = &[
    Row::Section("마우스"),
    Row::Choice { label: "영상 클릭", desc: "영상 위를 한 번 클릭했을 때의 동작", opts: CLICK_OPTS, get: g_q_click, set: s_q_click },
    Row::Choice { label: "영상 더블클릭", desc: "영상 위를 두 번 클릭했을 때의 동작", opts: DBL_OPTS, get: g_q_dblclick, set: s_q_dblclick },
    Row::Choice { label: "마우스 휠", desc: "영상 위에서 휠을 돌렸을 때의 동작 (앞뒤 이동 간격은 재생 탭)", opts: WHEEL_OPTS, get: g_q_wheel, set: s_q_wheel },
    Row::Section("재생과 이동"),
    Row::Key { label: "재생 / 일시정지", desc: "영상을 멈추거나 다시 재생합니다.", act: A_PAUSE },
    Row::Key { label: "뒤로 이동", desc: "Ctrl은 30초, Shift는 1초 단위로 이동합니다.", act: A_SEEK_BACK },
    Row::Key { label: "앞으로 이동", desc: "Ctrl은 30초, Shift는 1초 단위로 이동합니다.", act: A_SEEK_FWD },
    Row::Key { label: "처음으로", desc: "영상의 맨 앞으로 이동합니다.", act: A_HOME },
    Row::Key { label: "이전 파일", desc: "재생 목록의 이전 파일로 갑니다.", act: A_PREV },
    Row::Key { label: "다음 파일", desc: "재생 목록의 다음 파일로 갑니다.", act: A_NEXT },
    Row::Key { label: "재생 목록 창", desc: "재생 목록 창을 열거나 닫습니다.", act: A_LIST },
    Row::Key { label: "한 프레임 앞으로", desc: "멈춘 상태에서 한 장면씩 넘깁니다.", act: A_FRAME_FWD },
    Row::Key { label: "한 프레임 뒤로", desc: "멈춘 상태에서 한 장면씩 되돌립니다.", act: A_FRAME_BACK },
    Row::Key { label: "구간 반복 (A-B)", desc: "누를 때마다 시작점, 끝점, 해제 순서로 바뀝니다.", act: A_AB_LOOP },
    Row::Key { label: "구간 반복 해제", desc: "설정한 구간 반복을 한 번에 풉니다. (시작점만 지정한 상태 포함)", act: A_AB_CLEAR },
    Row::Key { label: "파일 반복", desc: "지금 재생 중인 파일을 반복합니다.", act: A_FILE_LOOP },
    Row::Section("소리와 속도"),
    Row::Key { label: "볼륨 올리기", desc: "설정한 볼륨 단계만큼 올립니다.", act: A_VOL_UP },
    Row::Key { label: "볼륨 내리기", desc: "설정한 볼륨 단계만큼 내립니다.", act: A_VOL_DOWN },
    Row::Key { label: "음소거", desc: "소리를 끄거나 다시 켭니다.", act: A_MUTE },
    Row::Key { label: "배속 낮추기", desc: "재생 속도를 0.1배 낮춥니다.", act: A_SPEED_DOWN },
    Row::Key { label: "배속 높이기", desc: "재생 속도를 0.1배 높입니다.", act: A_SPEED_UP },
    Row::Key { label: "배속 원래대로", desc: "재생 속도를 1배속으로 되돌립니다.", act: A_SPEED_RESET },
    Row::Key { label: "오디오 트랙 바꾸기", desc: "다음 오디오 트랙으로 바꿉니다.", act: A_AUDIO_CYCLE },
    Row::Section("자막"),
    Row::Key { label: "자막 켜기 / 끄기", desc: "자막을 보이거나 숨깁니다.", act: A_SUB_VIS },
    Row::Key { label: "자막 트랙 바꾸기", desc: "다음 자막 트랙으로 바꿉니다.", act: A_SUB_CYCLE },
    Row::Key { label: "자막 싱크 −0.1초", desc: "자막을 0.1초 먼저 보이게 합니다.", act: A_SUB_DEC },
    Row::Key { label: "자막 싱크 +0.1초", desc: "자막을 0.1초 늦게 보이게 합니다.", act: A_SUB_INC },
    Row::Key { label: "자막 싱크 원래대로", desc: "바꾼 싱크를 \"기본 자막 싱크\" 값으로 되돌립니다.", act: A_SUB_SYNC_RESET },
    Row::Key { label: "자막 위로", desc: "자막의 세로 위치를 1만큼 올립니다.", act: A_SUB_UP },
    Row::Key { label: "자막 아래로", desc: "자막의 세로 위치를 1만큼 내립니다.", act: A_SUB_DOWN },
    Row::Key { label: "자막 글자 작게", desc: "자막 글자 크기를 1만큼 줄입니다. (자막 탭의 \"글자 크기\"와 같은 값)", act: A_SFSIZE_DEC },
    Row::Key { label: "자막 글자 크게", desc: "자막 글자 크기를 1만큼 키웁니다.", act: A_SFSIZE_INC },
    Row::Key { label: "자막 외곽선 두께 줄이기", desc: "자막 외곽선 두께를 1씩 줄입니다.", act: A_SBSIZE_DEC },
    Row::Key { label: "자막 외곽선 두께 늘리기", desc: "자막 외곽선 두께를 1씩 늘립니다.", act: A_SBSIZE_INC },
    Row::Key { label: "자막 그림자 거리 줄이기", desc: "자막 그림자 거리를 1씩 줄입니다.", act: A_SSHADOW_DEC },
    Row::Key { label: "자막 그림자 거리 늘리기", desc: "자막 그림자 거리를 1씩 늘립니다.", act: A_SSHADOW_INC },
    Row::Key { label: "자막 흐림 줄이기", desc: "자막 흐림을 1씩 줄입니다.", act: A_SBLUR_DEC },
    Row::Key { label: "자막 흐림 늘리기", desc: "자막 흐림을 1씩 늘립니다.", act: A_SBLUR_INC },
    Row::Key { label: "자막 아래 여백 줄이기", desc: "자막 아래 여백을 2씩 줄입니다.", act: A_SMARGIN_Y_DEC },
    Row::Key { label: "자막 아래 여백 늘리기", desc: "자막 아래 여백을 2씩 늘립니다.", act: A_SMARGIN_Y_INC },
    Row::Key { label: "자막 좌우 여백 줄이기", desc: "자막 좌우 여백을 5씩 줄입니다.", act: A_SMARGIN_X_DEC },
    Row::Key { label: "자막 좌우 여백 늘리기", desc: "자막 좌우 여백을 5씩 늘립니다.", act: A_SMARGIN_X_INC },
    Row::Key { label: "자막 크기 배율 줄이기", desc: "자막 크기 배율을 10%씩 줄입니다.", act: A_SSCALE_DEC },
    Row::Key { label: "자막 크기 배율 늘리기", desc: "자막 크기 배율을 10%씩 늘립니다.", act: A_SSCALE_INC },
    Row::Key { label: "자막 가로 정렬", desc: "누를 때마다 가운데, 왼쪽, 오른쪽 순서로 바뀝니다.", act: A_SALIGN },
    Row::Key { label: "자막 줄 맞춤", desc: "누를 때마다 자동, 왼쪽, 가운데, 오른쪽 순서로 바뀝니다.", act: A_SJUSTIFY },
    Row::Key { label: "자막 자동 생성 시작", desc: "소리를 인식해서 자막을 만듭니다.", act: A_GEN_START },
    Row::Key { label: "자막 자동 생성 취소", desc: "진행 중인 자막 생성을 멈춥니다.", act: A_GEN_CANCEL },
    Row::Key { label: "전체 번역", desc: "지금 보는 자막을 처음부터 끝까지 한국어로 번역합니다.", act: A_TR_START },
    Row::Key { label: "자막 번역 취소", desc: "진행 중인 자막 번역을 멈춥니다.", act: A_TR_CANCEL },
    Row::Key { label: "실시간 번역", desc: "보고 있는 위치부터 자막을 번역하면서 보여 줍니다.", act: A_TR_LIVE },
    Row::Key { label: "생성 후 자동 번역 켬/끔", desc: "자막 생성이 끝나면 번역할지 정합니다.", act: A_TR_AUTO },
    Row::Key { label: "구성 요소 관리 열기", desc: "엔진, 모델, ffmpeg 창을 엽니다.", act: A_COMPONENTS },
    Row::Section("OSD 메시지"),
    Row::Key { label: "OSD 글자 크기 줄이기", desc: "OSD 글자 크기를 1씩 줄입니다.", act: A_OSD_SIZE_DEC },
    Row::Key { label: "OSD 글자 크기 늘리기", desc: "OSD 글자 크기를 1씩 늘립니다.", act: A_OSD_SIZE_INC },
    Row::Key { label: "OSD 테두리 두께 줄이기", desc: "OSD 테두리 두께를 1씩 줄입니다.", act: A_OSD_BSIZE_DEC },
    Row::Key { label: "OSD 테두리 두께 늘리기", desc: "OSD 테두리 두께를 1씩 늘립니다.", act: A_OSD_BSIZE_INC },
    Row::Section("컨트롤 바"),
    Row::Key { label: "컨트롤 바 크기 줄이기", desc: "컨트롤 바 크기를 1%씩 줄입니다.", act: A_CTL_SIZE_DEC },
    Row::Key { label: "컨트롤 바 크기 늘리기", desc: "컨트롤 바 크기를 1%씩 늘립니다.", act: A_CTL_SIZE_INC },
    Row::Key { label: "컨트롤 바 불투명도 낮추기", desc: "컨트롤 바 불투명도를 1%씩 낮춥니다.", act: A_CTL_OPA_DEC },
    Row::Key { label: "컨트롤 바 불투명도 높이기", desc: "컨트롤 바 불투명도를 1%씩 높입니다.", act: A_CTL_OPA_INC },
    Row::Section("화면과 기타"),
    Row::Key { label: "전체 화면", desc: "전체 화면을 켜거나 끕니다.", act: A_FULL },
    Row::Key { label: "전체 화면 (보조 키)", desc: "전체 화면에 쓸 두 번째 키입니다.", act: A_FULL2 },
    Row::Key { label: "최대 화면", desc: "창을 최대화합니다. 한 번 더 누르면 이전 크기로 돌아갑니다.", act: A_MAXIMIZE },
    Row::Key { label: "프로그램 정보", desc: "버전과 라이선스 안내 창을 엽니다.", act: A_ABOUT },
    Row::Key { label: "항상 위", desc: "다른 창 위에 항상 표시를 켜거나 끕니다.", act: A_TOPMOST },
    Row::Key { label: "파일 열기", desc: "파일 선택 창을 엽니다.", act: A_OPEN },
    Row::Key { label: "스크린샷", desc: "지금 화면을 저장합니다.", act: A_SHOT },
    Row::Key { label: "전체 장면 스냅샷", desc: "영상 전체를 장면 모음 한 장으로 저장합니다. (PC에 있는 파일만)", act: A_SNAPSHOT },
    Row::Key { label: "영상 정보 표시", desc: "재생 중인 영상의 정보를 OSD 로 켜거나 끕니다.", act: A_INFO },
    Row::Key { label: "설정 열기", desc: "이 설정 창을 엽니다.", act: A_SETTINGS },
    Row::Section("영상 폭/높이 조절"),
    Row::Key { label: "영상 높이 키우기", desc: "창은 그대로 두고 영상의 위아래를 조금씩 키웁니다. (한 번에 1%)", act: A_VS_H_UP },
    Row::Key { label: "영상 높이 줄이기", desc: "창은 그대로 두고 영상의 위아래를 조금씩 줄입니다.", act: A_VS_H_DOWN },
    Row::Key { label: "영상 폭 넓히기", desc: "창은 그대로 두고 영상의 좌우를 조금씩 넓힙니다.", act: A_VS_W_UP },
    Row::Key { label: "영상 폭 좁히기", desc: "창은 그대로 두고 영상의 좌우를 조금씩 좁힙니다.", act: A_VS_W_DOWN },
    Row::Key { label: "영상 크기 원본으로", desc: "조절한 폭/높이를 원래대로 되돌립니다.", act: A_VS_RESET },
    Row::Section("확대 / 화면 채우기"),
    Row::Key { label: "영상 확대", desc: "영상을 1%씩 확대합니다. (영상 탭의 '확대'와 같은 값)", act: A_ZOOM_IN },
    Row::Key { label: "영상 축소", desc: "영상을 1%씩 축소합니다.", act: A_ZOOM_OUT },
    Row::Key { label: "화면 채우기 늘리기", desc: "가장자리를 1%씩 더 잘라 검은 여백을 줄입니다.", act: A_PANSCAN_UP },
    Row::Key { label: "화면 채우기 줄이기", desc: "잘라낸 가장자리를 1%씩 되돌립니다.", act: A_PANSCAN_DOWN },
    Row::Section("색 조절"),
    Row::Key { label: "밝기 낮추기", desc: "밝기를 1씩 낮춥니다. (화질 · 색 탭의 값과 같음)", act: A_COLOR1 + 0 },
    Row::Key { label: "밝기 올리기", desc: "밝기를 1씩 올립니다.", act: A_COLOR1 + 1 },
    Row::Key { label: "대비 낮추기", desc: "대비를 1씩 낮춥니다. (화질 · 색 탭의 값과 같음)", act: A_COLOR1 + 2 },
    Row::Key { label: "대비 올리기", desc: "대비를 1씩 올립니다.", act: A_COLOR1 + 3 },
    Row::Key { label: "채도 낮추기", desc: "채도를 1씩 낮춥니다. (화질 · 색 탭의 값과 같음)", act: A_COLOR1 + 4 },
    Row::Key { label: "채도 올리기", desc: "채도를 1씩 올립니다.", act: A_COLOR1 + 5 },
    Row::Key { label: "감마 낮추기", desc: "감마를 1씩 낮춥니다. (화질 · 색 탭의 값과 같음)", act: A_COLOR1 + 6 },
    Row::Key { label: "감마 올리기", desc: "감마를 1씩 올립니다.", act: A_COLOR1 + 7 },
    Row::Key { label: "색조 낮추기", desc: "색조를 1씩 낮춥니다. (화질 · 색 탭의 값과 같음)", act: A_COLOR1 + 8 },
    Row::Key { label: "색조 올리기", desc: "색조를 1씩 올립니다.", act: A_COLOR1 + 9 },
    Row::Section("오디오 싱크"),
    Row::Key { label: "오디오 싱크 -50ms", desc: "소리를 늦춥니다. (오디오 탭의 '오디오 싱크'와 같은 값)", act: A_ADELAY_DEC },
    Row::Key { label: "오디오 싱크 +50ms", desc: "영상을 늦춥니다.", act: A_ADELAY_INC },
    Row::Key { label: "오디오 싱크 원래대로", desc: "0ms 로 되돌립니다.", act: A_ADELAY_RESET },
    Row::Section("화면 크기"),
    Row::Size { label: "화면 크기 1", idx: 0 },
    Row::Size { label: "화면 크기 2", idx: 1 },
    Row::Size { label: "화면 크기 3", idx: 2 },
    Row::Size { label: "화면 크기 4", idx: 3 },
    Row::Size { label: "화면 크기 5", idx: 4 },
    Row::Section("바꿀 수 없는 키"),
    Row::Info { label: "전체 화면 해제", desc: "전체 화면일 때 항상 동작합니다.", value: info_esc },
    Row::Section("초기화"),
    Row::Button { label: "단축키 · 마우스 탭 전체 기본값으로", desc: "모든 단축키, 화면 크기, 마우스 동작을 처음 상태로 되돌립니다.", btn: "초기화", run: run_reset_keys },
];

static ABOUT: &[Row] = &[
    Row::Section("MD 플레이어"),
    Row::Info { label: "버전", desc: "", value: info_version },
    Row::Info { label: "재생 엔진 (libmpv)", desc: "", value: info_engine },
    Row::Info { label: "FFmpeg", desc: "", value: info_ffmpeg },
    Row::Info { label: "프로그램 위치", desc: "", value: info_exe },
    Row::Info { label: "설정 파일", desc: "", value: info_ini },
    Row::Section("라이선스"),
    Row::Button { label: "라이선스 폴더 열기", desc: "사용한 구성 요소와 라이선스 안내 파일이 들어 있는 폴더입니다.", btn: "열기", run: run_open_licenses },
    Row::Section("설정 관리"),
    Row::Button { label: "설정 내보내기", desc: "지금 설정을 파일(.ini)로 저장해 백업하거나 다른 PC에 옮깁니다.", btn: "내보내기", run: run_export },
    Row::Button { label: "설정 가져오기", desc: "내보낸 설정 파일을 읽어 옵니다. (다시 시작할 때 적용)", btn: "가져오기", run: run_import },
    Row::Button { label: "모든 설정 기본값으로", desc: "모든 탭의 설정을 처음 상태로 되돌립니다. (다시 시작할 때 적용)", btn: "초기화", run: run_reset_all },
];

static TABS: &[Tab] = &[
    Tab { name: "일반", rows: GENERAL },
    Tab { name: "재생", rows: PLAY },
    Tab { name: "영상", rows: VIDEO },
    Tab { name: "화질 · 색", rows: PIC },
    Tab { name: "오디오", rows: AUDIO },
    Tab { name: "자막", rows: SUBS },
    Tab { name: "OSD 메시지", rows: OSD },
    Tab { name: "컨트롤 바", rows: CTLBAR },
    Tab { name: "스크린샷", rows: SHOTS },
    Tab { name: "YouTube", rows: YOUTUBE },
    Tab { name: "캐시 · 네트워크", rows: NETWORK },
    Tab { name: "고급", rows: ADVANCED },
    Tab { name: "단축키 · 마우스", rows: KEYS },
    Tab { name: "탐색기 연동", rows: EXPLORER },
    Tab { name: "PE 명령줄", rows: PE_CMDS },
    Tab { name: "정보", rows: ABOUT },
];

// --- 값 읽기/쓰기 (바로 적용 + 저장)
fn apply(f: impl FnOnce(&mut Cfg)) {
    let mut c = cfg_update(f);
    let s = get();
    c.vol = s.vol;
    c.mute = s.mute;
    c.topmost = s.topmost;
    save_cfg(&c);
}

fn g_resume() -> bool {
    cfg().resume
}
fn s_resume(v: bool) {
    apply(|c| c.resume = v);
}
fn g_auto_folder() -> bool {
    cfg().auto_folder
}
fn s_auto_folder(v: bool) {
    apply(|c| c.auto_folder = v);
}
fn g_single() -> bool {
    cfg().single
}
fn s_single(v: bool) {
    apply(|c| c.single = v);
}
fn g_topmost() -> bool {
    get().topmost
}
fn s_topmost(v: bool) {
    let ui = ui_get();
    if v != get().topmost {
        toggle_topmost(ui.main);
    }
    unsafe {
        if !ui.hwnd.0.is_null() {
            let _ = SetWindowPos(ui.hwnd, if v { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
    apply(|c| c.topmost = v);
}
fn g_remember_win() -> bool {
    cfg().remember_win
}
fn s_remember_win(v: bool) {
    apply(|c| c.remember_win = v);
}
fn g_fit_video() -> bool {
    cfg().fit_video
}
fn s_fit_video(v: bool) {
    apply(|c| c.fit_video = v);
    if v {
        request_fit();
    }
}

fn pl() -> Play {
    cfg().play
}
fn set_play(f: impl FnOnce(&mut Play)) {
    apply(|c| f(&mut c.play));
}
fn g_vol_remember() -> bool {
    pl().vol_remember
}
fn s_vol_remember(v: bool) {
    set_play(|p| p.vol_remember = v);
}
fn g_start_vol() -> i32 {
    pl().start_vol
}
fn s_start_vol(v: i32) {
    set_play(|p| p.start_vol = v);
}
fn g_start_speed() -> usize {
    pl().start_speed as usize
}
fn s_start_speed(v: usize) {
    set_play(|p| p.start_speed = v as u8);
}
fn g_start_paused() -> bool {
    pl().start_paused
}
fn s_start_paused(v: bool) {
    set_play(|p| p.start_paused = v);
}
fn g_seek_key() -> i32 {
    pl().seek_key
}
fn s_seek_key(v: i32) {
    set_play(|p| p.seek_key = v);
}
fn g_skip_sec() -> i32 {
    pl().skip_sec
}
fn s_skip_sec(v: i32) {
    set_play(|p| p.skip_sec = v);
}
fn g_vol_step() -> i32 {
    pl().vol_step
}
fn s_vol_step(v: i32) {
    set_play(|p| p.vol_step = v);
}
fn g_keep_open() -> bool {
    pl().keep_open
}
fn s_keep_open(v: bool) {
    set_play(|p| p.keep_open = v);
    apply_play_opts();
}
fn g_loop_mode() -> usize {
    pl().loop_mode as usize
}
fn s_loop_mode(v: usize) {
    set_play(|p| p.loop_mode = v as u8);
    apply_loop_mode();
}
fn g_hr_seek() -> usize {
    pl().hr_seek as usize
}
fn s_hr_seek(v: usize) {
    set_play(|p| p.hr_seek = v as u8);
    apply_play_opts();
}
fn g_alang() -> usize {
    pl().alang as usize
}
fn s_alang(v: usize) {
    set_play(|p| p.alang = v as u8);
    apply_play_opts();
}
fn g_slang() -> usize {
    pl().slang as usize
}
fn s_slang(v: usize) {
    set_play(|p| p.slang = v as u8);
    apply_play_opts();
}
fn g_alang2() -> usize {
    pl().alang2 as usize
}
fn s_alang2(v: usize) {
    set_play(|p| p.alang2 = v as u8);
    apply_play_opts();
}
fn g_alang3() -> usize {
    pl().alang3 as usize
}
fn s_alang3(v: usize) {
    set_play(|p| p.alang3 = v as u8);
    apply_play_opts();
}
fn g_slang2() -> usize {
    pl().slang2 as usize
}
fn s_slang2(v: usize) {
    set_play(|p| p.slang2 = v as u8);
    apply_play_opts();
}
fn g_slang3() -> usize {
    pl().slang3 as usize
}
fn s_slang3(v: usize) {
    set_play(|p| p.slang3 = v as u8);
    apply_play_opts();
}
fn g_sub_auto() -> usize {
    pl().sub_auto as usize
}
fn s_sub_auto(v: usize) {
    set_play(|p| p.sub_auto = v as u8);
    apply_play_opts();
}
fn g_audio_auto() -> usize {
    pl().audio_auto as usize
}
fn s_audio_auto(v: usize) {
    set_play(|p| p.audio_auto = v as u8);
    apply_play_opts();
}

fn vd() -> Video {
    cfg().video
}
fn set_video(f: impl FnOnce(&mut Video)) {
    apply(|c| f(&mut c.video));
}
/// 하드웨어 디코딩 설정(켬/끔, 방식)을 mpv에 바로 적용한다
fn apply_hwdec() {
    let c = cfg();
    mpv_cmd("set", &["hwdec", hwdec_value(&c)]);
}
fn g_hwdec() -> bool {
    cfg().hwdec
}
fn s_hwdec(v: bool) {
    apply(|c| c.hwdec = v);
    apply_hwdec();
}
fn g_hwdec_mode() -> usize {
    vd().hwdec_mode as usize
}
fn s_hwdec_mode(v: usize) {
    set_video(|x| x.hwdec_mode = v as u8);
    apply_hwdec();
}
fn g_threads() -> usize {
    vd().threads as usize
}
fn s_threads(v: usize) {
    set_video(|x| x.threads = v as u8);
    apply_video_opts();
}
fn g_fast() -> bool {
    vd().fast
}
fn s_fast(v: bool) {
    set_video(|x| x.fast = v);
    apply_video_opts();
}
fn g_skip_loop() -> usize {
    vd().skip_loop as usize
}
fn s_skip_loop(v: usize) {
    set_video(|x| x.skip_loop = v as u8);
    apply_video_opts();
}
fn g_framedrop() -> usize {
    vd().framedrop as usize
}
fn s_framedrop(v: usize) {
    set_video(|x| x.framedrop = v as u8);
    apply_video_opts();
}
// 렌더러 항목은 mpv를 시작할 때만 적용되므로 저장만 한다
fn g_vo() -> usize {
    vd().vo as usize
}
fn s_vo(v: usize) {
    set_video(|x| x.vo = v as u8);
}
fn g_gpu_api() -> usize {
    vd().gpu_api as usize
}
fn s_gpu_api(v: usize) {
    set_video(|x| x.gpu_api = v as u8);
}
fn g_gpu_ctx() -> usize {
    vd().gpu_ctx as usize
}
fn s_gpu_ctx(v: usize) {
    set_video(|x| x.gpu_ctx = v as u8);
}
fn g_profile() -> usize {
    vd().profile as usize
}
fn s_profile(v: usize) {
    set_video(|x| x.profile = v as u8);
}

// 화질·색 탭: 한 항목을 pic 배열에 저장하고 mpv에 바로 적용한다
fn set_q(i: usize, v: i32) {
    apply(|c| c.pic[i] = v);
    q_apply(i);
}

/// 단축키로 옮긴 자막 세로 위치
pub(crate) fn set_sub_pos(v: i32) {
    set_q(Q_SPOS, v);
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

/// 컨트롤 바의 화면 비율 버튼에서 고른 값
pub(crate) fn video_menu_items() -> [(&'static str, &'static [&'static str], usize); 4] {
    [
        ("하드웨어 디코딩 방식", HWDEC_OPTS, g_hwdec_mode()),
        ("디코더 스레드", THREAD_OPTS, g_threads()),
        ("영상 출력", VO_OPTS, g_vo()),
        ("화질 프리셋", PROFILE_OPTS, g_profile()),
    ]
}

/// 우클릭 "영상" 메뉴에서 고른 값을 설정창과 같은 방식으로 저장·적용하고, 안내할 글을 돌려준다
pub(crate) fn set_video_menu(kind: usize, v: usize) -> Option<String> {
    let (name, opts, _) = *video_menu_items().get(kind)?;
    let label = *opts.get(v)?;
    let when = match kind {
        0 => {
            s_hwdec_mode(v);
            ""
        }
        1 => {
            s_threads(v);
            " (다음 파일부터)"
        }
        2 => {
            s_vo(v);
            apply(|_| {});
            " (다음 실행부터)"
        }
        _ => {
            s_profile(v);
            apply(|_| {});
            " (다음 실행부터)"
        }
    };
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
    Some(format!("{name}: {label}{when}"))
}

/// 숫자 설정 하나를 delta 만큼 바꿔 저장·적용하고 새 값을 돌려준다
pub(crate) fn step_picture_value(i: usize, delta: i32) -> i32 {
    let v = (cfg().pic[i] + delta).clamp(Q_DEFS[i].min, Q_DEFS[i].max);
    set_q(i, v);
    redraw_if_open();
    v
}

/// step_picture_value 와 같지만 mpv 에는 적용하지 않고 값만 저장한다
pub(crate) fn step_picture_value_later(i: usize, delta: i32) -> i32 {
    let v = (cfg().pic[i] + delta).clamp(Q_DEFS[i].min, Q_DEFS[i].max);
    apply(|c| c.pic[i] = v);
    redraw_if_open();
    v
}

/// 설정창이 열려 있으면 바뀐 값이 보이게 다시 그린다
fn redraw_if_open() {
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

/// 우클릭 "오디오" 메뉴의 항목
pub(crate) enum AudioMenu {
    Toggle { row: usize, label: &'static str, on: bool },
    Choice { row: usize, label: &'static str, opts: &'static [&'static str], cur: usize },
}

pub(crate) fn audio_menu_items() -> Vec<AudioMenu> {
    audio_dev_refresh();
    let mut v = Vec::new();
    for (row, r) in AUDIO.iter().enumerate() {
        match r {
            Row::Toggle { label, get, .. } => v.push(AudioMenu::Toggle { row, label, on: get() }),
            Row::Choice { label, opts, get, .. } => v.push(AudioMenu::Choice { row, label, opts: choice_opts(opts), cur: get() }),
            _ => {}
        }
    }
    v
}

/// "오디오" 메뉴에서 고른 값을 설정창과 같은 방식으로 적용·저장하고 안내할 글을 돌려준다
pub(crate) fn audio_row_enabled(row: usize) -> bool {
    AUDIO.get(row).is_some_and(row_enabled)
}

pub(crate) fn set_audio_menu(row: usize, i: usize) -> Option<String> {
    set_row_menu(AUDIO, row, i)
}

/// 우클릭 "일반" 메뉴에 넣는 일반 탭 항목(순서는 일반 탭 표를 따른다)
const GENERAL_MENU: &[&str] = &["이어보기", "같은 폴더 파일을 재생 목록으로", "단일 실행", "창 위치와 크기 기억", "영상 크기에 창 크기 맞추기", "Esc 키 동작", "재생 목록 창 위치", "재생 목록 창 자동 숨김"];

/// (항목, 지금 쓸 수 있는가)
pub(crate) fn general_menu_items() -> Vec<(AudioMenu, bool)> {
    let mut v = Vec::new();
    for (row, r) in GENERAL.iter().enumerate() {
        match r {
            Row::Toggle { label, get, .. } if GENERAL_MENU.contains(label) => v.push((AudioMenu::Toggle { row, label, on: get() }, row_enabled(r))),
            Row::Choice { label, opts, get, .. } if GENERAL_MENU.contains(label) => {
                v.push((AudioMenu::Choice { row, label, opts: choice_opts(opts), cur: get() }, row_enabled(r)))
            }
            _ => {}
        }
    }
    v
}

pub(crate) fn set_general_menu(row: usize, i: usize) -> Option<String> {
    set_row_menu(GENERAL, row, i)
}

/// 우클릭 "자막" 메뉴에 넣는 자막 탭 항목(자막 탭 표 순서로 모으고, 메뉴에서는 켬/끔 항목을 먼저 둔다)
const SUB_MENU_ROWS: &[&str] = &["선호 자막 언어 1순위", "선호 자막 언어 2순위", "선호 자막 언어 3순위", "외부 자막 자동 불러오기", "자막을 영상에 합성", "자막을 영상 안쪽에 표시"];

/// (항목, 지금 쓸 수 있는가)
pub(crate) fn sub_menu_items() -> Vec<(AudioMenu, bool)> {
    let mut v = Vec::new();
    for (row, r) in SUBS.iter().enumerate() {
        match r {
            Row::Toggle { label, get, .. } if SUB_MENU_ROWS.contains(label) => v.push((AudioMenu::Toggle { row, label, on: get() }, row_enabled(r))),
            Row::Choice { label, opts, get, .. } if SUB_MENU_ROWS.contains(label) => {
                v.push((AudioMenu::Choice { row, label, opts: choice_opts(opts), cur: get() }, row_enabled(r)))
            }
            _ => {}
        }
    }
    v
}

/// 우클릭 "자막" 메뉴에서 자리를 정해 넣는 자막 탭 항목 하나: (항목, 지금 쓸 수 있는가)
pub(crate) fn sub_menu_row(name: &str) -> Option<(AudioMenu, bool)> {
    SUBS.iter().enumerate().find_map(|(row, r)| match r {
        Row::Toggle { label, get, .. } if *label == name => Some((AudioMenu::Toggle { row, label, on: get() }, row_enabled(r))),
        Row::Choice { label, opts, get, .. } if *label == name => Some((AudioMenu::Choice { row, label, opts: choice_opts(opts), cur: get() }, row_enabled(r))),
        _ => None,
    })
}

pub(crate) fn set_sub_menu(row: usize, i: usize) -> Option<String> {
    set_row_menu(SUBS, row, i)
}

/// 우클릭 메뉴에서 고른 설정 항목을 설정창과 같은 방식으로 적용한다
fn set_row_menu(rows: &[Row], row: usize, i: usize) -> Option<String> {
    let msg = match rows.get(row)? {
        Row::Toggle { label, desc, get, set } => {
            let on = !get();
            set(on);
            let when = if desc.contains("다음 파일부터") {
                " (다음 파일부터)"
            } else if desc.contains("다음 실행부터") {
                " (다음 실행부터)"
            } else {
                ""
            };
            format!("{label}: {}{when}", if on { "켬" } else { "끔" })
        }
        Row::Choice { label, desc, opts, set, .. } => {
            let value = *choice_opts(opts).get(i)?;
            set(i);
            let when = if desc.contains("다음 파일부터") { " (다음 파일부터)" } else { "" };
            format!("{label}: {value}{when}")
        }
        _ => return None,
    };
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
    Some(msg)
}

pub(crate) fn set_aspect(v: usize) {
    set_q(Q_ASPECT, v as i32);
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}
macro_rules! q_choice {
    ($g:ident, $s:ident, $i:expr) => {
        fn $g() -> usize {
            cfg().pic[$i].max(0) as usize
        }
        fn $s(v: usize) {
            set_q($i, v as i32);
        }
    };
}
macro_rules! q_flag {
    ($g:ident, $s:ident, $i:expr) => {
        fn $g() -> bool {
            cfg().pic[$i] != 0
        }
        fn $s(v: bool) {
            set_q($i, v as i32);
        }
    };
}
macro_rules! q_num {
    ($g:ident, $s:ident, $i:expr) => {
        fn $g() -> i32 {
            cfg().pic[$i]
        }
        fn $s(v: i32) {
            set_q($i, v);
        }
    };
}
q_choice!(g_q_scale, s_q_scale, Q_SCALE);
q_choice!(g_q_cscale, s_q_cscale, Q_CSCALE);
q_choice!(g_q_dscale, s_q_dscale, Q_DSCALE);
q_choice!(g_q_tscale, s_q_tscale, Q_TSCALE);
q_flag!(g_q_correct_ds, s_q_correct_ds, Q_CORRECT_DS);
q_flag!(g_q_sigmoid, s_q_sigmoid, Q_SIGMOID);
q_flag!(g_q_deband, s_q_deband, Q_DEBAND);
q_choice!(g_q_dither, s_q_dither, Q_DITHER);
q_flag!(g_q_deint, s_q_deint, Q_DEINT);
q_choice!(g_q_vsync, s_q_vsync, Q_VSYNC);
q_flag!(g_q_interp, s_q_interp, Q_INTERP);
q_num!(g_q_bright, s_q_bright, Q_BRIGHT);
q_num!(g_q_contrast, s_q_contrast, Q_CONTRAST);
q_num!(g_q_sat, s_q_sat, Q_SAT);
q_num!(g_q_gamma, s_q_gamma, Q_GAMMA);
q_num!(g_q_hue, s_q_hue, Q_HUE);
q_choice!(g_q_levels, s_q_levels, Q_LEVELS);
q_choice!(g_q_aspect, s_q_aspect, Q_ASPECT);
q_choice!(g_q_rotate, s_q_rotate, Q_ROTATE);
q_num!(g_q_zoom, s_q_zoom, Q_ZOOM);
q_num!(g_q_panscan, s_q_panscan, Q_PANSCAN);
q_flag!(g_q_hflip, s_q_hflip, Q_HFLIP);
q_flag!(g_q_vflip, s_q_vflip, Q_VFLIP);
q_choice!(g_q_peak_comp, s_q_peak_comp, Q_PEAK_COMP);
q_choice!(g_q_target_peak, s_q_target_peak, Q_TARGET_PEAK);
q_choice!(g_q_cs_hint, s_q_cs_hint, Q_CS_HINT);

q_flag!(g_q_excl, s_q_excl, Q_EXCL);
q_choice!(g_q_channels, s_q_channels, Q_CHANNELS);
q_choice!(g_q_samplerate, s_q_samplerate, Q_SAMPLERATE);
q_choice!(g_q_spdif, s_q_spdif, Q_SPDIF);
q_flag!(g_q_afallback, s_q_afallback, Q_AFALLBACK);
q_flag!(g_q_downmix, s_q_downmix, Q_DOWNMIX);
q_choice!(g_q_vmax, _s_q_vmax, Q_VOLMAX);
q_choice!(g_q_anorm, s_q_anorm, Q_ANORM);
q_flag!(g_q_comp, s_q_comp, Q_COMP);
q_choice!(g_q_rgain, s_q_rgain, Q_RGAIN);
q_choice!(g_q_eq, s_q_eq, Q_EQ);
q_num!(g_q_adelay, s_q_adelay, Q_ADELAY);
q_flag!(g_q_pitch, s_q_pitch, Q_PITCH);
q_choice!(g_q_gapless, s_q_gapless, Q_GAPLESS);
q_choice!(g_q_adisplay, s_q_adisplay, Q_ADISPLAY);

q_flag!(g_q_sub_vis, s_q_sub_vis, Q_SUB_VIS);
q_num!(g_q_sub_delay, s_q_sub_delay, Q_SUB_DELAY);
q_choice!(g_q_sec_sub, s_q_sec_sub, Q_SEC_SUB);
q_num!(g_q_sec_pos, s_q_sec_pos, Q_SEC_POS);
fn g_q_sfont() -> usize {
    let name = sub_font();
    if name.is_empty() {
        cfg().pic[Q_SFONT].max(0) as usize
    } else {
        sub_font_list().iter().position(|n| *n == name).unwrap_or(0)
    }
}
fn s_q_sfont(v: usize) {
    if v < SFONT_OPTS.len() {
        set_sub_font("");
        set_q(Q_SFONT, v as i32);
    } else if let Some(name) = sub_font_list().get(v) {
        set_sub_font(name);
        set_q(Q_SFONT, 0);
    }
}
q_num!(g_q_sfsize, s_q_sfsize, Q_SFSIZE);
q_flag!(g_q_sbold, s_q_sbold, Q_SBOLD);
q_flag!(g_q_sitalic, s_q_sitalic, Q_SITALIC);
q_choice!(g_q_scolor, s_q_scolor, Q_SCOLOR);
q_choice!(g_q_sbcolor, s_q_sbcolor, Q_SBCOLOR);
q_num!(g_q_sbsize, s_q_sbsize, Q_SBSIZE);
q_num!(g_q_sshadow, s_q_sshadow, Q_SSHADOW);
q_num!(g_q_sblur, s_q_sblur, Q_SBLUR);
q_num!(g_q_spos, s_q_spos, Q_SPOS);
q_num!(g_q_smargin_y, s_q_smargin_y, Q_SMARGIN_Y);
q_num!(g_q_smargin_x, s_q_smargin_x, Q_SMARGIN_X);
q_num!(g_q_sscale, s_q_sscale, Q_SSCALE);
q_flag!(g_q_sbywin, s_q_sbywin, Q_SBYWIN);
q_choice!(g_q_salign, s_q_salign, Q_SALIGN);
q_choice!(g_q_sjustify, s_q_sjustify, Q_SJUSTIFY);
q_choice!(g_q_sass, s_q_sass, Q_SASS);
q_choice!(g_q_scodepage, s_q_scodepage, Q_SCODEPAGE);
q_flag!(g_q_ssdh, s_q_ssdh, Q_SSDH);
q_flag!(g_q_sblend, s_q_sblend, Q_SBLEND);
q_flag!(g_q_sinside, s_q_sinside, Q_SINSIDE);

q_num!(g_q_ctl_opacity, s_q_ctl_opacity, Q_CTL_OPACITY);
// 자동 숨김 시간: 저장값 0~5 는 1초~10초, 6 은 나중에 추가한 0.5초
pub(crate) fn hide_stored(i: usize) -> i32 {
    if i == 0 {
        6
    } else {
        i as i32 - 1
    }
}
fn g_q_ctl_hide() -> usize {
    match cfg().pic[Q_CTL_HIDE] {
        6 => 0,
        v => v.max(0) as usize + 1,
    }
}
fn s_q_ctl_hide(i: usize) {
    set_q(Q_CTL_HIDE, hide_stored(i));
}
q_flag!(g_q_ctl_pause, s_q_ctl_pause, Q_CTL_PAUSE);
q_choice!(g_q_click, s_q_click, Q_CLICK);
q_choice!(g_q_dblclick, s_q_dblclick, Q_DBLCLICK);
q_choice!(g_q_wheel, s_q_wheel, Q_WHEEL);
q_choice!(g_q_start_mode, s_q_start_mode, Q_START_MODE);
q_choice!(g_q_esc, s_q_esc, Q_ESC);

const LIST_POS_OPTS: &[&str] = &["자동", "항상 창 오른쪽", "항상 창 안"];
fn g_q_list_pos() -> usize {
    cfg().pic[Q_LIST_POS].max(0) as usize
}
fn s_q_list_pos(v: usize) {
    set_q(Q_LIST_POS, v as i32);
    list_pos_changed();
}
q_flag!(g_q_list_hide, s_q_list_hide, Q_LIST_HIDE);

q_num!(g_q_start_w, s_q_start_w, Q_START_W);
q_num!(g_q_start_h, s_q_start_h, Q_START_H);
/// 시작할 때 창 크기가 "사용자 지정"일 때만 크기 칸을 쓸 수 있다
fn start_size_enabled() -> bool {
    cfg().pic[Q_START_MODE] == 4
}
q_flag!(g_q_saver, s_q_saver, Q_SAVER);
q_choice!(g_q_theme, _s_q_theme, Q_THEME);
q_num!(g_q_ctl_pct, _s_q_ctl_pct, Q_CTL_PCT);

q_choice!(g_q_shot_fmt, s_q_shot_fmt, Q_SHOT_FMT);
q_num!(g_q_shot_jpgq, s_q_shot_jpgq, Q_SHOT_JPGQ);
q_num!(g_q_shot_pngc, s_q_shot_pngc, Q_SHOT_PNGC);
q_choice!(g_q_shot_mode, s_q_shot_mode, Q_SHOT_MODE);
q_choice!(g_q_shot_tpl, s_q_shot_tpl, Q_SHOT_TPL);
q_flag!(g_q_shot_hbd, s_q_shot_hbd, Q_SHOT_HBD);
q_choice!(g_q_cache, s_q_cache, Q_CACHE);
q_choice!(g_q_cache_secs, s_q_cache_secs, Q_CACHE_SECS);
q_choice!(g_q_dmx_bytes, s_q_dmx_bytes, Q_DMX_BYTES);
q_choice!(g_q_dmx_back, s_q_dmx_back, Q_DMX_BACK);
q_choice!(g_q_dmx_ahead, s_q_dmx_ahead, Q_DMX_AHEAD);
q_flag!(g_q_cache_pause, s_q_cache_pause, Q_CACHE_PAUSE);
q_flag!(g_q_cache_disk, s_q_cache_disk, Q_CACHE_DISK);
q_num!(g_q_net_timeout, s_q_net_timeout, Q_NET_TIMEOUT);
q_choice!(g_q_ua, s_q_ua, Q_UA);

q_choice!(g_q_osd_time, s_q_osd_time, Q_OSD_TIME);
q_choice!(g_q_osd_font, s_q_osd_font, Q_OSD_FONT);
q_num!(g_q_osd_size, s_q_osd_size, Q_OSD_SIZE);
q_flag!(g_q_osd_bold, s_q_osd_bold, Q_OSD_BOLD);
q_choice!(g_q_osd_color, s_q_osd_color, Q_OSD_COLOR);
q_choice!(g_q_osd_bcolor, s_q_osd_bcolor, Q_OSD_BCOLOR);
q_num!(g_q_osd_bsize, s_q_osd_bsize, Q_OSD_BSIZE);
q_choice!(g_q_log, s_q_log, Q_LOG);
q_flag!(g_q_scripts, s_q_scripts, Q_SCRIPTS);

// --- 메시지 창 (Windows 11 스타일, 어둡게 / 밝게): 알림(버튼 1개)과 확인(버튼 2개)
const CF_W: i32 = 420;
const CF_W_LONG: i32 = 560; // 내용이 길면 넓게
const CF_PAD: i32 = 24;
const CF_TITLE_TOP: i32 = 20;
const CF_TITLE_H: i32 = 30;
const CF_BODY_TOP: i32 = CF_TITLE_TOP + CF_TITLE_H + 10;
const CF_FOOT_H: i32 = 56; // 버튼 위아래 14씩("구성 요소 관리" 창의 닫기 버튼과 같은 아래 여백)
const CF_BTN_H: i32 = 28;
const CF_BTN_W: i32 = 84;
const CF_CLOSE: usize = 9; // 확인창 오른쪽 위의 닫기(×) 버튼 번호
const CF_LINK: usize = 10; // 정보 창의 첫 링크 번호
const CF_LINK_H: i32 = 20; // 정보 창의 링크·저작권 한 줄 높이
const CF_W_ABOUT: i32 = 600;

/// 정보 창의 링크 한 줄: 앞 글자 + 누를 수 있는 글자
struct Link {
    prefix: &'static str,
    label: &'static str,
    url: &'static str,
    rc: Cell<RECT>, // 그릴 때 정해지는 누르는 영역
}

/// 창 하나의 상태
struct Dlg {
    links: Vec<Link>,
    note: &'static str, // 링크 아래의 저작권 문구
    title: String,
    msg: String,
    ok: String,
    cancel: Option<String>, // None 이면 버튼이 하나인 알림 창
    def: usize, // 기본(강조) 버튼
    done: Cell<bool>,
    yes: Cell<bool>,
    focus: Cell<usize>, // 0 = 확인, 1 = 취소
    ring: Cell<bool>, // 키보드를 쓴 뒤에만 초점 테두리를 보인다
    hover: Cell<Option<usize>>,
    down: Cell<Option<usize>>,
    dark: Cell<bool>,
    tracking: Cell<bool>,
    btn_w: [i32; 2], // 버튼 폭(96 DPI 기준)
}

impl Dlg {
    fn widths(&self) -> &[i32] {
        &self.btn_w[..self.count()]
    }

    fn count(&self) -> usize {
        if self.cancel.is_some() { 2 } else { 1 }
    }

    fn finish(&self, hwnd: HWND, yes: bool) {
        self.yes.set(yes);
        self.done.set(true);
        unsafe {
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

const DT_CF_BODY: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_LEFT.0 | DT_WORDBREAK.0 | DT_EDITCONTROL.0 | DT_EXPANDTABS.0 | DT_NOPREFIX.0);

/// 버튼 i 의 위치: 버튼을 아래쪽 줄의 오른쪽에 붙인다
fn cf_btn(i: usize, widths: &[i32], cw: i32, ch: i32, d: u32) -> RECT {
    let (w, h, gap) = (sc(widths[i], d), sc(CF_BTN_H, d), sc(8, d));
    let after: i32 = widths[i + 1..].iter().map(|&w| sc(w, d) + gap).sum();
    let right = cw - sc(CF_PAD, d) - after;
    let y = ch - sc(CF_FOOT_H, d) + (sc(CF_FOOT_H, d) - h) / 2;
    rect(right - w, y, right, y + h)
}

unsafe fn cf_hit(hwnd: HWND, widths: &[i32], x: i32, y: i32) -> Option<usize> {
    let d = GetDpiForWindow(hwnd).max(96);
    let (cw, ch) = client_size(hwnd);
    let c = in_close_btn(cw, d);
    if x >= c.left && x < c.right && y >= c.top && y < c.bottom {
        return Some(CF_CLOSE);
    }
    (0..widths.len()).find(|&i| {
        let b = cf_btn(i, widths, cw, ch, d);
        x >= b.left && x < b.right && y >= b.top && y < b.bottom
    })
}

/// 버튼·닫기에 더해 정보 창의 링크까지 찾는다
unsafe fn cf_hit_all(hwnd: HWND, st: &Dlg, x: i32, y: i32) -> Option<usize> {
    cf_hit(hwnd, st.widths(), x, y).or_else(|| {
        st.links.iter().position(|l| {
            let r = l.rc.get();
            x >= r.left && x < r.right && y >= r.top && y < r.bottom
        }).map(|i| CF_LINK + i)
    })
}

/// 링크 줄과 저작권 문구가 차지하는 높이
fn cf_extra_h(links: usize, note: &str, d: u32) -> i32 {
    let lines = links as i32 + i32::from(!note.is_empty());
    if lines == 0 { 0 } else { lines * sc(CF_LINK_H, d) + sc(12, d) }
}

/// 색 a 에 색 b 를 pct % 섞는다
fn cf_mix(a: COLORREF, b: COLORREF, pct: u32) -> COLORREF {
    let (a, b) = (unpack(a), unpack(b));
    let m = |x: u32, y: u32| ((x * (100 - pct) + y * pct) / 100) as u8;
    rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// 둥근 버튼 도형
unsafe fn cf_shape(hdc: HDC, b: &RECT, fill: COLORREF, line: COLORREF, ring: Option<COLORREF>, bg: COLORREF, dpi: u32) {
    let m = sc(3, dpi) + 2;
    let dst = rect(b.left - m, b.top - m, b.right + m, b.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let grow = |n: i32, rad: i32, c: COLORREF| {
            let e = n * dp * k / 96;
            fill_round(mem, l - e, t - e, r - 1 + e, bt - 1 + e, rad * dp * k / 96, c);
        };
        if let Some(c) = ring {
            grow(3, 7, c);
            grow(1, 5, bg);
        }
        let rad = 4 * dp * k / 96;
        fill_round(mem, l, t, r - 1, bt - 1, rad, line);
        fill_round(mem, l + k, t + k, r - 1 - k, bt - 1 - k, rad - k, fill);
    });
}

/// 창 테두리: 둥근 모서리, 테두리 색, 어둡게/밝게 (Windows 10 에서는 지원하지 않는 값이라 조용히 무시된다)
unsafe fn cf_frame(hwnd: HWND, dark: bool) {
    apply_dark_title(hwnd, dark);
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as *const std::ffi::c_void, 4);
    let line = if dark { rgb(67, 67, 67) } else { rgb(196, 196, 196) };
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &line as *const COLORREF as *const std::ffi::c_void, 4);
}

/// 창 바탕색(내용과 버튼 줄이 같은 색)
fn cf_body(dark: bool) -> COLORREF {
    if dark {
        rgb(43, 43, 43)
    } else {
        rgb(255, 255, 255)
    }
}

/// 아래쪽 버튼 줄(본문과 같은 바탕, 구분선 없음)
unsafe fn cf_footer(hdc: HDC, cw: i32, ch: i32, d: u32, dark: bool, font: HFONT, labels: &[&str], def: usize, hover: Option<usize>, down: Option<usize>, ring: Option<usize>, widths: &[i32]) {
    let rects: Vec<RECT> = (0..labels.len()).map(|i| cf_btn(i, widths, cw, ch, d)).collect();
    cf_buttons(hdc, &rects, d, dark, font, labels, def, hover, down, ring);
}

/// cf_footer 의 버튼만 정해 준 위치에 그린다
unsafe fn cf_buttons(hdc: HDC, rects: &[RECT], d: u32, dark: bool, font: HFONT, labels: &[&str], def: usize, hover: Option<usize>, down: Option<usize>, ring: Option<usize>) {
    let foot = cf_body(dark);
    let p = pal(dark);
    for (i, label) in labels.iter().enumerate() {
        let b = rects[i];
        let pressed = down == Some(i) && hover == Some(i);
        let hot = hover == Some(i) && down.is_none();
        let (fill, line, text) = if i == def {
            let c = if pressed { cf_mix(p.accent, foot, 20) } else if hot { cf_mix(p.accent, foot, 10) } else { p.accent };
            (c, c, p.on_accent)
        } else {
            let c = if pressed { p.btn_down } else if hot { p.btn_hot } else { p.btn };
            (c, p.btn_line, if pressed { p.sub } else { p.text })
        };
        cf_shape(hdc, &b, fill, line, if ring == Some(i) { Some(p.text) } else { None }, foot, d);
        draw_text(hdc, font, label, &b, text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
}

/// 창을 띄울 곳: (화면 작업 영역, 가운데 x, 가운데 y)
unsafe fn cf_place(owner: HWND) -> (RECT, i32, i32) {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    let mut base = mi.rcWork;
    if !owner.0.is_null() && IsWindowVisible(owner).as_bool() && !IsIconic(owner).as_bool() {
        let _ = GetWindowRect(owner, &mut base);
    }
    (mi.rcWork, (base.left + base.right) / 2, (base.top + base.bottom) / 2)
}

unsafe fn cf_paint(hwnd: HWND, st: &Dlg) {
    let def = st.def;
    paint_buffered(hwnd, |hdc, rc| {
        let p = pal(st.dark.get());
        let d = GetDpiForWindow(hwnd).max(96);
        let (cw, ch) = (rc.right, rc.bottom);
        let body = cf_body(st.dark.get());
        let fy = ch - sc(CF_FOOT_H, d);
        fill_rect(hdc, &rc, body);

        let mf = sc(12, d);
        let f_title = mkfont((mf * 115 + 50) / 100, 600);
        let f_body = mkfont(mf, 400);
        let pad = sc(CF_PAD, d);
        draw_text(hdc, f_title, &st.title, &rect(pad, sc(CF_TITLE_TOP, d), in_close_btn(cw, d).left, sc(CF_TITLE_TOP + CF_TITLE_H, d)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        let mut y = fy - cf_extra_h(st.links.len(), st.note, d);
        draw_text(hdc, f_body, &st.msg, &rect(pad, sc(CF_BODY_TOP, d), cw - pad, y.min(fy - sc(8, d))), p.text, DT_CF_BODY);
        let lh = sc(CF_LINK_H, d);
        // 글자는 DirectWrite 로 그리므로 폭도 같은 방식으로 잰다(안 되면 GDI)
        let text_w = |s: &str| {
            if let Some(w) = dwtext::text_width(hdc, f_body, s) {
                return w;
            }
            let w16: Vec<u16> = s.encode_utf16().collect();
            let mut size = windows::Win32::Foundation::SIZE::default();
            let old = SelectObject(hdc, HGDIOBJ(f_body.0));
            let _ = windows::Win32::Graphics::Gdi::GetTextExtentPoint32W(hdc, &w16, &mut size);
            SelectObject(hdc, old);
            size.cx
        };
        let line = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
        for l in &st.links {
            let x = pad + text_w(l.prefix);
            let w = text_w(l.label);
            draw_text(hdc, f_body, l.prefix, &rect(pad, y, x, y + lh), p.text, line);
            draw_text(hdc, f_body, l.label, &rect(x, y, cw - pad, y + lh), p.accent, line);
            fill_rect(hdc, &rect(x, y + lh - sc(3, d), x + w, y + lh - sc(3, d) + sc(1, d).max(1)), p.accent);
            l.rc.set(rect(x, y, x + w, y + lh));
            y += lh;
        }
        if !st.note.is_empty() {
            draw_text(hdc, f_body, st.note, &rect(pad, y, cw - pad, y + lh), p.text, line);
        }

        let mut labels = vec![st.ok.as_str()];
        labels.extend(st.cancel.as_deref());
        let ring = if st.ring.get() { Some(st.focus.get()) } else { None };
        cf_footer(hdc, cw, ch, d, st.dark.get(), f_body, &labels, def, st.hover.get(), st.down.get(), ring, st.widths());
        let pressed = st.down.get() == Some(CF_CLOSE) && st.hover.get() == Some(CF_CLOSE);
        let hot = st.hover.get() == Some(CF_CLOSE) && st.down.get().is_none();
        in_draw_close(hdc, &in_close_btn(cw, d), hot, pressed, body, p.text, d);
        let _ = DeleteObject(HGDIOBJ(f_title.0));
        let _ = DeleteObject(HGDIOBJ(f_body.0));
    });
}

unsafe extern "system" fn confirm_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Dlg;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &*ptr;
    let redraw = || {
        let _ = InvalidateRect(hwnd, None, false);
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            cf_paint(hwnd, st);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let (x, y) = mouse_xy(lparam);
            let mut pt = POINT { x, y };
            let _ = ScreenToClient(hwnd, &mut pt);
            LRESULT(if cf_hit_all(hwnd, st, pt.x, pt.y).is_some() { 1 } else { 2 })
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let hit = cf_hit_all(hwnd, st, x, y);
            if !st.tracking.get() {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                st.tracking.set(true);
            }
            if hit != st.hover.get() {
                st.hover.set(hit);
                redraw();
            }
            LRESULT(0)
        }
        WM_SETCURSOR if st.hover.get().is_some_and(|i| i >= CF_LINK) => {
            if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                SetCursor(hand);
            }
            LRESULT(1)
        }
        WM_MOUSELEAVE => {
            st.tracking.set(false);
            st.hover.set(None);
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            if let Some(i) = cf_hit_all(hwnd, st, x, y) {
                st.down.set(Some(i));
                st.hover.set(Some(i));
                if i < st.count() {
                    st.focus.set(i);
                }
                st.ring.set(false);
                SetCapture(hwnd);
                redraw();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = st.down.get();
            let _ = ReleaseCapture();
            st.down.set(None);
            if let Some(i) = down {
                if cf_hit_all(hwnd, st, x, y) == Some(i) {
                    match i.checked_sub(CF_LINK).and_then(|n| st.links.get(n)) {
                        Some(l) => crate::release::shell_open(l.url),
                        None => st.finish(hwnd, i == 0),
                    }
                }
            }
            redraw();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            st.down.set(None);
            redraw();
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if lparam.0 & (1 << 30) != 0 {
                return LRESULT(0);
            }
            let vk = wparam.0 as u32;
            if vk == VK_ESCAPE.0 as u32 {
                st.finish(hwnd, false);
            } else if vk == VK_RETURN.0 as u32 || vk == VK_SPACE.0 as u32 {
                st.finish(hwnd, st.focus.get() == 0);
            } else if st.count() > 1 && (vk == VK_TAB.0 as u32 || vk == VK_LEFT.0 as u32 || vk == VK_RIGHT.0 as u32) {
                st.focus.set(if vk == VK_LEFT.0 as u32 { 0 } else if vk == VK_RIGHT.0 as u32 { 1 } else { 1 - st.focus.get() });
                st.ring.set(true);
                redraw();
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            st.finish(hwnd, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            st.done.set(true);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            st.dark.set(app_dark());
            cf_frame(hwnd, st.dark.get());
            redraw();
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let r = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 알림 창 (버튼 1개: 확인)
pub(crate) unsafe fn notify(owner: HWND, title: &str, message: &str) {
    dialog(owner, title, message, "확인", None, 0);
}

/// 확인 창
pub(crate) unsafe fn confirm(owner: HWND, title: &str, message: &str, ok: &str, cancel: &str) -> bool {
    dialog(owner, title, message, ok, Some(cancel), 0)
}

/// 메시지 창을 owner 가운데에 띄우고 닫힐 때까지 기다린다
pub(crate) unsafe fn dialog(owner: HWND, title: &str, message: &str, ok: &str, cancel: Option<&str>, def: usize) -> bool {
    dialog_ex(owner, title, message, ok, cancel, def, Vec::new(), "")
}

/// 정보 창: 본문 아래에 링크와 저작권 문구가 붙는다. ok 를 누르면 true
pub(crate) unsafe fn about_dialog(owner: HWND, title: &str, message: &str, ok: &str, cancel: &str, links: &[(&'static str, &'static str, &'static str)], note: &'static str) -> bool {
    let links = links.iter().map(|&(prefix, label, url)| Link { prefix, label, url, rc: Cell::new(RECT::default()) }).collect();
    dialog_ex(owner, title, message, ok, Some(cancel), 1, links, note)
}

unsafe fn dialog_ex(owner: HWND, title: &str, message: &str, ok: &str, cancel: Option<&str>, def: usize, links: Vec<Link>, note: &'static str) -> bool {
    let fallback = || {
        let flags = if cancel.is_some() { MB_YESNO | MB_ICONQUESTION } else { MB_OK };
        MessageBoxW(owner, &HSTRING::from(message), &HSTRING::from(title), flags) == IDYES
    };
    let hinst: HINSTANCE = match GetModuleHandleW(None) {
        Ok(h) => h.into(),
        Err(_) => return fallback(),
    };
    register(hinst, w!("MpvPlayerConfirm"), Some(confirm_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), HICON::default());

    let has_owner = !owner.0.is_null() && IsWindow(owner).as_bool();
    let on_main = has_owner && owner == get().main;
    let was_modal = get().modal;

    let (work, mx, my) = cf_place(owner);

    let dark = app_dark();
    let mut st = Dlg {
        links,
        note,
        title: title.to_string(),
        msg: message.to_string(),
        ok: ok.to_string(),
        cancel: cancel.map(str::to_string),
        def,
        done: Cell::new(false),
        yes: Cell::new(false),
        focus: Cell::new(def),
        ring: Cell::new(false),
        hover: Cell::new(None),
        down: Cell::new(None),
        dark: Cell::new(dark),
        tracking: Cell::new(false),
        btn_w: [CF_BTN_W; 2],
    };
    let topmost = has_owner && (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0;
    let ex = if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let parent = if has_owner { owner } else { HWND::default() };
    // 먼저 크기 없이 만들고, 그 창의 DPI 로 크기를 정한다(owner 가 없어도 맞는 배율을 얻는다)
    let hwnd = match CreateWindowExW(ex, w!("MpvPlayerConfirm"), &HSTRING::from(title), WS_POPUP, mx, my, 0, 0, parent, None, hinst, None) {
        Ok(h) => h,
        Err(_) => return fallback(),
    };
    let d = GetDpiForWindow(hwnd).max(96);

    let screen = GetDC(None);
    let font = mkfont(sc(12, d), 400);
    let old = SelectObject(screen, HGDIOBJ(font.0));
    let text_h = |width: i32| {
        if let Some(h) = dwtext::text_height(screen, font, message, width - 2 * sc(CF_PAD, d)) {
            return h;
        }
        let mut tr = rect(0, 0, width - 2 * sc(CF_PAD, d), 0);
        let mut w16: Vec<u16> = message.encode_utf16().collect();
        DrawTextW(screen, &mut w16, &mut tr, DT_CF_BODY | DT_CALCRECT);
        tr.bottom - tr.top
    };
    // 버튼 글자가 잘리지 않게 폭을 잰다(좌우 여백 14씩, 최소 CF_BTN_W)
    for (i, label) in [Some(ok), cancel].into_iter().flatten().enumerate() {
        let mut tr = rect(0, 0, 0, 0);
        let mut w16: Vec<u16> = label.encode_utf16().collect();
        DrawTextW(screen, &mut w16, &mut tr, DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
        st.btn_w[i] = CF_BTN_W.max((tr.right - tr.left) * 96 / d as i32 + 28);
    }
    let mut cw = sc(CF_W, d);
    let mut th = text_h(cw);
    if !st.links.is_empty() {
        cw = sc(CF_W_ABOUT, d);
        th = text_h(cw);
    } else if th > sc(150, d) {
        cw = sc(CF_W_LONG, d);
        th = text_h(cw);
    }
    SelectObject(screen, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
    ReleaseDC(None, screen);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &st as *const Dlg as isize);
    let ch = (sc(CF_BODY_TOP, d) + th + cf_extra_h(st.links.len(), note, d) + sc(CF_PAD, d) + sc(CF_FOOT_H, d)).min(work.bottom - work.top);
    let x = (mx - cw / 2).min(work.right - cw).max(work.left);
    let y = (my - ch / 2).min(work.bottom - ch).max(work.top);
    let _ = SetWindowPos(hwnd, None, x, y, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
    cf_frame(hwnd, dark);

    if on_main {
        crate::st(|s| s.modal = true);
    }
    let mut was_disabled = false;
    if has_owner {
        // 바뀐 설정값(스위치 등)이 창 뒤에 바로 보이게 먼저 다시 그린다
        let _ = InvalidateRect(owner, None, false);
        was_disabled = EnableWindow(owner, false).as_bool();
    }
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(hwnd);
    let mut msg = MSG::default();
    while !st.done.get() && IsWindow(hwnd).as_bool() {
        if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
            PostQuitMessage(0);
            break;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let yes = st.yes.get();
    if has_owner && !was_disabled {
        let _ = EnableWindow(owner, true);
    }
    if IsWindow(hwnd).as_bool() {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
    if has_owner {
        let _ = SetForegroundWindow(owner);
    }
    if on_main {
        crate::st(|s| s.modal = was_modal);
        poke();
    }
    yes
}

// --- 글자 입력 창(고급 탭에서 쓰는 작은 모달 창)
const IN_W: i32 = 520;
const IN_EDIT_H: i32 = 200; // 여러 줄 입력 칸의 높이
const IN_HEAD_H: i32 = 26; // 주소 목록의 열 제목 높이
const IN_ROWS: i32 = 10; // 주소 목록에 한 번에 보이는 줄 수 // 주소 목록 칸의 높이
const IN_LBTN_H: i32 = 28; // 주소 목록 버튼 높이
/// 주소 목록 버튼(이름, 너비)
const IN_LBTNS: [(&str, i32); 6] = [("추가", 64), ("이름 변경", 80), ("위로", 56), ("아래로", 64), ("삭제", 56), ("모두 삭제", 80)];
const IN_LBTN_LEFT: usize = 4; // 주소 목록 버튼 중 왼쪽에 놓는 개수
const IN_LINE_H: i32 = 26; // 주소 열기 창의 주소·제목 입력 칸 높이
const IN_LABEL_W: i32 = 40; // 입력 칸 왼쪽의 "주소"·"제목" 글자 너비

/// 입력 창 하나의 상태 (창의 GWLP_USERDATA 에 주소를 넣어 둔다)
struct Input {
    title: String,
    prompt: String,
    multiline: bool,
    edit: Cell<HWND>,
    urls: bool, // 주소 열기 창: 입력 칸 아래에 주소 목록이 있다
    list: Cell<HWND>, // 주소 목록(LISTBOX)
    name: Cell<HWND>, // 주소 열기 창의 제목 입력 칸
    picked: RefCell<Option<String>>, // 목록에서 골라 제목 칸을 채운 주소
    font: Cell<HFONT>, // 입력 칸 글꼴
    brush: Cell<HBRUSH>, // 입력 칸 바탕
    prompt_h: Cell<i32>, // 안내 글 높이(화면 배율 적용)
    line_h: Cell<i32>, // 입력 칸의 한 줄 높이
    focus: Cell<usize>, // 0 = 확인, 1 = 취소, 2 = 입력 칸, 3 = 주소 목록, 4 = 제목 칸
    hover: Cell<Option<usize>>,
    down: Cell<Option<usize>>,
    dark: Cell<bool>,
    tracking: Cell<bool>,
    done: Cell<bool>,
    result: RefCell<Option<String>>,
}

impl Input {
    unsafe fn finish(&self, hwnd: HWND, ok: bool) {
        if ok {
            let e = self.edit.get();
            let n = GetWindowTextLengthW(e).max(0) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = GetWindowTextW(e, &mut buf).max(0) as usize;
            *self.result.borrow_mut() = Some(String::from_utf16_lossy(&buf[..got.min(n)]).replace("\r\n", "\n"));
        }
        self.done.set(true);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    }
}

/// 안내 글의 위쪽 위치(96 DPI 기준): 제목(18 + 24) 아래 8
const IN_PROMPT_TOP: i32 = 50;

/// 입력 칸(테두리 포함)의 위치
fn in_box(st: &Input, cw: i32, ch: i32, d: u32) -> RECT {
    let pad = sc(CF_PAD, d);
    let top = sc(IN_PROMPT_TOP, d) + st.prompt_h.get() + sc(12, d);
    let line = IN_LINE_H;
    let bottom = if st.multiline { ch - sc(CF_FOOT_H, d) - sc(20, d) } else { top + sc(line, d) };
    let left = if st.urls { pad + sc(IN_LABEL_W, d) } else { pad };
    rect(left, top, cw - pad, bottom)
}

/// 주소 목록 한 줄의 높이(글꼴에 맞춤)
fn in_item_h(st: &Input, d: u32) -> i32 {
    st.line_h.get() + sc(6, d)
}

fn in_height(st: &Input, d: u32) -> i32 {
    let box_h = sc(if st.multiline { IN_EDIT_H } else { IN_LINE_H }, d);
    let list_h = if st.urls { sc(8 + IN_LINE_H + 8 + IN_LBTN_H + 8, d) + sc(12 + IN_HEAD_H, d) + IN_ROWS * in_item_h(st, d) + sc(2, d) } else { 0 };
    let foot = if st.urls { sc(CF_FOOT_H, d) } else { sc(20, d) + sc(CF_FOOT_H, d) };
    sc(IN_PROMPT_TOP, d) + st.prompt_h.get() + sc(12, d) + box_h + list_h + foot
}

/// 제목 입력 칸(테두리 포함)의 위치: 주소 입력 칸 아래
fn in_title_box(st: &Input, cw: i32, ch: i32, d: u32) -> RECT {
    let b = in_box(st, cw, ch, d);
    let top = b.bottom + sc(8, d);
    rect(b.left, top, b.right, top + sc(IN_LINE_H, d))
}

/// 주소 목록 버튼 i 의 위치: 제목 칸 바로 아래 왼쪽부터
fn in_list_btn(st: &Input, i: usize, cw: i32, ch: i32, d: u32) -> RECT {
    let span = |r: &[(&str, i32)]| r.iter().map(|&(_, w)| sc(w, d) + sc(8, d)).sum::<i32>();
    let x = if i < IN_LBTN_LEFT { sc(CF_PAD, d) + span(&IN_LBTNS[..i]) } else { cw - sc(CF_PAD, d) + sc(8, d) - span(&IN_LBTNS[i..]) };
    let y = in_title_box(st, cw, ch, d).bottom + sc(8, d);
    rect(x, y, x + sc(IN_LBTNS[i].1, d), y + sc(IN_LBTN_H, d))
}

/// 주소 목록 칸(테두리 포함)의 위치: 버튼 아래부터 아래쪽 버튼 줄 위까지
fn in_list_box(st: &Input, cw: i32, ch: i32, d: u32) -> RECT {
    let b = in_box(st, cw, ch, d);
    let top = in_title_box(st, cw, ch, d).bottom + sc(8 + IN_LBTN_H + 8, d);
    rect(sc(CF_PAD, d), top, b.right, (ch - sc(CF_FOOT_H, d)).max(top))
}

/// 주소 열기 창 오른쪽 위의 닫기(×) 버튼 번호: 주소 목록 버튼 다음
const IN_CLOSE: usize = 2 + IN_LBTNS.len();

fn in_close_btn(cw: i32, d: u32) -> RECT {
    rect(cw - sc(46, d), 0, cw, sc(32, d))
}

/// 닫기(×) 버튼: 평소에는 바탕과 같고, 올리거나 누르면 빨간 바탕에 흰 ×
unsafe fn in_draw_close(hdc: HDC, b: &RECT, hot: bool, pressed: bool, bg: COLORREF, text: COLORREF, d: u32) {
    let back = if pressed { rgb(200, 64, 49) } else if hot { rgb(196, 43, 28) } else { bg };
    fill_rect(hdc, b, back);
    let color = if hot || pressed { rgb(255, 255, 255) } else { text };
    // 설정창 타이틀 바(윈도우 기본)의 닫기 버튼과 같은 글리프를 같은 크기(10px)로 그린다
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let fluent = std::path::Path::new(&root).join("Fonts").join("SegoeIcons.ttf").is_file();
    let face = if fluent { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };
    let font = CreateFontW(
        -sc(10, d), 0, 0, 0, 400, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        face,
    );
    draw_text(hdc, font, "\u{E8BB}", b, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    let _ = DeleteObject(HGDIOBJ(font.0));
}

/// (x, y) 아래의 버튼: 0 = 확인, 1 = 취소, 2.. = 주소 목록 버튼, IN_CLOSE = 닫기(×)
unsafe fn in_hit(hwnd: HWND, st: &Input, x: i32, y: i32) -> Option<usize> {
    let d = GetDpiForWindow(hwnd).max(96);
    let (cw, ch) = client_size(hwnd);
    let ok = (0..2).find(|&i| {
        let b = cf_btn(i, &[CF_BTN_W; 2], cw, ch, d);
        x >= b.left && x < b.right && y >= b.top && y < b.bottom
    });
    if ok.is_some() {
        return ok;
    }
    let c = in_close_btn(cw, d);
    if x >= c.left && x < c.right && y >= c.top && y < c.bottom {
        return Some(IN_CLOSE);
    }
    if !st.urls {
        return None;
    }
    (0..IN_LBTNS.len())
        .find(|&i| {
            let b = in_list_btn(st, i, cw, ch, d);
            x >= b.left && x < b.right && y >= b.top && y < b.bottom
        })
        .map(|i| i + 2)
}

unsafe fn in_edit_text(st: &Input) -> String {
    in_window_text(st.edit.get())
}

/// 제목 칸의 글자
unsafe fn in_name_text(st: &Input) -> String {
    in_window_text(st.name.get()).replace(['\t', '\r', '\n'], " ").trim().to_string()
}

unsafe fn in_window_text(e: HWND) -> String {
    let n = GetWindowTextLengthW(e).max(0) as usize;
    let mut buf = vec![0u16; n + 1];
    let got = GetWindowTextW(e, &mut buf).max(0) as usize;
    String::from_utf16_lossy(&buf[..got.min(n)])
}

/// 저장해 둔 주소로 목록 칸을 다시 채우고 sel 번째를 고른다
unsafe fn in_list_fill(st: &Input, sel: Option<usize>) {
    let l = st.list.get();
    SendMessageW(l, 0x0184, WPARAM(0), LPARAM(0));
    let urls = url_list();
    for (u, _) in &urls {
        let w: Vec<u16> = u.encode_utf16().chain(Some(0)).collect();
        SendMessageW(l, 0x0180, WPARAM(0), LPARAM(w.as_ptr() as isize));
    }
    if let Some(i) = sel.filter(|_| !urls.is_empty()) {
        SendMessageW(l, 0x0186, WPARAM(i.min(urls.len() - 1)), LPARAM(0));
    }
    if let Ok(parent) = GetParent(l) {
        let _ = InvalidateRect(parent, None, false);
    }
}

/// 목록에서 고른 주소의 번호
unsafe fn in_list_sel(st: &Input) -> Option<usize> {
    let i = SendMessageW(st.list.get(), 0x0188, WPARAM(0), LPARAM(0)).0;
    usize::try_from(i).ok().filter(|&i| i < url_list().len())
}

/// 고른 주소를 입력 칸에 옮긴다([확인]을 누르면 그 주소가 재생된다)
unsafe fn in_list_pick(st: &Input) {
    if let Some((u, title)) = in_list_sel(st).and_then(|i| url_list().get(i).cloned()) {
        st.picked.replace(None);
        let _ = SetWindowTextW(st.edit.get(), &HSTRING::from(u.as_str()));
        let _ = SetWindowTextW(st.name.get(), &HSTRING::from(title));
        st.picked.replace(Some(u));
    }
}

/// 고른 주소를 바로 재생한다(더블클릭, 목록에서 Enter)
unsafe fn in_list_play(hwnd: HWND, st: &Input) {
    if in_list_sel(st).is_some() {
        in_list_pick(st);
        st.finish(hwnd, true);
    }
}

/// 입력 칸의 주소를 목록에 추가한다
unsafe fn in_list_add(hwnd: HWND, st: &Input) {
    let Some(url) = crate::ytdl::clean_input(&in_edit_text(st)) else {
        notify(hwnd, "주소 열기", "추가할 수 있는 주소가 아닙니다.\nhttp://, https://, rtsp://, rtmp:// 등으로 시작하는 주소를 입력해 주세요.");
        return;
    };
    let mut v = url_list();
    let title = in_name_text(st);
    let i = match v.iter().position(|(u, _)| *u == url) {
        // 제목 칸에서 Enter: 이미 있는 주소는 제목만 바꾼다
        Some(i) => {
            if !title.is_empty() || st.picked.borrow().as_deref() == Some(url.as_str()) {
                v[i].1 = title;
                set_url_list(v);
            }
            i
        }
        None => {
            v.push((url, title));
            let i = v.len() - 1;
            set_url_list(v);
            i
        }
    };
    if let Some((u, _)) = url_list().get(i) {
        crate::prefetch_urls(vec![u.clone()], true);
    }
    in_list_fill(st, Some(i));
    in_list_pick(st);
    let e = st.edit.get();
    let _ = SetFocus(e);
    SendMessageW(e, 0x00B1, WPARAM(0), LPARAM(-1));
}

unsafe fn in_list_remove(st: &Input) {
    let Some(i) = in_list_sel(st) else { return };
    let mut v = url_list();
    let (gone, _) = v.remove(i);
    set_url_list(v);
    in_list_fill(st, Some(i));
    if in_edit_text(st) == gone {
        let _ = SetWindowTextW(st.edit.get(), w!(""));
        let _ = SetWindowTextW(st.name.get(), w!(""));
        in_list_pick(st);
    }
}

/// 고른 주소의 제목을 제목 칸의 글자로 바꾼다
unsafe fn in_list_rename(st: &Input) {
    let Some(i) = in_rename_target(st) else { return };
    let mut v = url_list();
    let name = in_name_text(st);
    let l = st.list.get();
    if v[i].1 == name {
        SendMessageW(l, 0x0186, WPARAM(i), LPARAM(0));
        let _ = SetFocus(st.name.get());
        SendMessageW(st.name.get(), 0x00B1, WPARAM(0), LPARAM(-1));
    } else {
        v[i].1 = name;
        set_url_list(v);
        SendMessageW(l, 0x0186, WPARAM(i), LPARAM(0));
        let _ = InvalidateRect(l, None, true);
    }
    if let Ok(parent) = GetParent(l) {
        let _ = InvalidateRect(parent, None, false);
    }
}

/// 주소 열(오른쪽)이 시작하는 곳: 목록 왼쪽 끝에서의 거리
fn in_split(list_w: i32, d: u32) -> i32 {
    sc(4, d) + (list_w - sc(8, d)) * 2 / 5
}

/// [이름 변경]이 바꿀 항목: 입력 칸의 주소와 같은 항목, 입력 칸에 올바른 주소가 없으면 고른 항목
unsafe fn in_rename_target(st: &Input) -> Option<usize> {
    let text = in_edit_text(st);
    let urls = url_list();
    let clean = crate::ytdl::clean_input(&text);
    urls.iter()
        .position(|(u, _)| *u == text || Some(u) == clean.as_ref())
        .or_else(|| if clean.is_none() { in_list_sel(st) } else { None })
}

/// 목록 한 줄을 그린다: 왼쪽에 이름(없으면 빈칸), 오른쪽에 주소
unsafe fn in_list_draw(st: &Input, hwnd: HWND, di: &DRAWITEMSTRUCT) {
    let p = pal(st.dark.get());
    let selected = di.itemState.0 & 1 != 0;
    fill_rect(di.hDC, &di.rcItem, if selected { p.accent } else { p.field });
    let urls = url_list();
    let Some((url, title)) = urls.get(di.itemID as usize) else { return };
    let d = GetDpiForWindow(hwnd).max(96);
    let r = di.rcItem;
    let (left, right) = (r.left + sc(4, d), r.right - sc(4, d));
    let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
    let (main, sub) = if selected { (p.on_accent, p.on_accent) } else { (p.text, p.sub) };
    let mut wr = RECT::default();
    let _ = GetWindowRect(st.list.get(), &mut wr);
    let split = r.left + in_split(wr.right - wr.left, d);
    draw_text(di.hDC, st.font.get(), title, &rect(left, r.top, split - sc(10, d), r.bottom), main, flags);
    draw_text(di.hDC, st.font.get(), url, &rect(split, r.top, right, r.bottom), sub, flags);
}

/// 고른 주소를 한 칸 위(up) 또는 아래로 옮긴다
unsafe fn in_list_move(st: &Input, up: bool) {
    let Some(i) = in_list_sel(st) else { return };
    let mut v = url_list();
    let Some(j) = (if up { i.checked_sub(1) } else { Some(i + 1) }).filter(|&j| j < v.len()) else { return };
    v.swap(i, j);
    set_url_list(v);
    // 다시 채워도 보던 위치가 튀지 않게 한다
    let l = st.list.get();
    let top = SendMessageW(l, 0x018E, WPARAM(0), LPARAM(0)).0.max(0) as usize;
    in_list_fill(st, None);
    SendMessageW(l, 0x0197, WPARAM(top), LPARAM(0));
    SendMessageW(l, 0x0186, WPARAM(j), LPARAM(0));
}

unsafe fn in_list_clear(hwnd: HWND, st: &Input) {
    if url_list().is_empty() {
        return;
    }
    if confirm(hwnd, "주소 열기", "저장해 둔 주소를 모두 삭제할까요?", "모두 삭제", "취소") {
        set_url_list(Vec::new());
        in_list_fill(st, None);
    }
}

/// 버튼 i 를 지금 누를 수 있는지
unsafe fn in_enabled(st: &Input, i: usize) -> bool {
    if !st.urls || i < 2 || i == IN_CLOSE {
        return true;
    }
    let urls = url_list();
    let sel = in_list_sel(st);
    match i {
        2 => crate::ytdl::clean_input(&in_edit_text(st)).is_some_and(|u| !urls.iter().any(|(v, _)| *v == u)),
        3 => in_rename_target(st).is_some(),
        4 => sel.is_some_and(|s| s > 0),
        5 => sel.is_some_and(|s| s + 1 < urls.len()),
        6 => sel.is_some(),
        _ => !urls.is_empty(),
    }
}

/// 주소 목록 버튼 동작 (i 는 버튼 번호 2..)
unsafe fn in_list_action(hwnd: HWND, st: &Input, i: usize) {
    match i {
        2 => in_list_add(hwnd, st),
        3 => in_list_rename(st),
        4 => in_list_move(st, true),
        5 => in_list_move(st, false),
        6 => in_list_remove(st),
        _ => in_list_clear(hwnd, st),
    }
}

/// 화면 배율에 맞춰 글꼴을 만들고 안내 글 높이를 잰다
unsafe fn in_metrics(st: &Input, d: u32) {
    let font = mkfont(sc(12, d), 400);
    let screen = GetDC(None);
    let old = SelectObject(screen, HGDIOBJ(font.0));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(screen, &mut tm);
    st.line_h.set(tm.tmHeight);
    let mut tr = rect(0, 0, sc(IN_W, d) - 2 * sc(CF_PAD, d), 0);
    let mut w16: Vec<u16> = st.prompt.encode_utf16().collect();
    DrawTextW(screen, &mut w16, &mut tr, DT_CF_BODY | DT_CALCRECT);
    let width = sc(IN_W, d) - 2 * sc(CF_PAD, d);
    st.prompt_h.set(dwtext::text_height(screen, font, &st.prompt, width).unwrap_or(tr.bottom - tr.top));
    SelectObject(screen, old);
    ReleaseDC(None, screen);
    SendMessageW(st.edit.get(), WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    if st.urls {
        SendMessageW(st.list.get(), WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        SendMessageW(st.name.get(), WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        let item_h = in_item_h(st, d);
        SendMessageW(st.list.get(), 0x01A0, WPARAM(0), LPARAM(item_h as isize));
    }
    let prev = st.font.replace(font);
    if !prev.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(prev.0));
    }
}

/// 여러 줄 입력 칸: 내용이 넘칠 때만 스크롤 막대를 보인다
unsafe fn in_scrollbar(st: &Input) {
    if !st.multiline {
        return;
    }
    let e = st.edit.get();
    let lines = SendMessageW(e, 0x00BA, WPARAM(0), LPARAM(0)).0 as i32;
    let mut rc = RECT::default();
    let _ = GetClientRect(e, &mut rc);
    let _ = ShowScrollBar(e, SB_VERT, lines > rc.bottom / st.line_h.get().max(1));
}

/// 입력 칸(EDIT)을 테두리 안쪽에 놓는다
unsafe fn in_move_edit(hwnd: HWND, st: &Input) {
    let d = GetDpiForWindow(hwnd).max(96);
    let (cw, ch) = client_size(hwnd);
    let b = in_box(st, cw, ch, d);
    let r = if st.multiline {
        rect(b.left + sc(10, d), b.top + sc(8, d), b.right - sc(3, d), b.bottom - sc(8, d))
    } else {
        let h = st.line_h.get();
        let top = b.top + ((b.bottom - b.top) - h) / 2;
        rect(b.left + sc(10, d), top, b.right - sc(10, d), top + h)
    };
    let _ = SetWindowPos(st.edit.get(), None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    in_scrollbar(st);
    if st.urls {
        let n = in_title_box(st, cw, ch, d);
        let h = st.line_h.get();
        let top = n.top + ((n.bottom - n.top) - h) / 2;
        let _ = SetWindowPos(st.name.get(), None, n.left + sc(10, d), top, n.right - n.left - sc(20, d), h, SWP_NOZORDER | SWP_NOACTIVATE);
        let l = in_list_box(st, cw, ch, d);
        let _ = SetWindowPos(st.list.get(), None, l.left + sc(6, d), l.top + sc(6 + IN_HEAD_H, d), l.right - l.left - sc(9, d), (l.bottom - l.top - sc(12 + IN_HEAD_H, d)).min(IN_ROWS * in_item_h(st, d)), SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 어둡게 / 밝게: 창 테두리, 입력 칸 바탕, 스크롤 막대
unsafe fn in_theme(hwnd: HWND, st: &Input) {
    let dark = app_dark();
    st.dark.set(dark);
    cf_frame(hwnd, dark);
    let prev = st.brush.replace(CreateSolidBrush(pal(dark).field));
    if !prev.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(prev.0));
    }
    let _ = SetWindowTheme(st.edit.get(), if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, PCWSTR::null());
    let _ = InvalidateRect(st.edit.get(), None, true);
    if st.urls {
        let _ = SetWindowTheme(st.list.get(), if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, PCWSTR::null());
        let _ = InvalidateRect(st.list.get(), None, true);
        let _ = SetWindowTheme(st.name.get(), if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, PCWSTR::null());
        let _ = InvalidateRect(st.name.get(), None, true);
    }
    let _ = InvalidateRect(hwnd, None, false);
}

/// 입력 칸 테두리: 둥근 모서리 4, 초점이 있으면 아래쪽에 강조색 2px (Windows 11 입력 상자)
unsafe fn in_frame_box(hdc: HDC, b: &RECT, focus: bool, bg: COLORREF, p: &Pal, d: u32) {
    let e = sc(8, d);
    let px = sc(1, d).max(1);
    let under = if focus { sc(2, d).max(2) } else { px };
    let low = if focus { p.accent } else { p.btn_line };
    fill_rect(hdc, &rect(b.left, b.top + e, b.right, b.bottom - e), p.btn_line);
    fill_rect(hdc, &rect(b.left + px, b.top + e, b.right - px, b.bottom - e), p.field);
    let k = AA_K;
    let (w, h, rad) = ((b.right - b.left) * k, (b.bottom - b.top) * k, sc(4, d) * k);
    for (top, bottom) in [(b.top, b.top + e), (b.bottom - e, b.bottom)] {
        let dy = (b.top - top) * k;
        aa_box(hdc, rect(b.left, top, b.right, bottom), bg, |mem| {
            fill_round(mem, 0, dy, w - 1, dy + h - 1, rad, low);
            fill_round(mem, 0, dy, w - 1, dy + h - 1 - under * k, rad, p.btn_line);
            fill_round(mem, px * k, dy + px * k, w - 1 - px * k, dy + h - 1 - under * k, rad - px * k, p.field);
        });
    }
}

unsafe fn in_paint(hwnd: HWND, st: &Input) {
    paint_buffered(hwnd, |hdc, rc| {
        let d = GetDpiForWindow(hwnd).max(96);
        let (cw, ch) = (rc.right, rc.bottom);
        let p = pal(st.dark.get());
        let body = cf_body(st.dark.get());
        fill_rect(hdc, &rc, body);

        let mf = sc(12, d);
        let f_title = mkfont((mf * 115 + 50) / 100, 600);
        let f_body = mkfont(mf, 400);
        let pad = sc(CF_PAD, d);
        draw_text(hdc, f_title, &st.title, &rect(pad, sc(18, d), cw - pad, sc(42, d)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
        let top = sc(IN_PROMPT_TOP, d);
        draw_text(hdc, f_body, &st.prompt, &rect(pad, top, cw - pad, top + st.prompt_h.get()), p.text, DT_CF_BODY);

        in_frame_box(hdc, &in_box(st, cw, ch, d), st.focus.get() == 2, body, &p, d);

        let ring = if st.focus.get() < 2 { Some(st.focus.get()) } else { None };
        cf_footer(hdc, cw, ch, d, st.dark.get(), f_body, &["확인", "취소"], 0, st.hover.get(), st.down.get(), ring, &[CF_BTN_W; 2]);
        if st.urls {
            let n = in_title_box(st, cw, ch, d);
            let a = in_box(st, cw, ch, d);
            for (label, b) in [("주소", &a), ("이름", &n)] {
                draw_text(hdc, f_body, label, &rect(pad, b.top, b.left, b.bottom), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
            in_frame_box(hdc, &n, st.focus.get() == 4, body, &p, d);
            for (i, &(label, _)) in IN_LBTNS.iter().enumerate() {
                let b = in_list_btn(st, i, cw, ch, d);
                let en = in_enabled(st, i + 2);
                let pressed = en && st.down.get() == Some(i + 2) && st.hover.get() == Some(i + 2);
                let hot = en && st.hover.get() == Some(i + 2) && st.down.get().is_none();
                let fill = if pressed { p.btn_down } else if hot { p.btn_hot } else { p.btn };
                draw_button(hdc, &b, fill, body, &p, d);
                let text = if !en { p.dis } else if pressed { p.sub } else { p.text };
                draw_text(hdc, f_body, label, &b, text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
            let l = in_list_box(st, cw, ch, d);
            in_frame_box(hdc, &l, false, body, &p, d);
            let (lx, lw) = (l.left + sc(6, d), l.right - l.left - sc(9, d));
            let split = lx + in_split(lw, d);
            let bottom = l.top + sc(6 + IN_HEAD_H, d);
            let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
            draw_text(hdc, f_body, "이름", &rect(lx + sc(4, d), l.top + sc(4, d), split, bottom - sc(2, d)), p.sub, flags);
            draw_text(hdc, f_body, "주소", &rect(split, l.top + sc(4, d), l.right - sc(6, d), bottom - sc(2, d)), p.sub, flags);
            let px = sc(1, d).max(1);
            fill_rect(hdc, &rect(split - sc(6, d), l.top + sc(9, d), split - sc(6, d) + px, bottom - sc(7, d)), p.btn_line);
            fill_rect(hdc, &rect(l.left + px, bottom - px, l.right - px, bottom), p.btn_line);
        }
        let pressed = st.down.get() == Some(IN_CLOSE) && st.hover.get() == Some(IN_CLOSE);
        let hot = st.hover.get() == Some(IN_CLOSE) && st.down.get().is_none();
        in_draw_close(hdc, &in_close_btn(cw, d), hot, pressed, body, p.text, d);
        let _ = DeleteObject(HGDIOBJ(f_title.0));
        let _ = DeleteObject(HGDIOBJ(f_body.0));
    });
}

/// 입력 창의 키 처리(입력 칸과 버튼 공통)
unsafe fn in_key(hwnd: HWND, st: &Input, vk: u32, lparam: LPARAM) -> bool {
    let focus = st.focus.get();
    let set_focus = |f: usize| {
        st.focus.set(f);
        let _ = SetFocus(match f {
            2 => st.edit.get(),
            3 => st.list.get(),
            4 => st.name.get(),
            _ => hwnd,
        });
        let _ = InvalidateRect(hwnd, None, false);
    };
    if vk == VK_ESCAPE.0 as u32 {
        st.finish(hwnd, false);
    } else if vk == VK_RETURN.0 as u32 {
        if focus == 2 && st.multiline && GetKeyState(VK_CONTROL.0 as i32) >= 0 {
            return false;
        }
        if lparam.0 & (1 << 30) == 0 {
            if focus == 4 {
                in_list_add(hwnd, st);
            } else if focus == 3 {
                in_list_play(hwnd, st);
            } else {
                st.finish(hwnd, focus != 1);
            }
        }
    } else if vk == VK_TAB.0 as u32 {
        let back = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let order: &[usize] = if st.urls { &[2, 4, 3, 0, 1] } else { &[2, 0, 1] };
        let at = order.iter().position(|&f| f == focus).unwrap_or(0);
        set_focus(order[(at + if back { order.len() - 1 } else { 1 }) % order.len()]);
    } else if focus == 3 && vk == 0x71 {
        if in_list_sel(st).is_some() {
            in_list_pick(st);
            set_focus(4);
            SendMessageW(st.name.get(), 0x00B1, WPARAM(0), LPARAM(-1));
        }
    } else if focus == 3 && vk == VK_DELETE.0 as u32 {
        in_list_remove(st);
    } else if focus < 2 && vk == VK_SPACE.0 as u32 {
        st.finish(hwnd, focus == 0);
    } else if focus < 2 && (vk == VK_LEFT.0 as u32 || vk == VK_RIGHT.0 as u32) {
        set_focus(if vk == VK_LEFT.0 as u32 { 0 } else { 1 });
    } else {
        return false;
    }
    true
}

unsafe extern "system" fn input_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Input;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &*ptr;
    let redraw = || {
        let _ = InvalidateRect(hwnd, None, false);
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            in_paint(hwnd, st);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | 0x0134 => {
            let p = pal(st.dark.get());
            let hdc = HDC(wparam.0 as *mut _);
            SetTextColor(hdc, p.text);
            SetBkColor(hdc, p.field);
            LRESULT(st.brush.get().0 as isize)
        }
        WM_DRAWITEM if st.urls => {
            in_list_draw(st, hwnd, &*(lparam.0 as *const DRAWITEMSTRUCT));
            LRESULT(1)
        }
        WM_COMMAND => {
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let from_name = st.urls && lparam.0 == st.name.get().0 as isize;
            if st.urls && lparam.0 == st.list.get().0 as isize {
                match code {
                    1 => {
                        in_list_pick(st);
                        redraw();
                    }
                    2 => in_list_play(hwnd, st),
                    4 => {
                        st.focus.set(3);
                        redraw();
                    }
                    _ => {}
                }
            } else if code == 0x0300 {
                in_scrollbar(st);
                if st.urls && !from_name {
                    let stale = st.picked.borrow().as_ref().is_some_and(|u| *u != in_edit_text(st));
                    if stale {
                        st.picked.replace(None);
                        let _ = SetWindowTextW(st.name.get(), w!(""));
                    }
                }
                if st.urls {
                    redraw();
                }
            } else if code == 0x0100 {
                st.focus.set(if from_name { 4 } else { 2 });
                redraw();
            }
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if st.focus.get() == 2 {
                let _ = SetFocus(st.edit.get());
            } else if st.focus.get() == 3 {
                let _ = SetFocus(st.list.get());
            } else if st.focus.get() == 4 {
                let _ = SetFocus(st.name.get());
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let (x, y) = mouse_xy(lparam);
            let mut pt = POINT { x, y };
            let _ = ScreenToClient(hwnd, &mut pt);
            let d = GetDpiForWindow(hwnd).max(96);
            let (cw, ch) = client_size(hwnd);
            let b = in_box(st, cw, ch, d);
            let in_b = pt.x >= b.left && pt.x < b.right && pt.y >= b.top && pt.y < b.bottom;
            let n = in_title_box(st, cw, ch, d);
            let in_n = st.urls && pt.x >= n.left && pt.x < n.right && pt.y >= n.top && pt.y < n.bottom;
            LRESULT(if in_b || in_n || in_hit(hwnd, st, pt.x, pt.y).is_some() { 1 } else { 2 })
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            let hit = in_hit(hwnd, st, x, y);
            if !st.tracking.get() {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut tme);
                st.tracking.set(true);
            }
            if hit != st.hover.get() {
                st.hover.set(hit);
                redraw();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            st.tracking.set(false);
            st.hover.set(None);
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            if let Some(i) = in_hit(hwnd, st, x, y) {
                if in_enabled(st, i) {
                    st.down.set(Some(i));
                    st.hover.set(Some(i));
                    SetCapture(hwnd);
                    redraw();
                }
            } else {
                let d = GetDpiForWindow(hwnd).max(96);
                let (cw, ch) = client_size(hwnd);
                if st.urls && y >= in_title_box(st, cw, ch, d).top {
                    st.focus.set(4);
                    let _ = SetFocus(st.name.get());
                } else {
                    st.focus.set(2);
                    let _ = SetFocus(st.edit.get());
                }
                redraw();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = st.down.get();
            let _ = ReleaseCapture();
            st.down.set(None);
            if let Some(i) = down {
                if in_hit(hwnd, st, x, y) == Some(i) {
                    if i < 2 || i == IN_CLOSE {
                        st.finish(hwnd, i == 0);
                    } else {
                        if i == 1 + IN_LBTNS.len() {
                            st.hover.set(None);
                        }
                        in_list_action(hwnd, st, i);
                    }
                }
            }
            redraw();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            st.down.set(None);
            redraw();
            LRESULT(0)
        }
        WM_CLOSE => {
            st.finish(hwnd, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            st.done.set(true);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            in_theme(hwnd, st);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            let r = *(lparam.0 as *const RECT);
            let d = ((wparam.0 & 0xFFFF) as u32).max(96);
            in_metrics(st, d);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, sc(IN_W, d), in_height(st, d), SWP_NOZORDER | SWP_NOACTIVATE);
            in_move_edit(hwnd, st);
            redraw();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 글자를 입력받는 창을 띄우고 [확인]을 누르면 입력한 글자를, 취소하면 None 을 돌려준다
pub(crate) unsafe fn ask_url(owner: HWND) -> Option<String> {
    let prompt = "영상 주소를 입력하거나 붙여 넣으세요.\nYouTube 주소, 영상 파일 주소(.mp4 .m3u8 등), 스트리밍 주소(rtsp, rtmp)를 열 수 있습니다.\n이름을 적고 [추가]하면 목록에 함께 저장됩니다. 목록을 더블클릭하면 바로 재생합니다.";
    input_box(owner, "주소 열기", prompt, "", false, true)
}

unsafe fn input_box(owner: HWND, title: &str, prompt: &str, init: &str, multiline: bool, paste_url: bool) -> Option<String> {
    let hinst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
    register(hinst, w!("MpvPlayerInput"), Some(input_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), HICON::default());
    let st = Input {
        title: title.to_string(),
        prompt: prompt.to_string(),
        multiline,
        edit: Cell::new(HWND::default()),
        urls: paste_url,
        list: Cell::new(HWND::default()),
        name: Cell::new(HWND::default()),
        picked: RefCell::new(None),
        font: Cell::new(HFONT::default()),
        brush: Cell::new(HBRUSH::default()),
        prompt_h: Cell::new(0),
        line_h: Cell::new(16),
        focus: Cell::new(2),
        hover: Cell::new(None),
        down: Cell::new(None),
        dark: Cell::new(app_dark()),
        tracking: Cell::new(false),
        done: Cell::new(false),
        result: RefCell::new(None),
    };
    let (work, mx, my) = cf_place(owner);
    let ex = if (GetWindowLongW(owner, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let hwnd = CreateWindowExW(ex, w!("MpvPlayerInput"), &HSTRING::from(title), WS_POPUP | WS_CLIPCHILDREN, mx, my, 0, 0, owner, None, hinst, None).ok()?;

    let text = init.replace("\r\n", "\n").replace('\n', "\r\n");
    let es = if multiline { WINDOW_STYLE(0x4 | 0x40 | 0x1000) | WS_VSCROLL } else { WINDOW_STYLE(0x80) };
    let edit = match CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), &HSTRING::from(text.as_str()), WS_CHILD | WS_VISIBLE | WS_TABSTOP | es, 0, 0, 0, 0, hwnd, None, hinst, None) {
        Ok(e) => e,
        Err(_) => {
            let _ = DestroyWindow(hwnd);
            return None;
        }
    };
    st.edit.set(edit);
    if st.urls {
        let name = match CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x80), 0, 0, 0, 0, hwnd, None, hinst, None) {
            Ok(n) => n,
            Err(_) => {
                let _ = DestroyWindow(hwnd);
                return None;
            }
        };
        st.name.set(name);
        let ls = WINDOW_STYLE(0x1 | 0x10 | 0x40 | 0x100) | WS_VSCROLL;
        let list = match CreateWindowExW(WINDOW_EX_STYLE(0), w!("LISTBOX"), PCWSTR::null(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | ls, 0, 0, 0, 0, hwnd, None, hinst, None) {
            Ok(l) => l,
            Err(_) => {
                let _ = DestroyWindow(hwnd);
                return None;
            }
        };
        st.list.set(list);
        in_list_fill(&st, None);
    }
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &st as *const Input as isize);

    let d = GetDpiForWindow(hwnd).max(96);
    in_metrics(&st, d);
    let cw = sc(IN_W, d);
    let ch = in_height(&st, d).min(work.bottom - work.top);
    let x = (mx - cw / 2).min(work.right - cw).max(work.left);
    let y = (my - ch / 2).min(work.bottom - ch).max(work.top);
    let _ = SetWindowPos(hwnd, None, x, y, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
    in_move_edit(hwnd, &st);
    in_theme(hwnd, &st);
    if paste_url {
        SendMessageW(edit, 0x0302, WPARAM(0), LPARAM(0));
        let mut buf = vec![0u16; 4096];
        let n = GetWindowTextW(edit, &mut buf).max(0) as usize;
        match crate::ytdl::clean_input(&String::from_utf16_lossy(&buf[..n.min(buf.len())])) {
            Some(url) => {
                let _ = SetWindowTextW(edit, &HSTRING::from(url));
                let len = GetWindowTextLengthW(edit).max(0) as usize;
                SendMessageW(edit, 0x00B1, WPARAM(len), LPARAM(0));
                SendMessageW(edit, 0x00B7, WPARAM(0), LPARAM(0));
            }
            None => {
                let _ = SetWindowTextW(edit, w!(""));
            }
        }
    }

    let was_disabled = EnableWindow(owner, false).as_bool();
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(edit);
    let mut msg = MSG::default();
    while !st.done.get() && IsWindow(hwnd).as_bool() {
        if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
            PostQuitMessage(0);
            break;
        }
        if msg.message == WM_KEYDOWN && (msg.hwnd == hwnd || msg.hwnd == edit || (st.urls && (msg.hwnd == st.list.get() || msg.hwnd == st.name.get()))) && in_key(hwnd, &st, msg.wParam.0 as u32, msg.lParam) {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if !was_disabled {
        let _ = EnableWindow(owner, true);
    }
    if IsWindow(hwnd).as_bool() {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
    let _ = DeleteObject(HGDIOBJ(st.font.get().0));
    let _ = DeleteObject(HGDIOBJ(st.brush.get().0));
    let _ = SetForegroundWindow(owner);
    st.result.take()
}

fn report_extra(hwnd: HWND, saved: bool, errs: &[String]) {
    let n = parse_extra(&extra_opts()).0.len();
    let mut m = String::new();
    if saved {
        m += &format!("옵션 {n}개를 저장하고 적용했습니다.\n");
    }
    if errs.is_empty() {
        if n == 0 {
            m = String::from("적어 둔 옵션이 없습니다.");
        }
        unsafe {
            notify(hwnd, "mpv 옵션", &m);
        }
    } else {
        m += "\n다음 줄은 지금 적용되지 않았습니다.\n실행할 때만 적용되는 옵션이면 다음 실행부터 적용됩니다.\n\n";
        m += &errs.iter().take(15).cloned().collect::<Vec<_>>().join("\n");
        if errs.len() > 15 {
            m += &format!("\n... 외 {}줄", errs.len() - 15);
        }
        unsafe {
            notify(hwnd, "mpv 옵션", &m);
        }
    }
}

unsafe fn run_open_mpv_args(hwnd: HWND) {
    argwin::open(hwnd, true);
}

/// mpv 옵션 창의 "직접 입력"
unsafe fn run_edit_extra(hwnd: HWND) {
    let prompt = "한 줄에 하나씩 이름=값 으로 적습니다. 예) deband-iterations=2\n이름만 적으면 켬, no-이름 이면 끔입니다.\n# 로 시작하는 줄은 설명입니다.";
    if let Some(text) = input_box(hwnd, "mpv 옵션 직접 입력", prompt, &extra_opts(), true, false) {
        set_extra_opts(&text);
        apply(|_| {});
        let errs = apply_extra_runtime();
        apply_yt_quality(false);
        report_extra(hwnd, true, &errs);
    }
}

unsafe fn run_apply_extra(hwnd: HWND) {
    let errs = apply_extra_runtime();
    apply_yt_quality(false);
    report_extra(hwnd, false, &errs);
}

unsafe fn run_clear_extra(hwnd: HWND) {
    if extra_opts().is_empty() {
        notify(hwnd, "mpv 옵션", "적어 둔 옵션이 없습니다.");
        return;
    }
    let r = confirm(hwnd, "mpv 옵션", "적어 둔 mpv 옵션을 모두 지울까요?", "지우기", "취소");
    if !r {
        return;
    }
    set_extra_opts("");
    apply(|_| {});
    notify(hwnd, "mpv 옵션", "지웠습니다. 이미 적용된 값은 다음 실행부터 풀립니다.");
}

unsafe fn run_edit_whisper_args(hwnd: HWND) {
    argwin::open(hwnd, false);
}

/// 인수 창의 "직접 입력"
unsafe fn run_type_whisper_args(hwnd: HWND) {
    let cur = subgen::settings().args;
    let prompt = "whisper-cli 에 덧붙일 인수를 한 줄로 적습니다. 예) -bs 5 -nf\n비우면 추가 인수를 쓰지 않습니다.";
    if let Some(text) = input_box(hwnd, "Whisper 추가 인수", prompt, &cur, false, false) {
        subgen::set_args(&text.replace('\n', " "));
        apply(|_| {});
    }
}

unsafe fn run_open_mpv_log(_hwnd: HWND) {
    let p = exe_dir().join("MD_Player_mpv.log");
    if p.exists() {
        let arg = format!("/select,\"{}\"", p.display());
        let _ = ShellExecuteW(HWND::default(), w!("open"), w!("explorer.exe"), &HSTRING::from(arg), PCWSTR::null(), SW_SHOWNORMAL);
    } else {
        let d = exe_dir().display().to_string();
        let _ = ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(d), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

unsafe fn run_open_scripts_dir(_hwnd: HWND) {
    let d = exe_dir().join("scripts");
    let _ = std::fs::create_dir_all(&d);
    let _ = ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(d.display().to_string()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
}

// --- 단축키, 정보, 설정 내보내기/가져오기/전체 초기화
pub(crate) fn key_text(vk: u16, ctrl: bool) -> String {
    if vk & KEY_ALT != 0 {
        let name = format!("Alt+{}", key_text(vk & !KEY_ALT, false));
        return if ctrl { format!("Ctrl+{name}") } else { name };
    }
    if vk == 0 {
        return String::from("없음");
    }
    let name: String = match vk {
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x20 => "Space".to_string(),
        0x21 => "PageUp".to_string(),
        0x22 => "PageDown".to_string(),
        0x23 => "End".to_string(),
        0x24 => "Home".to_string(),
        0x25 => "←".to_string(),
        0x26 => "↑".to_string(),
        0x27 => "→".to_string(),
        0x28 => "↓".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xBA => ";".to_string(),
        0xBB => "=".to_string(),
        0xBC => ",".to_string(),
        0xBD => "-".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        0xDB => "[".to_string(),
        0xDC => "\\".to_string(),
        0xDD => "]".to_string(),
        0xDE => "'".to_string(),
        _ => format!("키 0x{:02X}", vk),
    };
    if ctrl {
        format!("Ctrl+{name}")
    } else {
        name
    }
}

fn act_label(act: usize) -> &'static str {
    for r in KEYS {
        match r {
            Row::Key { label, act: a, .. } if *a == act => return *label,
            Row::Size { label, idx } if A_SIZE1 + *idx == act => return *label,
            _ => {}
        }
    }
    ""
}

fn is_modifier_vk(vk: u32) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// 단축키를 지정한다
unsafe fn assign_key(hwnd: HWND, act: usize, vk: u16, ctrl: bool) {
    let mut displaced: Option<usize> = None;
    if vk != 0 {
        for (i, k) in cfg().keys.iter().enumerate() {
            if i != act && k.0 == vk && k.1 == ctrl {
                displaced = Some(i);
            }
        }
    }
    apply(|c| {
        if let Some(o) = displaced {
            c.keys[o] = (0, false);
        }
        c.keys[act] = (vk, ctrl);
    });
    if let Some(o) = displaced {
        let msg = format!("'{}' 에 지정한 키는 '{}' 에도 지정되어 있었습니다.\n'{}' 의 단축키는 해제했습니다.", act_label(act), act_label(o), act_label(o));
        notify(hwnd, "단축키", &msg);
    }
}

unsafe fn run_reset_keys(hwnd: HWND) {
    let r = confirm(hwnd, "단축키 · 마우스", "모든 단축키와 화면 크기, 마우스 동작을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        c.keys = key_defaults();
        c.sizes = SIZE_DEFAULTS;
        for i in [Q_CLICK, Q_DBLCLICK, Q_WHEEL] {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    for i in [Q_CLICK, Q_DBLCLICK, Q_WHEEL] {
        q_apply_range(i, i + 1, true);
    }
    notify(hwnd, "단축키 · 마우스", "기본값으로 되돌렸습니다.");
}

fn info_esc() -> String {
    String::from("Esc")
}
fn info_version() -> String {
    format!("MD 플레이어 {}", release::VERSION)
}
thread_local! {
    // 재생 엔진 버전: (mpv, ffmpeg)
    static VERS: RefCell<(String, String)> = RefCell::new((String::new(), String::new()));
}

/// 엔진이 막 만들어져 아직 영상을 열기 전에 한 번 호출한다(main.rs 시작 부분)
pub fn cache_versions() {
    let a = with_mpv_r(|m| m.get_property::<String>("mpv-version").unwrap_or_default()).unwrap_or_default();
    let b = with_mpv_r(|m| m.get_property::<String>("ffmpeg-version").unwrap_or_default()).unwrap_or_default();
    VERS.with(|v| *v.borrow_mut() = (a, b));
}

fn info_engine() -> String {
    let v = VERS.with(|v| v.borrow().0.clone());
    if v.is_empty() { String::from("(알 수 없음)") } else { v }
}
fn info_ffmpeg() -> String {
    let v = VERS.with(|v| v.borrow().1.clone());
    if v.is_empty() { String::from("(알 수 없음)") } else { v }
}
fn info_exe() -> String {
    exe_dir().display().to_string()
}
fn info_ini() -> String {
    exe_dir().join("MD_Player.ini").display().to_string()
}

unsafe fn run_open_licenses(_hwnd: HWND) {
    release::open_licenses_folder();
}

/// 예약 후 종료 여부를 묻는다
unsafe fn ask_restart(hwnd: HWND, what: &str) {
    let msg = format!("{what}\n\n프로그램을 다시 시작할 때 적용됩니다.\n지금 MD 플레이어를 종료할까요? (종료 후 다시 실행해 주세요)");
    let r = confirm(hwnd, "설정 관리", &msg, "종료", "나중에");
    if r {
        let main = ui_get().main;
        if !main.0.is_null() {
            let _ = PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn run_export(hwnd: HWND) {
    apply(|_| {}); // 지금 값을 ini에 먼저 저장
    let mut buf = vec![0u16; 1024];
    let name: Vec<u16> = "MD_Player_settings.ini".encode_utf16().collect();
    buf[..name.len()].copy_from_slice(&name);
    let filter: Vec<u16> = "설정 파일 (*.ini)\0*.ini\0모든 파일\0*.*\0\0".encode_utf16().collect();
    let ext: Vec<u16> = "ini\0".encode_utf16().collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrDefExt: PCWSTR(ext.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if !GetSaveFileNameW(&mut ofn).as_bool() {
        return;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let dest = String::from_utf16_lossy(&buf[..end]);
    let text: String = std::fs::read_to_string(exe_dir().join("MD_Player.ini"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with("resume_item=") && !l.starts_with("list_item=") && !l.starts_with("tab_name=") && !l.starts_with("tab_view=") && !l.starts_with("url_item="))
        .map(|l| format!("{l}\n"))
        .collect();
    match std::fs::write(&dest, text) {
        Ok(_) => {
            notify(hwnd, "설정 내보내기", &format!("설정을 저장했습니다.\n{dest}"));
        }
        Err(e) => {
            notify(hwnd, "설정 내보내기", &format!("저장하지 못했습니다.\n{e}"));
        }
    }
}

unsafe fn run_import(hwnd: HWND) {
    let mut buf = vec![0u16; 1024];
    let filter: Vec<u16> = "설정 파일 (*.ini)\0*.ini\0모든 파일\0*.*\0\0".encode_utf16().collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if !GetOpenFileNameW(&mut ofn).as_bool() {
        return;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..end]);
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            notify(hwnd, "설정 가져오기", &format!("파일을 읽지 못했습니다.\n{e}"));
            return;
        }
    };
    let text = String::from_utf8_lossy(&data);
    let known = text.lines().any(|l| match l.split_once('=') {
        Some((k, _)) => {
            let k = k.trim();
            k == "resume" || k == "volume" || k == "hwdec" || k.starts_with("p_") || k.starts_with("v_") || k.starts_with("k_")
        }
        None => false,
    });
    if !known {
        notify(hwnd, "설정 가져오기", "MD 플레이어 설정 파일이 아닌 것 같습니다.");
        return;
    }
    let r = confirm(hwnd, "설정 가져오기", "이 파일의 설정으로 바꿉니다.\n지금 설정은 MD_Player.ini.bak 으로 남겨 둡니다.\n\n계속할까요?", "가져오기", "취소");
    if !r {
        return;
    }
    if std::fs::write(exe_dir().join("MD_Player.ini.import"), &data).is_err() {
        notify(hwnd, "설정 가져오기", "가져오기를 예약하지 못했습니다. 프로그램 폴더에 쓸 수 있는지 확인해 주세요.");
        return;
    }
    ask_restart(hwnd, "설정 가져오기를 예약했습니다.");
}

unsafe fn run_reset_all(hwnd: HWND) {
    let r = confirm(hwnd, "모든 설정 기본값으로", "모든 설정을 처음 상태로 되돌릴까요?\n(이어보기 기록은 지워지지 않습니다. 지금 설정은 MD_Player.ini.bak 으로 남겨 둡니다)", "초기화", "취소");
    if !r {
        return;
    }
    if std::fs::write(exe_dir().join("MD_Player.ini.import"), "# MD_Player default\n").is_err() {
        notify(hwnd, "모든 설정 기본값으로", "초기화를 예약하지 못했습니다. 프로그램 폴더에 쓸 수 있는지 확인해 주세요.");
        return;
    }
    ask_restart(hwnd, "모든 설정의 초기화를 예약했습니다.");
}

unsafe fn run_reset_adv(hwnd: HWND) {
    let r = confirm(hwnd, "고급", "고급 탭의 모든 설정을 기본값으로 되돌릴까요?\n(입력한 mpv 옵션과 Whisper 추가 인수도 지워집니다)", "되돌리기", "취소");
    if !r {
        return;
    }
    set_extra_opts("");
    subgen::set_args("");
    apply(|c| {
        for i in Q_START_END..Q_ESC {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    notify(hwnd, "고급", "기본값으로 되돌렸습니다.\n이미 적용된 옵션은 다음 실행부터 풀립니다.");
}

/// 저장 폴더를 정하고 mpv에 바로 적용한다
fn use_shot_dir(p: &str) {
    set_shot_dir(p);
    apply(|_| {});
    let d = shot_dir_path();
    mpv_cmd("set", &["screenshot-directory", d.as_str()]);
}

/// 폴더 고르기: 열기 창에서 저장할 폴더로 이동한 뒤 [열기]를 누르면 그 폴더를 돌려준다
unsafe fn pick_folder(owner: HWND) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let dummy: Vec<u16> = "여기에 저장".encode_utf16().collect();
    buf[..dummy.len()].copy_from_slice(&dummy);
    let filter: Vec<u16> = "폴더\0*.folder-select\0\0".encode_utf16().collect();
    let title: Vec<u16> = "저장할 폴더로 이동한 뒤 [열기]를 누르세요\0".encode_utf16().collect();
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
    if !ok {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
    p.parent().map(|d| d.to_string_lossy().into_owned()).filter(|d| !d.is_empty())
}

thread_local! {
    /// 팝업 메뉴를 버튼 위에서 다시 눌러 닫았을 때: (그때 마우스 아래의 항목, 닫은 시각)
    static MENU_DISMISS: Cell<Option<(Hit, std::time::Instant)>> = const { Cell::new(None) };
}

/// 설정창 안의 마우스 아래 항목
unsafe fn hit_under_cursor(hwnd: HWND) -> Hit {
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
    hit_test(hwnd, pt.x, pt.y)
}

/// 팝업 메뉴를 띄우고 고른 번호를 돌려준다(0 = 고르지 않음)
unsafe fn track_menu(hwnd: HWND, menu: HMENU, mut x: i32, mut y: i32) -> i32 {
    if let Hit::Row(i) = hit_under_cursor(hwnd) {
        let ui = ui_get();
        let d = GetDpiForWindow(hwnd).max(96);
        let (cw, _) = client_size(hwnd);
        let rows = rows_of(&ui);
        if let Some(r) = row_rects(rows, d, ui.scroll, cw).get(i) {
            let br = btn_rect(r, d);
            let mut o = POINT { x: br.left, y: br.bottom };
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut o);
            x = o.x;
            y = o.y;
        }
    }
    let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTBUTTON, x, y, 0, hwnd, None).0;
    if cmd == 0 && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 {
        let h = hit_under_cursor(hwnd);
        MENU_DISMISS.with(|c| c.set(if h == Hit::None { None } else { Some((h, std::time::Instant::now())) }));
    } else {
        MENU_DISMISS.with(|c| c.set(None));
    }
    cmd
}

/// 방금 같은 버튼을 눌러 메뉴를 닫은 직후의 클릭이면 true(이때는 메뉴를 열지 않는다)
unsafe fn menu_guard(hwnd: HWND) -> bool {
    let Some((h, t)) = MENU_DISMISS.with(|c| c.take()) else { return false };
    t.elapsed().as_millis() < 1500 && h == hit_under_cursor(hwnd)
}

/// "프로그램 폴더의 Screenshots" 를 골랐을 때의 폴더
fn prog_shot_dir() -> String {
    exe_dir().join("Screenshots").to_string_lossy().into_owned()
}

/// 지금 저장 폴더 설정: 0 = 사진\MD_Player(기본), 1 = 프로그램 폴더의 Screenshots, 2 = 직접 지정
pub(crate) fn shot_dir_choice() -> usize {
    let cur = shot_dir();
    if cur.is_empty() {
        0
    } else if cur.eq_ignore_ascii_case(&prog_shot_dir()) {
        1
    } else {
        2
    }
}

/// shot_dir_choice 번호로 저장 폴더를 바꾼다
pub(crate) unsafe fn set_shot_dir_choice(owner: HWND, kind: usize) -> bool {
    match kind {
        0 => use_shot_dir(""),
        1 => use_shot_dir(&prog_shot_dir()),
        _ => {
            let Some(d) = pick_folder(owner) else { return false };
            use_shot_dir(&d);
        }
    }
    repaint_open();
    true
}

/// 저장 폴더를 탐색기로 연다
pub(crate) unsafe fn open_shot_dir() {
    let d = shot_dir_path();
    let _ = ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(d), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
}

unsafe fn run_pick_shot_dir(hwnd: HWND) {
    if menu_guard(hwnd) {
        return;
    }
    let cur = shot_dir_choice();
    if let Ok(menu) = CreatePopupMenu() {
        let f = |on: bool| if on { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, f(cur == 0), 1, w!("사진\\MD_Player (기본)"));
        let _ = AppendMenuW(menu, f(cur == 1), 2, w!("프로그램 폴더의 Screenshots"));
        let _ = AppendMenuW(menu, f(cur == 2), 3, w!("폴더 직접 지정..."));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = track_menu(hwnd, menu, pt.x, pt.y);
        let _ = DestroyMenu(menu);
        if (1..=3).contains(&cmd) {
            set_shot_dir_choice(hwnd, cmd as usize - 1);
        }
    }
}

unsafe fn run_open_shot_dir(_hwnd: HWND) {
    open_shot_dir();
}

unsafe fn run_reset_shot(hwnd: HWND) {
    let r = confirm(hwnd, "스크린샷", "스크린샷 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        for i in Q_CTL_END..Q_SHOT_END {
            c.pic[i] = Q_DEFS[i].def;
        }
        c.snap_cols = 4;
        c.snap_rows = 4;
        c.snap_width = 1280;
        c.snap_png = false;
        c.snap_info = true;
        c.snap_time = true;
    });
    set_snap_font("");
    q_apply_range(Q_CTL_END, Q_SHOT_END, true);
    use_shot_dir("");
    notify(hwnd, "스크린샷", "기본값으로 되돌렸습니다.");
}

unsafe fn run_youtube_components(hwnd: HWND) {
    compwin::open_youtube(hwnd);
}

unsafe fn run_reset_youtube(hwnd: HWND) {
    let r = confirm(hwnd, "YouTube", "YouTube 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    s_q_yt_quality(Q_DEFS[Q_YT_QUALITY].def as usize);
    notify(hwnd, "YouTube", "기본값으로 되돌렸습니다.");
}

unsafe fn run_reset_net(hwnd: HWND) {
    let r = confirm(hwnd, "캐시 · 네트워크", "캐시 · 네트워크 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        for i in Q_SHOT_END..Q_NET_END {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    q_apply_range(Q_SHOT_END, Q_NET_END, true);
    notify(hwnd, "캐시 · 네트워크", "기본값으로 되돌렸습니다.");
}

fn g_thumbs() -> bool {
    cfg().thumbs
}
fn s_thumbs(v: bool) {
    apply(|c| c.thumbs = v);
}
/// 스냅샷 글꼴: 목록은 자막 글꼴과 같고, 저장 값은 글꼴 이름이다(첫 항목 = 기본 = 빈 값)
fn g_snap_font() -> usize {
    let name = snap_font();
    if name.is_empty() {
        return 0;
    }
    Q_DEFS[Q_SFONT].vals.iter().position(|n| *n == name).or_else(|| sub_font_list().iter().position(|n| *n == name)).unwrap_or(0)
}
fn s_snap_font(v: usize) {
    let name = match Q_DEFS[Q_SFONT].vals.get(v) {
        _ if v == 0 => "",
        Some(n) => n,
        None => sub_font_list().get(v).copied().unwrap_or(""),
    };
    set_snap_font(name);
    apply(|_| {});
}
fn g_snap_cols() -> i32 {
    cfg().snap_cols
}
fn s_snap_cols(v: i32) {
    apply(|c| c.snap_cols = v);
}
fn g_snap_rows() -> i32 {
    cfg().snap_rows
}
fn s_snap_rows(v: i32) {
    apply(|c| c.snap_rows = v);
}
fn g_snap_width() -> i32 {
    cfg().snap_width
}
fn s_snap_width(v: i32) {
    apply(|c| c.snap_width = v);
}
fn g_snap_info() -> bool {
    cfg().snap_info
}
fn s_snap_info(v: bool) {
    apply(|c| c.snap_info = v);
}
fn g_snap_time() -> bool {
    cfg().snap_time
}
fn s_snap_time(v: bool) {
    apply(|c| c.snap_time = v);
}
fn g_snap_fmt() -> usize {
    cfg().snap_png as usize
}
fn s_snap_fmt(v: usize) {
    apply(|c| c.snap_png = v == 1);
}

fn g_q_win_fix() -> bool {
    cfg().pic[Q_WIN_FIX] != 0
}
/// 고정을 켜고 끄면 영상 영역을 바로 다시 잡는다
fn s_q_win_fix(v: bool) {
    set_q(Q_WIN_FIX, v as i32);
    unsafe { apply_layout(true) };
    poke();
}
fn g_hide_idle() -> bool {
    cfg().hide_idle
}
fn s_hide_idle(v: bool) {
    apply(|c| c.hide_idle = v);
}
fn g_show_chapters() -> bool {
    cfg().show_chapters
}
fn s_show_chapters(v: bool) {
    apply(|c| c.show_chapters = v);
    st(|s| s.title_ver = s.title_ver.wrapping_add(1));
}

/// 컨트롤 바 크기를 바꾸면 바로 다시 배치한다
fn s_q_ctl_pct(v: i32) {
    set_q(Q_CTL_PCT, v);
    unsafe {
        apply_layout(true);
    }
    poke();
}

/// 열려 있는 설정창을 다시 그린다(메뉴에서 바꾼 값이 바로 보이게)
pub(crate) fn repaint_open() {
    let hwnd = ui_get().hwnd;
    unsafe {
        if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
}

/// 우클릭 "컨트롤 바" 메뉴에서 고른 크기(Q_CTL_PCT)·불투명도(Q_CTL_OPACITY)를 저장·적용한다
pub(crate) fn set_ctl_percent(q: usize, v: i32) {
    if q == Q_CTL_PCT {
        s_q_ctl_pct(v);
    } else {
        set_q(q, v);
    }
    repaint_open();
}

/// 타이틀 바·컨트롤 바 고정을 켜고 끄고, 바뀐 상태를 돌려준다
pub(crate) fn toggle_win_fix() -> bool {
    let on = !g_q_win_fix();
    s_q_win_fix(on);
    repaint_open();
    on
}

/// 빈 화면 자동 숨김을 켜고 끄고, 바뀐 상태를 돌려준다
pub(crate) fn toggle_hide_idle() -> bool {
    let on = !g_hide_idle();
    s_hide_idle(on);
    repaint_open();
    on
}

/// 시크바 미리보기(썸네일)를 켜고 끄고, 바뀐 상태를 돌려준다
pub(crate) fn toggle_thumbs() -> bool {
    let on = !g_thumbs();
    s_thumbs(on);
    repaint_open();
    on
}

/// 챕터 표시를 켜고 끄고, 바뀐 상태를 돌려준다
pub(crate) fn toggle_show_chapters() -> bool {
    let on = !g_show_chapters();
    s_show_chapters(on);
    repaint_open();
    on
}

// 컨트롤 바 디자인: 목록 순서는 저장값과 다르다
fn g_q_skin() -> usize {
    match cfg().pic[Q_SKIN] {
        1 => 0,
        2 => 1,
        _ => 2,
    }
}

/// 컨트롤 바 디자인을 바꾸면 위치를 다시 잡고 바로 다시 그린다
fn s_q_skin(v: usize) {
    set_q(Q_SKIN, match v {
        0 => 1,
        1 => 2,
        _ => 0,
    });
    unsafe { apply_layout(true) };
    poke();
}

/// 지금 컨트롤 바 디자인의 이름
pub(crate) fn skin_name() -> &'static str {
    SKIN_OPTS[g_q_skin()]
}

/// 컨트롤 바의 디자인 버튼: 누를 때마다 설정창의 "컨트롤 바 디자인" 항목을 차례로 바꾼다
pub(crate) fn toggle_skin() {
    s_q_skin((g_q_skin() + 1) % SKIN_OPTS.len());
    osd(&format!("컨트롤 바 디자인: {}", skin_name()));
}

/// 화면 밝기를 바꾸면 플레이어와 이 설정창의 색을 바로 바꾼다
fn s_q_theme(v: usize) {
    set_q(Q_THEME, v as i32);
    refresh_theme();
}

fn refresh_theme() {
    let d = app_dark();
    st(|s| s.dark = d);
    ui_set(|u| u.dark = d);
    let h = ui_get().hwnd;
    unsafe {
        if !h.0.is_null() {
            apply_dark_title(h, d);
            let _ = InvalidateRect(h, None, false);
        }
    }
    poke();
}

unsafe fn run_reset_ctl(hwnd: HWND) {
    let r = confirm(hwnd, "컨트롤 바", "컨트롤 바 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        // 화면 밝기·화면 보호기 방지는 일반 탭 항목이라 여기서 되돌리지 않는다
        for i in (Q_SUB_END..Q_CTL_END).filter(|&i| !matches!(i, Q_THEME | Q_SAVER | Q_CLICK | Q_DBLCLICK | Q_WHEEL)) {
            c.pic[i] = Q_DEFS[i].def;
        }
        c.pic[Q_WIN_FIX] = Q_DEFS[Q_WIN_FIX].def;
        c.thumbs = true;
        c.show_chapters = false;
        c.hide_idle = true;
    });
    q_apply_range(Q_SUB_END, Q_CTL_END, true);
    st(|s| s.title_ver = s.title_ver.wrapping_add(1));
    apply_layout(true);
    refresh_theme();
    notify(hwnd, "컨트롤 바", "기본값으로 되돌렸습니다.");
}

// Whisper 자막 생성 설정은 subgen 이 들고 있으므로, 바꾼 뒤 ini에 저장만 한다
fn g_w_mode() -> usize {
    subgen::settings().mode as usize
}
fn s_w_mode(v: usize) {
    let was_off = !subgen::enabled();
    subgen::set_mode(v as u8);
    apply(|_| {});
    let missing = !subgen::missing().is_empty();
    if subgen::enabled() && (was_off || missing) {
        unsafe {
            let _ = PostMessageW(ui_get().hwnd, WM_OPEN_COMPONENTS, WPARAM(0), LPARAM(0));
        }
    }
}
fn g_w_recog() -> usize {
    usize::from(!subgen::settings().t2)
}
fn s_w_recog(v: usize) {
    subgen::set_recog(v == 0);
    apply(|_| {});
    if !subgen::missing().is_empty() {
        let hwnd = ui_get().hwnd;
        unsafe {
            if !hwnd.0.is_null() && IsWindow(hwnd).as_bool() {
                let _ = PostMessageW(hwnd, WM_OPEN_COMPONENTS, WPARAM(0), LPARAM(0));
            } else {
                compwin::open(crate::get().main);
            }
        }
    }
}
// 선택 상자의 번호는 지금 엔진의 목록(subgen::lang_list) 안에서의 순서다
fn g_w_lang() -> usize {
    let cur = subgen::lang_index();
    subgen::lang_list().iter().position(|&i| i == cur).unwrap_or(0)
}
fn s_w_lang(v: usize) {
    if let Some(&i) = subgen::lang_list().get(v) {
        subgen::set_lang(i);
    }
    apply(|_| {});
}
fn g_w_live() -> bool {
    subgen::settings().live
}
fn s_w_live(v: bool) {
    subgen::set_live(v);
    apply(|_| {});
}
fn g_t_auto() -> bool {
    translate::auto()
}
fn s_t_auto(v: bool) {
    translate::set_auto(v);
    apply(|_| {});
}
fn g_t_par() -> usize {
    translate::parallel_index()
}
fn s_t_par(v: usize) {
    translate::set_parallel_index(v);
    apply(|_| {});
}
fn g_t_dev() -> usize {
    translate::device() as usize
}
fn s_t_dev(v: usize) {
    translate::set_device(v as u8);
    apply(|_| {});
}
fn g_w_vad() -> bool {
    subgen::settings().vad
}
fn s_w_vad(v: bool) {
    subgen::set_vad(v);
    apply(|_| {});
}

/// 인식 모델 목록을 메뉴로 보여주고 고른 모델을 저장한다
unsafe fn run_pick_whisper_model(hwnd: HWND) {
    if menu_guard(hwnd) {
        return;
    }
    if subgen::settings().t2 {
        pick_t2_model(hwnd);
        return;
    }
    let models = subgen::list_models();
    if models.is_empty() {
        notify(hwnd, "자막 자동 생성", "사용할 수 있는 모델이 없습니다.\n\"구성 요소 관리\"에서 모델을 내려받아 주세요.");
        return;
    }
    let cur = subgen::selected_file().unwrap_or_default();
    let explicit = !subgen::settings().model.is_empty();
    if let Ok(menu) = CreatePopupMenu() {
        let _ = AppendMenuW(menu, if explicit { MF_STRING } else { MF_STRING | MF_CHECKED }, 1, w!("자동 선택 (큰 모델 우선)"));
        for (k, m) in models.iter().enumerate().take(200) {
            let fl = if explicit && m.file.eq_ignore_ascii_case(&cur) { MF_STRING | MF_CHECKED } else { MF_STRING };
            let label = format!("{} ({} MB)", m.file.replace('&', "&&"), m.mb);
            let _ = AppendMenuW(menu, fl, k + 2, &HSTRING::from(label.as_str()));
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = track_menu(hwnd, menu, pt.x, pt.y);
        let _ = DestroyMenu(menu);
        if cmd == 1 {
            subgen::set_model_auto();
            apply(|_| {});
        } else if cmd > 1 {
            if let Some(m) = models.get((cmd - 2) as usize) {
                subgen::set_model(&m.file);
                apply(|_| {});
            }
        }
    }
}

/// Transcribe 를 골랐을 때의 "인식 모델": 받아 둔 Transcribe 모델 가운데에서 고른다
unsafe fn pick_t2_model(hwnd: HWND) {
    let models: Vec<&'static crate::comp::Item> = crate::comp::ITEMS.iter().filter(|x| x.kind == crate::comp::Kind::T2Model && crate::comp::installed(x)).collect();
    if models.is_empty() {
        notify(hwnd, "자막 자동 생성", "사용할 수 있는 모델이 없습니다.\n\"구성 요소 관리\"에서 모델을 내려받아 주세요.");
        return;
    }
    let cur = subgen::t2_selected(crate::comp::Kind::T2Model).map(|x| x.key);
    let explicit = models.iter().any(|m| m.key == subgen::settings().t2_model);
    let Ok(menu) = CreatePopupMenu() else { return };
    let _ = AppendMenuW(menu, if explicit { MF_STRING } else { MF_STRING | MF_CHECKED }, 1, w!("자동 선택 (큰 모델 우선)"));
    for (k, m) in models.iter().enumerate() {
        let fl = if explicit && cur == Some(m.key) { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, fl, k + 2, &HSTRING::from(m.name));
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let cmd = track_menu(hwnd, menu, pt.x, pt.y);
    let _ = DestroyMenu(menu);
    if cmd == 1 {
        subgen::set_t2_model_auto();
        apply(|_| {});
    } else if cmd > 1 {
        if let Some(m) = models.get((cmd - 2) as usize) {
            subgen::set_t2(m);
            apply(|_| {});
        }
    }
}

/// 실행 파일을 고르는 열기 창
unsafe fn pick_exe(owner: HWND, title_filter: &str) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let filter: Vec<u16> = title_filter.encode_utf16().collect();
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY,
        ..Default::default()
    };
    st(|s| s.modal = true);
    let ok = GetOpenFileNameW(&mut ofn).as_bool();
    st(|s| s.modal = false);
    if !ok {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// 프로그램 위치 지정 메뉴: 직접 고르기 / 자동 찾기로 되돌리기
unsafe fn pick_tool(hwnd: HWND, ffmpeg: bool) {
    if menu_guard(hwnd) {
        return;
    }
    let t2 = !ffmpeg && subgen::settings().t2;
    let cur = if ffmpeg { subgen::settings().ffmpeg } else if t2 { subgen::settings().t2_path } else { subgen::settings().whisper };
    let set = |path: &str| if t2 { subgen::set_t2_path(path) } else { subgen::set_tool_path(ffmpeg, path) };
    if let Ok(menu) = CreatePopupMenu() {
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("파일 직접 고르기..."));
        let fl = if cur.is_empty() { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, fl, 2, w!("자동으로 찾기 (기본)"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let cmd = track_menu(hwnd, menu, pt.x, pt.y);
        let _ = DestroyMenu(menu);
        if cmd == 1 {
            let filter = if ffmpeg { "ffmpeg.exe\0ffmpeg.exe\0모든 파일\0*.*\0\0" } else if t2 { "crispasr.exe\0crispasr.exe\0모든 파일\0*.*\0\0" } else { "whisper-cli.exe\0whisper-cli.exe\0모든 파일\0*.*\0\0" };
            if let Some(p) = pick_exe(hwnd, filter) {
                set(&p);
                apply(|_| {});
            }
        } else if cmd == 2 {
            set("");
            apply(|_| {});
        }
    }
}
unsafe fn run_pick_ffmpeg(hwnd: HWND) {
    pick_tool(hwnd, true);
}
unsafe fn run_pick_whisper(hwnd: HWND) {
    pick_tool(hwnd, false);
}
unsafe fn run_components(hwnd: HWND) {
    compwin::open(hwnd);
}
unsafe fn run_whisper_report(_hwnd: HWND) {
    subgen::tools_report();
}
unsafe fn run_whisper_models_dir(_hwnd: HWND) {
    if subgen::settings().t2 {
        let dir = crate::comp::t2_root().join("models");
        let _ = std::fs::create_dir_all(&dir);
        let _ = windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(dir.to_string_lossy().as_ref()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    } else {
        subgen::open_models_folder();
    }
}

unsafe fn run_reset_sub(hwnd: HWND) {
    let r = confirm(hwnd, "자막", "자막 탭의 모든 설정을 기본값으로 되돌릴까요?\n(Whisper 추가 인수는 그대로 둡니다)", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        for i in (Q_AUDIO_END..Q_SUB_END).chain([Q_SBLEND, Q_SINSIDE]) {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    set_sub_font("");
    subgen::reset_settings();
    translate::reset_settings();
    set_play(|p| {
        let d = Play::default_play();
        p.slang = d.slang;
        p.slang2 = d.slang2;
        p.slang3 = d.slang3;
        p.sub_auto = d.sub_auto;
    });
    apply_play_opts();
    q_apply_range(Q_AUDIO_END, Q_SUB_END, true);
    q_apply_range(Q_SBLEND, Q_SINSIDE + 1, true);
    notify(hwnd, "자막", "기본값으로 되돌렸습니다.");
}

/// 최대 볼륨을 바꾸면 지금 볼륨이 새 한계를 넘지 않게 다시 맞춘다
fn s_q_vmax(v: usize) {
    set_q(Q_VOLMAX, v as i32);
    set_volume(get().vol);
}

unsafe fn run_reset_audio(hwnd: HWND) {
    let r = confirm(hwnd, "오디오", "오디오 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        for i in Q_PIC_END..Q_AUDIO_END {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    set_audio_dev("");
    set_play(|p| {
        let d = Play::default_play();
        p.alang = d.alang;
        p.alang2 = d.alang2;
        p.alang3 = d.alang3;
        p.audio_auto = d.audio_auto;
    });
    apply_play_opts();
    q_apply_range(Q_PIC_END, Q_AUDIO_END, true);
    mpv_cmd("set", &["audio-device", "auto"]);
    set_volume(get().vol);
    notify(hwnd, "오디오", "기본값으로 되돌렸습니다.");
}

fn g_tonemap() -> usize {
    cfg().tonemap as usize
}
fn s_tonemap(v: usize) {
    let i = v.min(TONEMAPS.len() - 1);
    apply(|c| c.tonemap = i as u8);
    mpv_cmd("set", &["tone-mapping", TONEMAPS[i].1]);
}

unsafe fn run_reset_pic(hwnd: HWND) {
    let r = confirm(hwnd, "화질 · 색", "화질 · 색 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        // 화면 배치(Q_ASPECT..=Q_VFLIP)는 영상 탭 항목이라 여기서 되돌리지 않는다
        for i in (0..Q_ASPECT).chain(Q_VFLIP + 1..Q_PIC_END) {
            c.pic[i] = Q_DEFS[i].def;
        }
        c.tonemap = 0;
    });
    q_apply_range(0, Q_ASPECT, true);
    q_apply_range(Q_VFLIP + 1, Q_PIC_END, true);
    mpv_cmd("set", &["tone-mapping", TONEMAPS[0].1]);
    notify(hwnd, "화질 · 색", "기본값으로 되돌렸습니다.");
}

unsafe fn run_reset_video(hwnd: HWND) {
    let r = confirm(hwnd, "영상", "영상 탭의 모든 설정을 기본값으로 되돌릴까요?", "되돌리기", "취소");
    if !r {
        return;
    }
    apply(|c| {
        c.video = Video::default_video();
        c.hwdec = true;
        for i in Q_ASPECT..=Q_VFLIP {
            c.pic[i] = Q_DEFS[i].def;
        }
    });
    q_apply_range(Q_ASPECT, Q_VFLIP + 1, true);
    apply_hwdec();
    apply_video_opts();
    notify(hwnd, "영상", "기본값으로 되돌렸습니다.\n렌더러 항목은 다음 실행부터 적용됩니다.");
}

unsafe fn run_open_ini(_hwnd: HWND) {
    let p = exe_dir().join("MD_Player.ini");
    if p.exists() {
        let arg = format!("/select,\"{}\"", p.display());
        let _ = ShellExecuteW(HWND::default(), w!("open"), w!("explorer.exe"), &HSTRING::from(arg), PCWSTR::null(), SW_SHOWNORMAL);
    } else {
        let d = exe_dir().display().to_string();
        let _ = ShellExecuteW(HWND::default(), w!("open"), &HSTRING::from(d), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

// --- 창 상태
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    None,
    Tab(usize),
    Sub(usize),
    Row(usize),
    Minus(usize),
    Drop(usize),
    Plus(usize),
    Field(usize),
    Thumb,
    TrackUp,
    TrackDown,
    ComboItem(usize),
}

#[derive(Clone, Copy)]
struct Ui {
    hwnd: HWND,
    main: HWND,
    tab: usize,
    sub: [usize; SUB_GROUP_N], // 탭별 하위 탭(다른 탭에 갔다 와도 유지)
    scroll: i32,
    hover: Hit,
    down: Hit,
    tracking: bool,
    dark: bool,
    cap: Option<usize>, // 단축키를 입력받는 중인 동작
    drag: Option<(i32, i32)>, // 스크롤 막대를 끄는 중: (누른 곳의 y, 그때의 스크롤 값)
    combo: Option<usize>, // 목록이 펼쳐진 선택 상자의 줄 번호
    combo_hot: i32, // 펼친 목록에서 강조된 항목(마우스를 올리거나 키로 옮긴 항목, 없으면 -1)
    combo_scroll: i32, // 펼친 목록에서 맨 위에 보이는 항목
    popup: HWND, // 펼친 목록을 보여 주는 팝업 창(없으면 null)
    combo_drag: Option<i32>, // 목록 스크롤 손잡이를 끄는 중: 손잡이 위끝에서 잡은 곳까지의 거리
    combo_tip: HWND, // 잘린 이름 전체를 보여 주는 툴팁 창(없으면 null)
    edit_row: Option<usize>, // 값을 직접 입력하는 중인 숫자 항목의 줄 번호
    edit: HWND, // 그 입력 박스(EDIT 창, 없으면 null)
}

impl Ui {
    fn new() -> Ui {
        Ui { hwnd: HWND::default(), main: HWND::default(), tab: 0, sub: [0; SUB_GROUP_N], scroll: 0, hover: Hit::None, down: Hit::None, tracking: false, dark: true, cap: None, drag: None, combo: None, combo_hot: -1, combo_scroll: 0, popup: HWND::default(), combo_drag: None, combo_tip: HWND::default(), edit_row: None, edit: HWND::default() }
    }
}

thread_local! {
    static UI: Cell<Ui> = Cell::new(Ui::new());
}

fn ui_get() -> Ui {
    UI.with(|u| u.get())
}

fn ui_set(f: impl FnOnce(&mut Ui)) {
    UI.with(|u| {
        let mut v = u.get();
        f(&mut v);
        u.set(v);
    });
}

// --- 색 — 색(반투명 색을 바탕 위에 미리 섞은 값)
struct Pal {
    bg: COLORREF,
    nav: COLORREF,
    card: COLORREF,
    card_hot: COLORREF,
    line: COLORREF,
    div: COLORREF,
    text: COLORREF,
    sub: COLORREF,
    accent: COLORREF,
    on_accent: COLORREF,
    off: COLORREF,
    btn: COLORREF,
    btn_hot: COLORREF,
    btn_down: COLORREF,
    btn_line: COLORREF,
    sel: COLORREF,
    hot: COLORREF,
    field: COLORREF,
    dis: COLORREF,
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            bg: rgb(32, 32, 32),
            nav: rgb(43, 43, 43),
            card: rgb(42, 42, 42),
            card_hot: rgb(48, 48, 48),
            line: rgb(59, 59, 59),
            div: rgb(55, 55, 55),
            text: rgb(255, 255, 255),
            sub: rgb(174, 174, 174),
            accent: rgb(96, 205, 255),
            on_accent: rgb(26, 26, 26),
            off: rgb(174, 174, 174),
            btn: rgb(55, 55, 55),
            btn_hot: rgb(61, 61, 61),
            btn_down: rgb(51, 51, 51),
            btn_line: rgb(63, 63, 63),
            sel: rgb(62, 62, 62),
            hot: rgb(54, 54, 54),
            field: rgb(55, 55, 55),
            dis: rgb(115, 115, 115),
        }
    } else {
        Pal {
            bg: rgb(243, 243, 243),
            nav: rgb(231, 231, 231),
            card: rgb(251, 251, 251),
            card_hot: rgb(254, 254, 254),
            line: rgb(231, 231, 231),
            div: rgb(214, 214, 214),
            text: rgb(26, 26, 26),
            sub: rgb(100, 100, 100),
            accent: rgb(0, 95, 184),
            on_accent: rgb(255, 255, 255),
            off: rgb(100, 100, 100),
            btn: rgb(251, 251, 251),
            btn_hot: rgb(246, 246, 246),
            btn_down: rgb(240, 240, 240),
            btn_line: rgb(221, 221, 221),
            sel: rgb(217, 217, 217),
            hot: rgb(222, 222, 222),
            field: rgb(255, 255, 255),
            dis: rgb(176, 176, 176),
        }
    }
}

// --- 배치
const WHISPER_ROWS: &[&str] = &["무음 구간 감지 (VAD)"];
const GEN_ROWS: &[&str] = &["인식 엔진", "실시간 자막 표시", "구성 요소 관리", "인식 모델", "인식 언어", "무음 구간 감지 (VAD)", "ffmpeg.exe 위치", "whisper-cli.exe 위치", "필요한 파일 확인", "모델 폴더 열기", "Whisper 추가 인수"];

fn row_enabled(r: &Row) -> bool {
    match r {
        // PE 에서는 탐색기 메뉴 스위치를 쓰지 않는다("PE 명령줄" 탭의 /regmenu 로 등록)
        Row::Toggle { label, .. } if label.contains("우클릭 메뉴에") && explorer::is_winpe() => false,
        Row::Number { enabled: Some(f), .. } => f(),
        Row::Toggle { label: "좌우 반전" | "상하 반전", .. } => !cfg().hwdec,
        Row::Toggle { label: "재생 목록 창 자동 숨김", .. } => cfg().pic[Q_LIST_POS] != 1,
        Row::Toggle { label: "빈 화면에서도 자동 숨김" | "일시정지 중에는 항상 표시", .. } => cfg().pic[Q_WIN_FIX] == 0,
        Row::Choice { label: "선호 오디오 언어 2순위", .. } => cfg().play.alang != 0,
        Row::Choice { label: "선호 오디오 언어 3순위", .. } => cfg().play.alang != 0 && cfg().play.alang2 != 0,
        Row::Choice { label: "선호 자막 언어 2순위", .. } => cfg().play.slang != 0,
        Row::Choice { label: "선호 자막 언어 3순위", .. } => cfg().play.slang != 0 && cfg().play.slang2 != 0,
        Row::Toggle { label, .. } | Row::Button { label, .. } | Row::Choice { label, .. } => {
            (!GEN_ROWS.contains(label) || subgen::enabled()) && !(subgen::settings().t2 && WHISPER_ROWS.contains(label))
        }
        Row::Key { act, .. } => !(*act == A_GEN_START || *act == A_GEN_CANCEL) || subgen::enabled(),
        _ => true,
    }
}

/// PE 에서 우클릭 메뉴 스위치에 대신 보여 주는 안내글
const PE_MENU_DESC: &str = "PE에서는 바꿀 수 없습니다. \"PE 명령줄\" 탭의 명령줄로 등록하세요.";

/// 카드의 안내글과, 그 안내글이 쓸 수 있는 폭(96 DPI 기준)
fn desc_area(r: &Row) -> Option<(&'static str, i32)> {
    let c = rect(0, 0, CLIENT_W - NAV_W - PAD * 2, ROW_H);
    let (desc, right) = match r {
        Row::Toggle { label, desc, .. } => {
            let desc = if label.contains("우클릭 메뉴에") && explorer::is_winpe() { PE_MENU_DESC } else { *desc };
            (desc, switch_rect(&c, 96).left - 10 - 36 - 8)
        }
        Row::Number { desc, .. } => (*desc, num_rects(&c, 96).0.left - 12),
        Row::Choice { desc, .. } => (*desc, combo_rect(&c, 96).left - 12),
        Row::Key { desc, .. } => (*desc, key_rect(&c, 96).left - 12),
        Row::Button { desc, .. } => (*desc, btn_rect(&c, 96).left - 12),
        Row::Info { desc, .. } => (*desc, 230 - 8),
        _ => return None,
    };
    Some((desc, right - 16))
}

/// 안내글을 띄어쓰기에서만 줄 바꿈한다(글 안의 \n 은 그대로 지킨다)
fn wrap_desc(desc: &'static str, width: i32) -> (String, i32, i32) {
    type Cache = std::collections::HashMap<(usize, usize, i32), (String, i32, i32)>;
    thread_local! {
        static CACHE: std::cell::RefCell<Cache> = Default::default();
    }
    let key = (desc.as_ptr() as usize, desc.len(), width);
    if let Some(v) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return v;
    }
    let v = wrap_text(desc, width);
    CACHE.with(|c| c.borrow_mut().insert(key, v.clone()));
    v
}

/// wrap_desc 와 같지만 내용이 바뀌는 글에 쓴다(잰 값을 기억하지 않는다)
fn wrap_text(desc: &str, width: i32) -> (String, i32, i32) {
    unsafe {
        let dc = CreateCompatibleDC(HDC::default());
        let font = mkfont(11, 400); // 설명 글꼴(96 DPI)
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut tm = TEXTMETRICW::default();
        let _ = GetTextMetricsW(dc, &mut tm);
        let line_h = tm.tmHeight.max(1);
        let max_w = width * 96 / 100;
        let fits = |t: &str| match dwtext::text_height(dc, font, t, max_w) {
            Some(h) => h <= line_h,
            None => {
                let w16: Vec<u16> = t.encode_utf16().collect();
                let mut sz = windows::Win32::Foundation::SIZE::default();
                let _ = windows::Win32::Graphics::Gdi::GetTextExtentPoint32W(dc, &w16, &mut sz);
                sz.cx <= max_w
            }
        };
        let mut lines: Vec<String> = Vec::new();
        for para in desc.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                if line.is_empty() {
                    line = word.to_string();
                    continue;
                }
                let next = format!("{line} {word}");
                // 가운뎃점은 줄 첫머리에 오지 않게 앞 단어 뒤에 둔다
                if word == "·" || fits(&next) {
                    line = next;
                } else {
                    lines.push(std::mem::replace(&mut line, word.to_string()));
                }
            }
            lines.push(line);
        }
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteDC(dc);
        (lines.join("\n"), lines.len() as i32, line_h)
    }
}

/// 카드에 그릴 안내글(줄 바꿈한 것)
fn desc_text(r: &Row) -> String {
    desc_area(r).map(|(desc, w)| wrap_desc(desc, w).0).unwrap_or_default()
}

/// 안내글 그리기 방식: 한 줄이면 그대로, 여러 줄이면 줄을 나눠 그린다
fn desc_flags(text: &str) -> DRAW_TEXT_FORMAT {
    let base = DT_LEFT | DT_TOP | DT_END_ELLIPSIS | DT_NOPREFIX;
    if text.contains('\n') {
        base | DT_WORDBREAK
    } else {
        base | DT_SINGLELINE
    }
}

fn row_h(r: &Row) -> i32 {
    match r {
        Row::Section(_) => SEC_H,
        _ => match desc_area(r).map(|(desc, w)| wrap_desc(desc, w)) {
            // 두 줄 이상이면 안내글이 다 들어가게 카드를 높인다(33: 안내글 위치, 6: 아래 여백)
            Some((_, n, line_h)) if n > 1 => ROW_H.max(33 + n * line_h + 8),
            _ => ROW_H,
        },
    }
}

fn nav_item(i: usize, d: u32) -> RECT {
    let t = sc(56, d) + i as i32 * sc(34, d);
    rect(sc(8, d), t, sc(NAV_W - 8, d), t + sc(32, d))
}

/// 각 항목의 위치(스크롤 반영, 클라이언트 좌표)
fn row_rects(rows: &[Row], d: u32, scroll: i32, cw: i32) -> Vec<RECT> {
    let x0 = sc(NAV_W + PAD, d);
    let x1 = cw - sc(PAD, d);
    let mut y = sc(head_h(rows), d) - scroll;
    let mut v = Vec::with_capacity(rows.len());
    for r in rows {
        let h = sc(row_h(r), d);
        v.push(rect(x0, y, x1, y + h));
        y += h + sc(GAP, d);
    }
    v
}

/// 버튼: 68 x 30, 카드 오른쪽 끝에서 16 안쪽
fn btn_rect(r: &RECT, d: u32) -> RECT {
    let (w, h) = (sc(68, d), sc(30, d));
    let top = r.top + ((r.bottom - r.top) - h) / 2;
    let right = r.right - sc(16, d);
    rect(right - w, top, right, top + h)
}

/// 숫자 옵션: [−] [값] [+]  (30x30 / 64x30 / 30x30, 사이 간격 4)
fn num_rects(r: &RECT, d: u32) -> (RECT, RECT, RECT) {
    let h = sc(30, d);
    let top = r.top + ((r.bottom - r.top) - h) / 2;
    let right = r.right - sc(16, d);
    let (bw, fw, gap) = (sc(30, d), sc(72, d), sc(4, d));
    let plus = rect(right - bw, top, right, top + h);
    let field = rect(plus.left - gap - fw, top, plus.left - gap, top + h);
    let minus = rect(field.left - gap - bw, top, field.left - gap, top + h);
    (minus, field, plus)
}

/// 단축키 버튼: 150 x 30
fn key_rect(r: &RECT, d: u32) -> RECT {
    let (w, h) = (sc(150, d), sc(30, d));
    let top = r.top + ((r.bottom - r.top) - h) / 2;
    let right = r.right - sc(16, d);
    rect(right - w, top, right, top + h)
}

/// 선택 상자: 170 x 30
fn combo_rect(r: &RECT, d: u32) -> RECT {
    let (w, h) = (sc(170, d), sc(30, d));
    let top = r.top + ((r.bottom - r.top) - h) / 2;
    let right = r.right - sc(16, d);
    rect(right - w, top, right, top + h)
}

/// 화면 크기 줄의 값 칸을 눌렀을 때 펼쳐지는 목록(입력도 그대로 가능)
static SIZE_COMBO_OPTS: &[&str] = &["최대화", "30%", "45%", "60%", "75%", "100%", "150%", "200%", "사용 안 함"];
const SIZE_COMBO_VALS: [i32; 9] = [SIZE_MAXIMIZE, 30, 45, 60, 75, 100, 150, 200, SIZE_OFF];

/// 화면 크기 줄의 [−] [값] [+]: 키 버튼 왼쪽에 놓는다(모양은 다른 숫자 옵션과 같다)
fn size_num_rects(r: &RECT, d: u32) -> (RECT, RECT, RECT) {
    let kb = key_rect(r, d);
    let shift = r.right - sc(16, d) - (kb.left - sc(12, d));
    let (mi, fi, pi) = num_rects(r, d);
    let mv = |a: RECT| rect(a.left - shift, a.top, a.right - shift, a.bottom);
    let extra = sc(SIZE_DROP_W, d);
    let (mi, fi, pi) = (mv(mi), mv(fi), mv(pi));
    (rect(mi.left - extra, mi.top, mi.right - extra, mi.bottom), rect(fi.left - extra, fi.top, fi.right, fi.bottom), pi)
}

/// 화면 크기 값 칸 안쪽 오른쪽의 ▼ 영역 폭(96 DPI 기준)
const SIZE_DROP_W: i32 = 22;

/// 값 칸에서 ▼ 를 뺀 숫자/단위 영역
fn size_field_inner(fi: &RECT, d: u32) -> RECT {
    rect(fi.left, fi.top, fi.right - sc(SIZE_DROP_W, d), fi.bottom)
}

/// 값 칸 오른쪽의 ▼ 클릭 영역
fn size_drop_rect(fi: &RECT, d: u32) -> RECT {
    rect(fi.right - sc(SIZE_DROP_W, d), fi.top, fi.right, fi.bottom)
}

/// 스위치: 40 x 20, 카드 오른쪽 끝에서 16 안쪽
fn switch_rect(r: &RECT, d: u32) -> RECT {
    let (w, h) = (sc(40, d), sc(20, d));
    let top = r.top + ((r.bottom - r.top) - h) / 2;
    let right = r.right - sc(16, d);
    rect(right - w, top, right, top + h)
}

fn max_scroll(rows: &[Row], d: u32, ch: i32) -> i32 {
    let total: i32 = rows.iter().map(|r| sc(row_h(r) + GAP, d)).sum::<i32>() + sc(PAD, d);
    (total - (ch - sc(head_h(rows), d))).max(0)
}

/// 스크롤 막대(끌 수 있는 부분)의 위치
fn thumb_geom(rows: &[Row], d: u32, ch: i32, scroll: i32) -> Option<(i32, i32, i32, i32, i32)> {
    let maxs = max_scroll(rows, d, ch);
    if maxs <= 0 {
        return None;
    }
    let view_top = sc(head_h(rows), d);
    let view_h = ch - view_top;
    let total = view_h + maxs;
    let th = (view_h as i64 * view_h as i64 / total as i64).max(sc(24, d) as i64) as i32;
    let ty = view_top + ((view_h - th) as i64 * scroll as i64 / maxs as i64) as i32;
    Some((ty, th, maxs, view_top, view_h))
}


// --- 선택 상자 펼친 목록의 위치 (화면 좌표: 설정창 밖으로 나갈 수 있다)
fn combo_item_h(count: usize) -> i32 {
    if count > COMBO_LONG || COMBO_COMPACT.load(std::sync::atomic::Ordering::Relaxed) {
        COMBO_ITEM_H_LONG
    } else {
        COMBO_ITEM_H
    }
}

/// 스크롤 손잡이의 (팝업 안쪽 맨 위에서의 y, 길이, 움직일 수 있는 구간의 시작 y, 구간 길이)
fn combo_thumb(ph: i32, count: usize, vis: usize, scroll: usize, d: u32) -> (i32, i32, i32, i32) {
    let top = sc(4, d);
    let track = ph - top * 2;
    let len = ((track as i64 * vis as i64 / count.max(1) as i64) as i32).max(sc(28, d)).min(track);
    let span = count.saturating_sub(vis).max(1) as i64;
    let y = top + ((track - len) as i64 * scroll as i64 / span) as i32;
    (y, len, top, track)
}

fn combo_visible(count: usize, d: u32, avail: i32) -> usize {
    let room = avail - sc(COMBO_EDGE * 2, d) - sc(COMBO_PAD * 2, d);
    let fit = (room / sc(combo_item_h(count), d).max(1)).max(1) as usize;
    count.min(COMBO_MAX_VIS).min(fit)
}

/// 펼친 목록 사각형: 상자와 같은 폭, 아래로 펼치고 공간이 모자라면 위로
fn combo_popup_rect(cb: &RECT, vis: usize, item_h: i32, d: u32, lo: i32, hi: i32) -> RECT {
    let h = sc(item_h, d) * vis as i32 + sc(COMBO_PAD, d) * 2;
    let gap = sc(COMBO_GAP, d);
    let edge = sc(COMBO_EDGE, d);
    let mut top = cb.bottom + gap;
    if top + h > hi - edge {
        top = cb.top - gap - h;
        if top < lo + edge {
            top = (lo + edge).max(hi - edge - h);
        }
    }
    rect(cb.left, top, cb.right, top + h)
}

/// 지금 펼쳐진 목록: (상자의 줄 번호, 화면 좌표의 목록 사각형, 전체 항목 수, 보이는 항목 수)
unsafe fn combo_geo(ui: &Ui) -> Option<(usize, RECT, usize, usize)> {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    let hwnd = ui.hwnd;
    if hwnd.0.is_null() {
        return None;
    }
    let row = ui.combo?;
    let d = GetDpiForWindow(hwnd).max(96);
    let (cw, _) = client_size(hwnd);
    let rects = row_rects(rows_of(&ui), d, ui.scroll, cw);
    let (count, c) = match rows_of(&ui).get(row) {
        Some(Row::Choice { opts, .. }) => (choice_opts(opts).len(), combo_rect(&rects[row], d)),
        Some(Row::Size { .. }) => {
            let (_, fi, _) = size_num_rects(&rects[row], d);
            (SIZE_COMBO_OPTS.len(), fi)
        }
        _ => return None,
    };
    let mut o = POINT::default();
    let _ = ClientToScreen(hwnd, &mut o);
    let cb = rect(c.left + o.x, c.top + o.y, c.right + o.x, c.bottom + o.y);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (lo, hi) = if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        (mi.rcWork.top, mi.rcWork.bottom)
    } else {
        (0, GetSystemMetrics(SM_CYSCREEN))
    };
    let vis = combo_visible(count, d, hi - lo);
    Some((row, combo_popup_rect(&cb, vis, combo_item_h(count), d, lo, hi), count, vis))
}

// --- 탭 아이콘 (선으로 그린 글리프 — 그림 파일 없이 모두 도형으로 직접 그린다)
fn arc_pts(cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
    let n = (((a1 - a0).abs() / 7.5).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

/// 아이콘을 이루는 도형(12 x 12 칸 좌표)
enum Shape {
    Line(Vec<(f32, f32)>),
    Ring(f32, f32, f32),
    Fill(Vec<(f32, f32)>),
    Dot(f32, f32, f32),
}

/// 탭 이름에 맞는 아이콘의 도형들
fn tab_icon_shapes(name: &str) -> Vec<Shape> {
    use Shape::*;
    let line = |p: &[(f32, f32)]| Line(p.to_vec());
    match name {
        "일반" => {
            // 톱니바퀴: 여섯 개의 이빨이 있는 윤곽선(작은 크기에서도 뭉치지 않게) + 가운데 구멍
            let mut g = Vec::new();
            for i in 0..6 {
                let base = i as f32 * 60.0 - 90.0;
                for (da, r) in [(-21.0f32, 4.0f32), (-12.0, 5.6), (12.0, 5.6), (21.0, 4.0)] {
                    let a = (base + da).to_radians();
                    g.push((6.0 + r * a.cos(), 6.0 + r * a.sin()));
                }
            }
            g.push(g[0]);
            vec![Line(g), Ring(6.0, 6.0, 1.9)]
        }
        "재생" => vec![line(&[(3.4, 2.0), (10.2, 6.0), (3.4, 10.0), (3.4, 2.0)])],
        "영상" => vec![
            line(&[(1.0, 1.8), (11.0, 1.8), (11.0, 8.2), (1.0, 8.2), (1.0, 1.8)]),
            line(&[(6.0, 8.2), (6.0, 10.4)]),
            line(&[(3.6, 10.4), (8.4, 10.4)]),
        ],
        "화질 · 색" => vec![Ring(6.0, 6.0, 4.8), Fill(arc_pts(6.0, 6.0, 4.8, 4.8, 90.0, 270.0))],
        "오디오" => vec![
            line(&[(1.0, 4.4), (3.2, 4.4), (6.0, 2.0), (6.0, 10.0), (3.2, 7.6), (1.0, 7.6), (1.0, 4.4)]),
            Line(arc_pts(6.0, 6.0, 2.4, 2.4, -48.0, 48.0)),
            Line(arc_pts(6.0, 6.0, 4.8, 4.8, -50.0, 50.0)),
        ],
        "자막" => vec![
            line(&[(1.0, 1.6), (11.0, 1.6), (11.0, 8.6), (6.2, 8.6), (3.6, 11.0), (3.6, 8.6), (1.0, 8.6), (1.0, 1.6)]),
            line(&[(3.2, 4.0), (8.8, 4.0)]),
            line(&[(3.2, 6.2), (7.0, 6.2)]),
        ],
        "컨트롤 바" => {
            let mut v = Vec::new();
            for (y, kx) in [(2.4f32, 7.4f32), (6.0, 4.6), (9.6, 6.6)] {
                if kx - 2.4 > 1.0 {
                    v.push(line(&[(1.0, y), (kx - 2.4, y)]));
                }
                if kx + 2.4 < 11.0 {
                    v.push(line(&[(kx + 2.4, y), (11.0, y)]));
                }
                v.push(Dot(kx, y, 1.6));
            }
            v
        }
        "OSD 메시지" => vec![
            line(&[(1.0, 1.6), (11.0, 1.6), (11.0, 10.4), (1.0, 10.4), (1.0, 1.6)]),
            line(&[(3.2, 7.8), (8.8, 7.8)]),
        ],
        "스크린샷" => vec![
            line(&[(1.0, 3.6), (3.4, 3.6), (4.4, 1.8), (7.6, 1.8), (8.6, 3.6), (11.0, 3.6), (11.0, 10.4), (1.0, 10.4), (1.0, 3.6)]),
            Ring(6.0, 6.8, 2.1),
        ],
        "YouTube" => vec![
            line(&[(1.0, 2.0), (11.0, 2.0), (11.0, 10.0), (1.0, 10.0), (1.0, 2.0)]),
            line(&[(3.4, 2.0), (3.4, 10.0)]),
            line(&[(8.6, 2.0), (8.6, 10.0)]),
            line(&[(1.0, 6.0), (3.4, 6.0)]),
            line(&[(8.6, 6.0), (11.0, 6.0)]),
        ],
        "캐시 · 네트워크" => vec![
            Ring(6.0, 6.0, 5.0),
            line(&[(1.0, 6.0), (11.0, 6.0)]),
            Line(arc_pts(6.0, 6.0, 2.3, 5.0, 0.0, 360.0)),
        ],
        "고급" => vec![line(&[(1.8, 2.8), (5.4, 6.0), (1.8, 9.2)]), line(&[(6.6, 9.4), (10.6, 9.4)])],
        "단축키 · 마우스" => vec![
            line(&[(0.8, 2.4), (11.2, 2.4), (11.2, 9.6), (0.8, 9.6), (0.8, 2.4)]),
            Dot(3.3, 4.9, 0.7),
            Dot(6.0, 4.9, 0.7),
            Dot(8.7, 4.9, 0.7),
            line(&[(3.6, 7.3), (8.4, 7.3)]),
        ],
        "탐색기 연동" => vec![
            line(&[(1.0, 2.6), (4.6, 2.6), (5.8, 4.2), (11.0, 4.2), (11.0, 10.2), (1.0, 10.2), (1.0, 2.6)]),
            line(&[(3.6, 7.2), (8.4, 7.2)]),
        ],
        "PE 명령줄" => vec![
            line(&[(1.0, 2.0), (11.0, 2.0), (11.0, 10.0), (1.0, 10.0), (1.0, 2.0)]),
            line(&[(3.0, 4.4), (4.8, 6.0), (3.0, 7.6)]),
            line(&[(5.8, 8.0), (8.8, 8.0)]),
        ],
        "정보" => vec![Ring(6.0, 6.0, 5.0), Dot(6.0, 3.7, 0.8), line(&[(6.0, 5.6), (6.0, 8.6)])],
        _ => Vec::new(),
    }
}

/// 아이콘을 n x n 픽셀의 진하기(0~255)로 만든다
fn icon_coverage(name: &str, size: i32, pad: i32, lw: f32) -> Vec<u8> {
    let n = (size + pad * 2) as usize;
    let k = size as f32 / 12.0;
    let odd = (lw.round() as i32) % 2 != 0;
    let snap = |v: f32| if odd { (v - 0.5).round() + 0.5 } else { v.round() };
    let mid = pad as f32 + 6.0 * k;
    let o = pad as f32 + snap(mid) - mid;
    let at = |p: (f32, f32)| (o + p.0 * k, o + p.1 * k);
    let grid = |p: (f32, f32)| {
        let q = at(p);
        (snap(q.0), snap(q.1))
    };
    let half = lw / 2.0;
    let cover = |dist: f32| (0.5 - dist).clamp(0.0, 1.0);
    let mut out = vec![0f32; n * n];
    for shape in tab_icon_shapes(name) {
        let pts: Vec<(f32, f32)> = match &shape {
            Shape::Line(p) if p.len() <= 10 => p.iter().map(|&q| grid(q)).collect(),
            Shape::Line(p) | Shape::Fill(p) => p.iter().map(|&q| at(q)).collect(),
            _ => Vec::new(),
        };
        for y in 0..n {
            for x in 0..n {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let v = match &shape {
                    Shape::Line(_) => {
                        let mut best = f32::MAX;
                        for s in pts.windows(2) {
                            let (ax, ay) = s[0];
                            let (dx, dy) = (s[1].0 - ax, s[1].1 - ay);
                            let len2 = dx * dx + dy * dy;
                            let t = if len2 > 0.0 { (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                            best = best.min((px - ax - dx * t).hypot(py - ay - dy * t));
                        }
                        cover(best - half)
                    }
                    Shape::Ring(cx, cy, r) => {
                        let c = at((*cx, *cy));
                        cover(((px - c.0).hypot(py - c.1) - r * k).abs() - half)
                    }
                    Shape::Dot(cx, cy, r) => {
                        let c = grid((*cx, *cy));
                        cover((px - c.0).hypot(py - c.1) - (r * k).max(half))
                    }
                    Shape::Fill(_) => {
                        let mut hit = 0;
                        for sy in 0..4 {
                            for sxi in 0..4 {
                                let (qx, qy) = (x as f32 + (sxi as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                                let mut inside = false;
                                let mut j = pts.len() - 1;
                                for i in 0..pts.len() {
                                    let (a, b) = (pts[i], pts[j]);
                                    if (a.1 > qy) != (b.1 > qy) && qx < (b.0 - a.0) * (qy - a.1) / (b.1 - a.1) + a.0 {
                                        inside = !inside;
                                    }
                                    j = i;
                                }
                                hit += inside as i32;
                            }
                        }
                        hit as f32 / 16.0
                    }
                };
                let cell = &mut out[y * n + x];
                *cell = cell.max(v);
            }
        }
    }
    out.iter().map(|&v| (v * 255.0).round() as u8).collect()
}

/// 탭 아이콘을 (left, top)의 size x size 칸에 원래 화면 해상도로 그린다(배경 위에 알파 합성)
unsafe fn draw_tab_icon(hdc: HDC, name: &str, left: i32, top: i32, size: i32, lw: f32, c: COLORREF) {
    use windows::Win32::Graphics::Gdi::{AlphaBlend, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
    let pad = 2;
    let n = size + pad * 2;
    let cov = icon_coverage(name, size, pad, lw);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: n,
            biHeight: -n,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mem = CreateCompatibleDC(hdc);
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    if let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let dst = std::slice::from_raw_parts_mut(bits as *mut u32, (n * n) as usize);
            let (r, g, b) = unpack(c);
            for (d, &a) in dst.iter_mut().zip(&cov) {
                let a = a as u32;
                *d = (a << 24) | ((r * a / 255) << 16) | ((g * a / 255) << 8) | (b * a / 255);
            }
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = AlphaBlend(hdc, left - pad, top - pad, n, n, mem, 0, 0, n, n, blend);
            SelectObject(mem, old);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    let _ = DeleteDC(mem);
}

// --- 그리기
unsafe fn paint_pass(hdc: HDC, ui: &Ui, ss: i32, cw: i32, ch: i32, dpi: u32) {
    let p = pal(ui.dark);
    let d = dpi * ss as u32;
    let (w, h) = (cw * ss, ch * ss);
    let sx = |v: i32| sc(v, d);
    let mf = sc(12, dpi);
    let tab = &TABS[ui.tab.min(TABS.len() - 1)];

    let f_title = mkfont((mf * 115 + 50) / 100, 600);
    let f_nav = mkfont(mf, 400);
    let f_label = mkfont(mf, 400);
    let f_desc = mkfont((mf * 9 + 5) / 10, 400);

    fill_rect(hdc, &rect(0, 0, w, h), p.bg);
    let nav_w = sx(NAV_W);
    fill_rect(hdc, &rect(0, 0, nav_w, h), p.nav);
    fill_rect(hdc, &rect(nav_w, 0, nav_w + ss, h), p.div);
    draw_text(hdc, f_title, "설정", &rect(sx(22), sx(14), nav_w - sx(10), sx(48)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

    for (i, t) in TABS.iter().enumerate() {
        let r = nav_item(i, d);
        let selected = i == ui.tab;
        if selected {
            fill_round(hdc, r.left, r.top, r.right, r.bottom, sx(6), p.sel);
            let bh = sx(16);
            let bw = (3 * ss).max(2);
            let cy = (r.top + r.bottom) / 2;
            fill_round(hdc, r.left + sx(4), cy - bh / 2, r.left + sx(4) + bw, cy + bh / 2, bw / 2, p.accent);
        } else if ui.hover == Hit::Tab(i) {
            fill_round(hdc, r.left, r.top, r.right, r.bottom, sx(6), p.hot);
        }
        if ss == 1 {
            let isz = sx(12);
            let lw = (1.1 * dpi as f32 / 96.0).max(1.1);
            draw_tab_icon(hdc, t.name, r.left + sx(16), (r.top + r.bottom) / 2 - isz / 2, isz, lw, p.text);
        }
        draw_text(hdc, f_nav, t.name, &rect(r.left + sx(36), r.top, r.right - sx(6), r.bottom), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }

    let card = |r: &RECT, bg: COLORREF| {
        let rad = sx(6);
        fill_round(hdc, r.left, r.top, r.right, r.bottom, rad, p.line);
        fill_round(hdc, r.left + ss, r.top + ss, r.right - ss, r.bottom - ss, rad - ss, bg);
    };

    let rows = rows_of(ui);
    let top = sx(head_h(rows));
    let rects = row_rects(rows, d, ui.scroll * ss, w);
    let saved = SaveDC(hdc);
    let _ = IntersectClipRect(hdc, nav_w, top, w, h);
    for (i, row) in rows.iter().enumerate() {
        let r = rects[i];
        if r.bottom < top || r.top > h {
            continue;
        }
        match row {
            Row::Section(t) => {
                draw_text(hdc, f_label, t, &rect(r.left + sx(4), r.top, r.right, r.bottom), p.sub, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
            Row::Toggle { label, get, .. } => {
                let on = (*get)();
                let hot = ui.hover == Hit::Row(i);
                card(&r, if hot { p.card_hot } else { p.card });
                let en = row_enabled(row);
                let (tc, sc_) = if en { (p.text, p.sub) } else { (p.dis, p.dis) };
                let sw = switch_rect(&r, d);
                let stat_w = sx(36);
                draw_text(hdc, f_label, if on { "켜기" } else { "끄기" }, &rect(sw.left - sx(10) - stat_w, sw.top, sw.left - sx(10), sw.bottom), tc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let right = sw.left - sx(10) - stat_w - sx(8);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let desc = desc_text(row);
                draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), sc_, desc_flags(&desc));
            }
            Row::Ext { idx } => {
                let on = explorer::assoc_on(*idx);
                let hot = ui.hover == Hit::Row(i);
                card(&r, if hot { p.card_hot } else { p.card });
                let sw = switch_rect(&r, d);
                let stat_w = sx(36);
                draw_text(hdc, f_label, if on { "켜기" } else { "끄기" }, &rect(sw.left - sx(10) - stat_w, sw.top, sw.left - sx(10), sw.bottom), p.text, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let right = sw.left - sx(10) - stat_w - sx(8);
                let info = &explorer::EXTS[*idx];
                let other = explorer::assoc_other(*idx);
                let desc = if other.is_empty() { info.desc.to_string() } else { format!("{} · 현재 기본 앱: {}", info.desc, other) };
                draw_text(hdc, f_label, &format!(".{}", info.ext), &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), p.sub, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            }
            Row::Number { label, min, max, unit, get, edit, .. } => {
                card(&r, p.card);
                let en = row_enabled(row);
                let tc = if en { p.text } else { p.dis };
                let (mi, fi, pi) = num_rects(&r, d);
                let v = (*get)();
                draw_text(hdc, f_label, "−", &mi, if v <= *min || !en { p.dis } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                draw_text(hdc, f_label, "+", &pi, if v >= *max || !en { p.dis } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                if *edit {
                    let (nr, ur) = field_parts(hdc, f_label, &fi, unit, d);
                    if ui.edit_row != Some(i) {
                        draw_text(hdc, f_label, &format!("{}", v), &nr, tc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    }
                    draw_text(hdc, f_label, unit, &ur, tc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                } else {
                    draw_text(hdc, f_label, &format!("{}{}", v, unit), &fi, tc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                }
                let right = mi.left - sx(12);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let desc = desc_text(row);
                draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), if en { p.sub } else { p.dis }, desc_flags(&desc));
            }
            Row::Choice { label, opts, get, .. } => {
                card(&r, p.card);
                let en = row_enabled(row);
                let (tc, sc_) = if en { (p.text, p.sub) } else { (p.dis, p.dis) };
                let cb = combo_rect(&r, d);
                let opts = choice_opts(opts);
                let cur = (*get)().min(opts.len().saturating_sub(1));
                let shown = match custom_color_q(opts) {
                    Some(q) if cfg().pic[q] >= COLOR_CUSTOM => format!("직접 {}", q_value(&Q_DEFS[q], cfg().pic[q])),
                    _ => opts[cur].to_string(),
                };
                let text_left = if closed_swatch(opts, cur).is_some() { sx(34) } else { sx(10) };
                draw_text(hdc, f_label, &shown, &rect(cb.left + text_left, cb.top, cb.right - sx(26), cb.bottom), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let right = cb.left - sx(12);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let desc = desc_text(row);
                draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), sc_, desc_flags(&desc));
            }
            Row::Key { label, act, .. } => {
                card(&r, p.card);
                let kb = key_rect(&r, d);
                let capturing = ui.cap == Some(*act);
                let en = row_enabled(row);
                let (tc, sc_) = if en { (p.text, p.sub) } else { (p.dis, p.dis) };
                let (kvk, kctl) = cfg().keys[*act];
                let txt = if capturing { String::from("키를 누르세요") } else { key_text(kvk, kctl) };
                draw_text(hdc, f_label, &txt, &kb, if capturing { p.accent } else if kvk == 0 { sc_ } else { tc }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let right = kb.left - sx(12);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let dsc = if capturing { "원하는 키를 누르세요. Esc 취소, Delete 해제".to_string() } else { desc_text(row) };
                draw_text(hdc, f_desc, &dsc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), sc_, desc_flags(&dsc));
            }
            Row::Size { label, idx } => {
                card(&r, p.card);
                let act = A_SIZE1 + *idx;
                let kb = key_rect(&r, d);
                let capturing = ui.cap == Some(act);
                let (kvk, kctl) = cfg().keys[act];
                let txt = if capturing { String::from("키를 누르세요") } else { key_text(kvk, kctl) };
                draw_text(hdc, f_label, &txt, &kb, if capturing { p.accent } else if kvk == 0 { p.sub } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let (mi, fi_full, pi) = size_num_rects(&r, d);
                let fi = size_field_inner(&fi_full, d);
                let v = cfg().sizes[*idx];
                draw_text(hdc, f_label, "−", &mi, if v <= SIZE_MIN { p.dis } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                draw_text(hdc, f_label, "+", &pi, if v >= SIZE_MAXIMIZE { p.dis } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let editing = ui.edit_row == Some(i);
                if (v >= SIZE_MAXIMIZE || v <= SIZE_OFF) && !editing {
                    draw_text(hdc, f_label, if v <= SIZE_OFF { "사용 안 함" } else { "최대화" }, &fi, if v <= SIZE_OFF { p.sub } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                } else {
                    let (nr, ur) = field_parts(hdc, f_label, &fi, "%", d);
                    if !editing {
                        draw_text(hdc, f_label, &format!("{}", v), &nr, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    }
                    draw_text(hdc, f_label, "%", &ur, p.text, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                }
                let right = mi.left - sx(12);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let dsc = if capturing { "Esc 취소, Delete 해제" } else { "30~200% 입력, ▼ 로 목록에서 선택" };
                draw_text(hdc, f_desc, dsc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), p.sub, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            }
            Row::Info { label, desc, value } => {
                card(&r, p.card);
                let val = (*value)();
                let vl = r.left + sx(230);
                draw_text(hdc, f_label, &val, &rect(vl, r.top, r.right - sx(16), r.bottom), p.sub, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX);
                let lab = if desc.is_empty() { rect(r.left + sx(16), r.top, vl - sx(8), r.bottom) } else { rect(r.left + sx(16), r.top + sx(10), vl - sx(8), r.top + sx(32)) };
                draw_text(hdc, f_label, label, &lab, p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let desc = desc_text(row);
                draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), vl - sx(8), r.bottom - sx(6)), p.sub, desc_flags(&desc));
            }
            Row::Button { label, btn, run, .. } => {
                let label: &str = if *label == "whisper-cli.exe 위치" && subgen::settings().t2 { "crispasr.exe 위치" } else { label };
                card(&r, p.card);
                let en = row_enabled(row);
                let (tc, sc_) = if en { (p.text, p.sub) } else { (p.dis, p.dis) };
                let b = btn_rect(&r, d);
                draw_text(hdc, f_label, btn, &b, tc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let right = b.left - sx(12);
                draw_text(hdc, f_label, label, &rect(r.left + sx(16), r.top + sx(10), right, r.top + sx(32)), tc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                let custom = if (*run) as usize == run_pick_shot_dir as *const () as usize { shot_dir() } else { String::new() };
                if custom.is_empty() {
                    let desc = desc_text(row);
                    draw_text(hdc, f_desc, &desc, &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), sc_, desc_flags(&desc));
                } else {
                    draw_text(hdc, f_desc, &format!("저장 위치: {}", custom), &rect(r.left + sx(16), r.top + sx(33), right, r.bottom - sx(6)), p.accent, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_PATH_ELLIPSIS | DT_NOPREFIX);
                }
            }
        }
    }
    let _ = RestoreDC(hdc, saved);

    if let Some((ty, th, _, _, _)) = thumb_geom(rows, d, h, ui.scroll * ss) {
        let hot = ui.drag.is_some() || ui.hover == Hit::Thumb;
        let (x0, x1, col) = if hot { (w - sx(13), w - sx(7), p.sub) } else { (w - sx(12), w - sx(8), p.off) };
        fill_round(hdc, x0, ty, x1, ty + th, (x1 - x0) / 2, col);
    }

    fill_rect(hdc, &rect(nav_w + ss, 0, w, top - sx(2)), p.bg);
    draw_text(hdc, f_title, tab.name, &rect(sx(NAV_W + PAD), sx(18), w - sx(PAD), sx(HEAD_H) - sx(10)), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);

    if let Some(g) = sub_group(ui.tab) {
        let pages = SUB_GROUPS[g].2;
        for (i, (name, _)) in pages.iter().enumerate() {
            let r = sub_tab_rect(i, pages.len(), d, w);
            if ss == 1 {
                let fill = sub_tab_fill(i == ui.sub[g], ui.hover == Hit::Sub(i), ui.dark);
                draw_sub_label(hdc, f_nav, name, &r, p.text, fill, dpi);
            }
        }
    }

    for f in [f_title, f_nav, f_label, f_desc] {
        let _ = DeleteObject(HGDIOBJ(f.0));
    }
}

/// 작은 도형을 AA_K배 크기로 그린 뒤 줄여서 복사한다(가장자리가 매끄러워짐)
unsafe fn aa_box(hdc: HDC, dst: RECT, bg: COLORREF, draw: impl FnOnce(HDC)) {
    let (w, h) = (dst.right - dst.left, dst.bottom - dst.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w * AA_K, h * AA_K);
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    fill_rect(mem, &rect(0, 0, w * AA_K, h * AA_K), bg);
    draw(mem);
    SetStretchBltMode(hdc, HALFTONE);
    let _ = SetBrushOrgEx(hdc, 0, 0, None);
    let _ = StretchBlt(hdc, dst.left, dst.top, w, h, mem, 0, 0, w * AA_K, h * AA_K, SRCCOPY);
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
}

/// 스위치: 켜짐 = 강조색 바탕 + 큰 손잡이(오른쪽), 꺼짐 = 테두리만 + 작은 손잡이(왼쪽)
unsafe fn draw_switch(hdc: HDC, sw: &RECT, on: bool, bg: COLORREF, p: &Pal, dpi: u32) {
    let m = 3;
    let dst = rect(sw.left - m, sw.top - m, sw.right + m, sw.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, b) = (l + (sw.right - sw.left) * k, t + (sw.bottom - sw.top) * k);
        let rad = (b - t) / 2;
        let bw = (12 * dp * k / 960).max(k);
        if on {
            fill_round(mem, l, t, r - 1, b - 1, rad, p.accent);
        } else {
            fill_round(mem, l, t, r - 1, b - 1, rad, p.off);
            fill_round(mem, l + bw, t + bw, r - 1 - bw, b - 1 - bw, rad - bw, bg);
        }
        let kr = (if on { 6 } else { 5 }) * dp * k / 96;
        let cx = if on { r - 10 * dp * k / 96 } else { l + 10 * dp * k / 96 };
        let cy = (t + b) / 2;
        fill_ellipse(mem, cx - kr, cy - kr, cx + kr - 1, cy + kr - 1, if on { p.on_accent } else { p.off });
    });
}

/// 버튼: 둥근 모서리 6, 1px 테두리
unsafe fn draw_button(hdc: HDC, b: &RECT, fill: COLORREF, bg: COLORREF, p: &Pal, dpi: u32) {
    let m = 3;
    let dst = rect(b.left - m, b.top - m, b.right + m, b.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 6 * dp * k / 96;
        fill_round(mem, l, t, r - 1, bt - 1, rad, p.btn_line);
        fill_round(mem, l + k, t + k, r - 1 - k, bt - 1 - k, rad - k, fill);
    });
}

/// 직접 입력할 수 있는 숫자 항목의 값 칸 안 배치: (숫자 자리, 단위 자리)
unsafe fn field_parts(hdc: HDC, font: HFONT, fi: &RECT, unit: &str, d: u32) -> (RECT, RECT) {
    let mut uw = 0;
    if !unit.is_empty() {
        let w16: Vec<u16> = unit.encode_utf16().collect();
        let mut sz = windows::Win32::Foundation::SIZE::default();
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let _ = GetTextExtentPoint32W(hdc, &w16, &mut sz);
        SelectObject(hdc, old);
        uw = sz.cx;
    }
    let ur = rect(fi.right - sc(9, d) - uw, fi.top, fi.right - sc(9, d), fi.bottom);
    let nr = rect(fi.left + sc(4, d), fi.top, ur.left - sc(2, d), fi.bottom);
    (nr, ur)
}

/// 숫자 값 칸: 버튼 모양
unsafe fn draw_field(hdc: HDC, b: &RECT, fill: COLORREF, bg: COLORREF, p: &Pal, dpi: u32, focus: bool) {
    let m = 3;
    let dst = rect(b.left - m, b.top - m, b.right + m, b.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 6 * dp * k / 96;
        let bw = if focus { (15 * dp * k / 960).max(k) } else { k };
        fill_round(mem, l, t, r - 1, bt - 1, rad, if focus { p.accent } else { p.btn_line });
        fill_round(mem, l + bw, t + bw, r - 1 - bw, bt - 1 - bw, rad - bw, fill);
    });
}

/// 화면 크기 값 칸: 일반 값 칸과 같은 둥근 테두리/높이로 그리고, 같은 도형 안에 오른쪽 ▼ 를 함께 그린다
unsafe fn draw_size_field(hdc: HDC, b: &RECT, fill: COLORREF, bg: COLORREF, p: &Pal, dpi: u32, focus: bool, drop_hot: bool) {
    let m = 3;
    let dst = rect(b.left - m, b.top - m, b.right + m, b.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 6 * dp * k / 96;
        let bw = if focus { (15 * dp * k / 960).max(k) } else { k };
        fill_round(mem, l, t, r - 1, bt - 1, rad, if focus { p.accent } else { p.btn_line });
        fill_round(mem, l + bw, t + bw, r - 1 - bw, bt - 1 - bw, rad - bw, fill);
        let zl = r - SIZE_DROP_W * dp * k / 96;
        if drop_hot {
            let gap = 2 * dp * k / 96;
            fill_round(mem, zl, t + bw + gap, r - 1 - bw - gap, bt - 1 - bw - gap, rad - bw - gap, p.btn_hot);
        }
        let ax = (zl + r) / 2;
        let ay = (t + bt) / 2;
        let ar = 35 * dp * k / 960;
        let aw = (14 * dp * k / 960).max(k);
        polyline(mem, &[(ax - ar, ay - ar / 2), (ax, ay + ar / 2), (ax + ar, ay - ar / 2)], aw, p.sub);
    });
}

/// 선택 상자: 버튼 모양 + 오른쪽의 아래쪽 화살표(∨)
unsafe fn draw_combo(hdc: HDC, b: &RECT, fill: COLORREF, bg: COLORREF, p: &Pal, dpi: u32, open: bool) {
    let m = 3;
    let dst = rect(b.left - m, b.top - m, b.right + m, b.bottom + m);
    let k = AA_K;
    let dp = dpi as i32;
    aa_box(hdc, dst, bg, |mem| {
        let (l, t) = (m * k, m * k);
        let (r, bt) = (l + (b.right - b.left) * k, t + (b.bottom - b.top) * k);
        let rad = 6 * dp * k / 96;
        let bw = if open { (15 * dp * k / 960).max(k) } else { k };
        fill_round(mem, l, t, r - 1, bt - 1, rad, if open { p.accent } else { p.btn_line });
        fill_round(mem, l + bw, t + bw, r - 1 - bw, bt - 1 - bw, rad - bw, fill);
        let ax = r - 14 * dp * k / 96;
        let ay = (t + bt) / 2;
        let ar = 35 * dp * k / 960;
        let aw = (14 * dp * k / 960).max(k);
        polyline(mem, &[(ax - ar, ay - ar / 2), (ax, ay + ar / 2), (ax + ar, ay - ar / 2)], aw, p.sub);
    });
}

// --- 선택 상자 펼친 목록 팝업 창
const COMBO_SHADOW_M: i32 = 4; // 팝업 창 가장자리의 그림자 여유
const POP_K: i32 = 4; // 팝업 도형의 가장자리를 매끄럽게 하려고 화소마다 찍는 점의 가로/세로 개수

/// 둥근 사각형 안에 점이 있는가 (l, t 는 포함, r, b 는 제외)
fn in_rr(px: f32, py: f32, l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    if px < l || px >= r || py < t || py >= b {
        return false;
    }
    let rad = rad.min((r - l) / 2.0).min((b - t) / 2.0).max(0.0);
    let cx = px.clamp(l + rad, r - rad);
    let cy = py.clamp(t + rad, b - rad);
    let (dx, dy) = (px - cx, py - cy);
    dx * dx + dy * dy <= rad * rad
}

fn unpack(c: COLORREF) -> (u32, u32, u32) {
    (c.0 & 0xFF, (c.0 >> 8) & 0xFF, (c.0 >> 16) & 0xFF)
}

/// 팝업 창에 그린다: 도형은 화소마다 POP_K x POP_K 개의 점으로 모양 안에 드는지 계산해 투명도(알파)까지 정하고, 글자는 원래 크기로 따로 쓴다
unsafe fn combo_render(pop: HWND) {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{GdiFlush, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
    use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};
    let ui = ui_get();
    let Some((row, pr, count, vis)) = combo_geo(&ui) else {
        return;
    };
    let d = GetDpiForWindow(ui.hwnd).max(96);
    let (opts, cur) = match &rows_of(&ui)[row] {
        Row::Choice { opts, get, .. } => (choice_opts(opts), (*get)().min(choice_opts(opts).len().saturating_sub(1))),
        Row::Size { idx, .. } => {
            let v = cfg().sizes[*idx];
            (SIZE_COMBO_OPTS, SIZE_COMBO_VALS.iter().position(|x| *x == v).unwrap_or(usize::MAX))
        }
        _ => return,
    };
    let p = pal(ui.dark);
    let sx = |v: i32| sc(v, d);
    let k = POP_K;
    let m = sx(COMBO_SHADOW_M);
    let (pw, ph) = (pr.right - pr.left, pr.bottom - pr.top);
    let (w, h) = (pw + 2 * m, ph + 2 * m);
    let item_h = sx(combo_item_h(count));
    let pad = sx(COMBO_PAD);
    let scroll = ui.combo_scroll.max(0) as usize;
    let sbw = if count > vis { sx(COMBO_BAR_W - 4) } else { 0 };
    let item_rect = |n: usize| -> RECT {
        let top = m + pad + item_h * n as i32;
        rect(m + sx(4), top, m + pw - sx(4) - sbw, top + item_h)
    };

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
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(screen);
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(screen, &bi, DIB_RGB_COLORS, &mut bits, None, 0);
    if let Ok(b1) = &bmp {
        if !bits.is_null() {
            let old = SelectObject(mem, HGDIOBJ(b1.0));

            let f = |v: i32| v as f32;
            let (pl, pt, prr, pb) = (f(m), f(m), f(m + pw), f(m + ph));
            let bwf = f(sx(1).max(1));
            let (r8, r9, r5) = (f(sx(8)), f(sx(9)), f(sx(5)));
            let (sh_l, sh_t, sh_r, sh_b) = (pl - f(sx(1)), pt, prr + f(sx(1)), pb + f(sx(2)));
            let c_bg = unpack(if ui.dark { rgb(44, 44, 44) } else { rgb(249, 249, 249) });
            let (c_line, c_sel, c_acc) = (unpack(p.btn_line), unpack(p.sel), unpack(p.accent));
            let c_thumb = unpack(if ui.dark { rgb(150, 150, 150) } else { rgb(140, 140, 140) });
            let (bar_w, bar_h) = (sx(3).max(2), sx(14));
            let mut swatches = opt_swatches(opts).map(|c| c.to_vec());
            if let (Some(v), Some(c)) = (swatches.as_mut(), custom_rgb(opts)) {
                v.push(c);
            }
            let (sw_size, c_sw_line) = (f(sx(16)), unpack(p.sub));
            let thumb = if count > vis {
                let (ty, len, _, _) = combo_thumb(ph, count, vis, scroll, d);
                let y0 = m + ty;
                let tw = sx(if ui.combo_drag.is_some() { 9 } else { 7 });
                let xr = m + pw - sx(4);
                Some((f(xr - tw), f(y0), f(xr), f(y0 + len), f(tw) / 2.0))
            } else {
                None
            };
            let (wu, hu, kk) = (w as usize, h as usize, k as usize);
            let dst = std::slice::from_raw_parts_mut(bits as *mut u32, wu * hu);
            let n2 = (kk * kk) as u32;
            let kf = k as f32;
            let sh_a: u32 = if ui.dark { 89 } else { 26 };
            let mut mask = vec![0u8; wu * hu];
            for y in 0..hu {
                for x in 0..wu {
                    let (mut sa, mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32, 0u32);
                    for dy in 0..kk {
                        let py = y as f32 + (dy as f32 + 0.5) / kf;
                        for dx in 0..kk {
                            let px = x as f32 + (dx as f32 + 0.5) / kf;
                            if in_rr(px, py, pl, pt, prr, pb, r8) {
                                let mut c = c_line;
                                if in_rr(px, py, pl + bwf, pt + bwf, prr - bwf, pb - bwf, r8 - bwf) {
                                    c = c_bg;
                                    let ry = py - f(m + pad);
                                    if ry >= 0.0 {
                                        let n = (ry / f(item_h)) as usize;
                                        if n < vis && scroll + n < count {
                                            let idx = scroll + n;
                                            let q = item_rect(n);
                                            if ui.combo_hot == idx as i32 && in_rr(px, py, f(q.left), f(q.top), f(q.right), f(q.bottom), r5) {
                                                c = c_sel;
                                            }
                                            if let Some(&(cr, cg, cb)) = swatches.as_ref().and_then(|cols| cols.get(idx)) {
                                                let rgt = f(q.right - sx(12));
                                                let top = f((q.top + q.bottom) / 2) - sw_size / 2.0;
                                                if in_rr(px, py, rgt - sw_size, top, rgt, top + sw_size, f(sx(4))) {
                                                    c = if in_rr(px, py, rgt - sw_size + bwf, top + bwf, rgt - bwf, top + sw_size - bwf, f(sx(4)) - bwf) {
                                                        (cr as u32, cg as u32, cb as u32)
                                                    } else {
                                                        c_sw_line
                                                    };
                                                }
                                            }
                                            if idx == cur {
                                                let cy = (q.top + q.bottom) / 2;
                                                if in_rr(px, py, f(q.left + sx(2)), f(cy - bar_h / 2), f(q.left + sx(2) + bar_w), f(cy + bar_h / 2), f(bar_w) / 2.0) {
                                                    c = c_acc;
                                                }
                                            }
                                        }
                                    }
                                    if let Some((tl, tt, tr, tb, trd)) = thumb {
                                        if in_rr(px, py, tl, tt, tr, tb, trd) {
                                            c = c_thumb;
                                        }
                                    }
                                }
                                sa += 255;
                                sr += c.0;
                                sg += c.1;
                                sb += c.2;
                            } else if in_rr(px, py, sh_l, sh_t, sh_r, sh_b, r9) {
                                sa += sh_a;
                            }
                        }
                    }
                    let a = sa / n2;
                    dst[y * wu + x] = (a << 24) | ((sr / n2) << 16) | ((sg / n2) << 8) | (sb / n2);
                    mask[y * wu + x] = a as u8;
                }
            }

            let font = mkfont(sx(12), 400);
            for n in 0..vis {
                let idx = scroll + n;
                if idx >= count {
                    break;
                }
                let q = item_rect(n);
                let mut text_right = q.right - sx(6);
                // 색을 고르는 목록이면 오른쪽의 색 견본(위 도형 단계에서 그림)과 겹치지 않게 글자 영역을 줄인다
                if swatches.as_ref().is_some_and(|cols| idx < cols.len()) {
                    text_right = q.right - sx(12) - sx(16) - sx(10);
                }
                if idx == SFONT_OPTS.len() && opts.first() == SFONT_OPTS.first() {
                    fill_rect(mem, &rect(q.left + sx(8), q.top, q.right - sx(8), q.top + sx(1).max(1)), p.btn_line);
                }
                draw_text(mem, font, opts[idx], &rect(q.left + sx(12), q.top, text_right, q.bottom), p.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
            }
            let _ = DeleteObject(HGDIOBJ(font.0));
            let _ = GdiFlush();
            for i in 0..wu * hu {
                dst[i] = (dst[i] & 0x00FF_FFFF) | ((mask[i] as u32) << 24);
            }

            let pt_dst = POINT { x: pr.left - m, y: pr.top - m };
            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE { cx: w, cy: h };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let _ = UpdateLayeredWindow(pop, screen, Some(&pt_dst as *const POINT), Some(&size as *const SIZE), mem, Some(&pt_src as *const POINT), COLORREF(0), Some(&blend as *const BLENDFUNCTION), ULW_ALPHA);
            SelectObject(mem, old);
        }
    }
    if let Ok(b) = &bmp {
        let _ = DeleteObject(HGDIOBJ(b.0));
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
}

/// 팝업을 다시 그린다(강조 항목이나 스크롤이 바뀌었을 때)
unsafe fn combo_repaint() {
    let pop = ui_get().popup;
    if !pop.0.is_null() {
        combo_render(pop);
    }
}

/// 목록을 접는다: 팝업 창을 없애고(마우스 캡처도 함께 풀린다) 상자의 강조 테두리를 되돌린다
unsafe fn combo_close() {
    let ui = ui_get();
    ui_set(|u| {
        u.combo = None;
        u.combo_hot = -1;
        u.popup = HWND::default();
        u.down = Hit::None;
        u.combo_drag = None;
        u.combo_tip = HWND::default();
    });
    if !ui.popup.0.is_null() {
        let _ = DestroyWindow(ui.popup);
    }
    if !ui.hwnd.0.is_null() {
        let _ = InvalidateRect(ui.hwnd, None, false);
    }
}

/// k 번 항목을 고르고 목록을 접는다
unsafe fn combo_choose(k: usize) {
    let ui = ui_get();
    if let Some(row) = ui.combo {
        match rows_of(&ui).get(row) {
            Some(Row::Choice { opts, set, .. }) => {
                if let Some(q) = custom_color_q(opts) {
                    if k + 1 == opts.len() {
                        combo_close(); // 목록이 마우스를 붙잡고 있으므로 먼저 접고 색상 창을 연다
                        pick_color(ui.hwnd, q);
                        return;
                    }
                }
                if k < choice_opts(opts).len() {
                    (*set)(k);
                }
            }
            Some(Row::Size { idx, .. }) => {
                if let Some(&v) = SIZE_COMBO_VALS.get(k) {
                    edit_end(ui.hwnd, false, true);
                    let i = *idx;
                    apply(|c| c.sizes[i] = v);
                }
            }
            _ => {}
        }
    }
    combo_close();
}

/// 휠: 목록이 길면 목록을 스크롤하고, 짧으면 접는다
unsafe fn combo_wheel(delta: i32) {
    let ui = ui_get();
    match combo_geo(&ui) {
        Some((_, _, count, vis)) if count > vis => {
            let step = if count > 30 { 3 } else { 1 };
            let ns = (ui.combo_scroll - delta.signum() * step).clamp(0, (count - vis) as i32);
            ui_set(|u| u.combo_scroll = ns);
            combo_repaint();
        }
        _ => combo_close(),
    }
}

/// 팝업 창 안의 (x, y)(팝업 창 기준 좌표)가 무엇인가: 목록 밖 / 목록 안쪽 여백 / 항목
enum PopHit {
    Outside,
    Inside,
    Bar,
    Item(usize),
}

unsafe fn popup_hit(x: i32, y: i32) -> PopHit {
    let ui = ui_get();
    let Some((_, pr, count, vis)) = combo_geo(&ui) else {
        return PopHit::Outside;
    };
    let d = GetDpiForWindow(ui.hwnd).max(96);
    let m = sc(COMBO_SHADOW_M, d);
    let (l, t, r, b) = (m, m, m + (pr.right - pr.left), m + (pr.bottom - pr.top));
    if x < l || x >= r || y < t || y >= b {
        return PopHit::Outside;
    }
    if count > vis && x >= r - sc(COMBO_BAR_W, d) {
        return PopHit::Bar;
    }
    let rel = y - t - sc(COMBO_PAD, d);
    if rel >= 0 {
        let n = (rel / sc(combo_item_h(count), d).max(1)) as usize;
        let idx = ui.combo_scroll.max(0) as usize + n;
        if n < vis && idx < count {
            return PopHit::Item(idx);
        }
    }
    PopHit::Inside
}

/// 손잡이를 끄는 중: 마우스 y(팝업 창 기준)에 맞춰 스크롤한다
unsafe fn combo_drag_to(y: i32) {
    let ui = ui_get();
    let Some(grab) = ui.combo_drag else { return };
    let Some((_, pr, count, vis)) = combo_geo(&ui) else { return };
    if count <= vis {
        return;
    }
    let d = GetDpiForWindow(ui.hwnd).max(96);
    let (_, len, top, track) = combo_thumb(pr.bottom - pr.top, count, vis, 0, d);
    let room = (track - len).max(1) as i64;
    let pos = (y - sc(COMBO_SHADOW_M, d) - top - grab) as i64;
    let span = (count - vis) as i64;
    let ns = ((pos.clamp(0, room) * span + room / 2) / room) as i32;
    if ns != ui.combo_scroll {
        ui_set(|u| u.combo_scroll = ns);
        combo_repaint();
    }
}

/// 마우스가 올라간 항목을 강조하고, 이름이 잘려 보이면 툴팁으로 전체를 보여 준다
unsafe fn combo_hover(pop: HWND, x: i32, y: i32) {
    match popup_hit(x, y) {
        PopHit::Item(k) => {
            if ui_get().combo_hot != k as i32 {
                ui_set(|u| u.combo_hot = k as i32);
                combo_render(pop);
            }
            combo_tip_show(pop, k);
        }
        _ => combo_tip_hide(),
    }
}

unsafe fn combo_tip_hide() {
    let tip = ui_get().combo_tip;
    if !tip.0.is_null() {
        let _ = ShowWindow(tip, SW_HIDE);
    }
}

unsafe fn combo_tip_show(pop: HWND, k: usize) {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::GetTextExtentPoint32W;
    let ui = ui_get();
    let Some((row, pr, count, vis)) = combo_geo(&ui) else { return };
    let opts = match rows_of(&ui).get(row) {
        Some(Row::Choice { opts, .. }) => choice_opts(opts),
        _ => return,
    };
    let Some(&name) = opts.get(k) else { return };
    let d = GetDpiForWindow(ui.hwnd).max(96);
    let sx = |v: i32| sc(v, d);

    let sbw = if count > vis { sx(COMBO_BAR_W - 4) } else { 0 };
    let mut avail = (pr.right - pr.left) - sx(4) * 2 - sbw - sx(12) - sx(6);
    if opt_swatches(opts).is_some() {
        avail -= sx(12) + sx(16) + sx(10) - sx(6);
    }
    let wide: Vec<u16> = name.encode_utf16().collect();
    let dc = GetDC(None);
    let font = mkfont(sx(12), 400);
    let old = SelectObject(dc, HGDIOBJ(font.0));
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &wide, &mut sz);
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
    ReleaseDC(None, dc);
    if sz.cx <= avail {
        combo_tip_hide();
        return;
    }

    let mut tip = ui.combo_tip;
    if tip.0.is_null() {
        let Ok(h) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = h.into();
        register(hinst, w!("MpvPlayerComboTip"), Some(combo_tip_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), HICON::default());
        let Ok(t) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            w!("MpvPlayerComboTip"),
            w!(""),
            WS_POPUP,
            0, 0, 10, 10,
            pop,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        tip = t;
        ui_set(|u| u.combo_tip = t);
    }
    let _ = SetWindowTextW(tip, &HSTRING::from(name));

    let item_h = sx(combo_item_h(count));
    let n = k.saturating_sub(ui.combo_scroll.max(0) as usize) as i32;
    let (w, h) = (sz.cx + sx(18), sz.cy + sx(10));
    let mut px = pr.left + sx(10);
    let mut py = pr.top + sx(COMBO_PAD) + item_h * (n + 1) + sx(2);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(MonitorFromWindow(pop, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        px = px.min(mi.rcWork.right - w).max(mi.rcWork.left);
        if py + h > mi.rcWork.bottom {
            py -= item_h + h + sx(4);
        }
    }
    let _ = SetWindowPos(tip, HWND_TOPMOST, px, py, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    let _ = InvalidateRect(tip, None, false);
}

unsafe extern "system" fn combo_tip_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_buffered(hwnd, |hdc, rc| {
                let ui = ui_get();
                let p = pal(ui.dark);
                let d = GetDpiForWindow(hwnd).max(96);
                let b = sc(1, d).max(1);
                fill_rect(hdc, &rc, p.btn_line);
                let back = if ui.dark { rgb(44, 44, 44) } else { rgb(249, 249, 249) };
                fill_rect(hdc, &rect(rc.left + b, rc.top + b, rc.right - b, rc.bottom - b), back);
                let mut buf = [0u16; 256];
                let len = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
                let font = mkfont(sc(12, d), 400);
                draw_text(hdc, font, &String::from_utf16_lossy(&buf[..len]), &rc, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                let _ = DeleteObject(HGDIOBJ(font.0));
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 목록을 펼친다: 상자 아래(또는 위)에 팝업 창을 띄우고 마우스를 붙잡는다
unsafe fn combo_open(hwnd: HWND, row: usize, cur: usize) {
    combo_close();
    ui_set(|u| {
        u.combo = Some(row);
        u.combo_hot = cur as i32;
        u.combo_scroll = 0;
        u.cap = None;
    });
    let ui = ui_get();
    let lang = matches!(rows_of(&ui).get(row), Some(Row::Choice { opts, .. }) if std::ptr::eq(*opts, WLANG_OPTS));
    COMBO_COMPACT.store(lang, std::sync::atomic::Ordering::Relaxed);
    let Some((_, pr, count, vis)) = combo_geo(&ui) else {
        combo_close();
        return;
    };
    let scroll = (cur + 1).saturating_sub(vis).min(count.saturating_sub(vis));
    ui_set(|u| u.combo_scroll = scroll as i32);
    let d = GetDpiForWindow(hwnd).max(96);
    let m = sc(COMBO_SHADOW_M, d);
    let hinst: HINSTANCE = match GetModuleHandleW(None) {
        Ok(h) => h.into(),
        Err(_) => {
            combo_close();
            return;
        }
    };
    register(hinst, w!("MpvPlayerComboPopup"), Some(combo_popup_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), HICON::default());
    let top = if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOPMOST.0 != 0 { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let pop = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | top,
        w!("MpvPlayerComboPopup"),
        w!(""),
        WS_POPUP,
        pr.left - m,
        pr.top - m,
        (pr.right - pr.left) + 2 * m,
        (pr.bottom - pr.top) + 2 * m,
        hwnd,
        None,
        hinst,
        None,
    );
    let Ok(pop) = pop else {
        combo_close();
        return;
    };
    ui_set(|u| u.popup = pop);
    combo_render(pop);
    let _ = ShowWindow(pop, SW_SHOWNOACTIVATE);
    SetCapture(pop);
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe extern "system" fn combo_popup_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(3),
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            if ui_get().combo_drag.is_some() {
                combo_drag_to(y);
            } else {
                combo_hover(hwnd, x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            match popup_hit(x, y) {
                PopHit::Item(k) => {
                    ui_set(|u| {
                        u.down = Hit::ComboItem(k);
                        u.combo_hot = k as i32;
                    });
                    combo_render(hwnd);
                }
                PopHit::Inside => {}
                PopHit::Bar => {
                    let ui = ui_get();
                    if let Some((_, pr, count, vis)) = combo_geo(&ui) {
                        let d = GetDpiForWindow(ui.hwnd).max(96);
                        let (ty, len, _, _) = combo_thumb(pr.bottom - pr.top, count, vis, ui.combo_scroll.max(0) as usize, d);
                        let off = y - sc(COMBO_SHADOW_M, d) - ty;
                        let grab = if off >= 0 && off < len { off } else { len / 2 };
                        ui_set(|u| u.combo_drag = Some(grab));
                        combo_tip_hide();
                        combo_drag_to(y);
                        combo_render(hwnd);
                    }
                }
                PopHit::Outside => combo_close(),
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            if ui_get().combo_drag.is_some() {
                ui_set(|u| u.combo_drag = None);
                combo_render(hwnd);
                return LRESULT(0);
            }
            let down = ui_get().down;
            ui_set(|u| u.down = Hit::None);
            if let (Hit::ComboItem(d), PopHit::Item(k)) = (down, popup_hit(x, y)) {
                if d == k {
                    combo_choose(k);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            combo_wheel(delta);
            if ui_get().popup == hwnd {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
                combo_hover(hwnd, pt.x, pt.y);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if ui_get().popup == hwnd {
                combo_close();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 스위치와 버튼을 원래 크기 기준으로 그린다(항목 영역 안쪽만)
unsafe fn paint_controls(hdc: HDC, ui: &Ui, cw: i32, ch: i32, dpi: u32) {
    let p = pal(ui.dark);
    let rows = rows_of(ui);
    let top = sc(head_h(rows), dpi);
    let rects = row_rects(rows, dpi, ui.scroll, cw);
    let saved = SaveDC(hdc);
    let _ = IntersectClipRect(hdc, sc(NAV_W, dpi) + 1, top, cw, ch);
    for (i, row) in rows.iter().enumerate() {
        let r = rects[i];
        if r.bottom < top || r.top > ch {
            continue;
        }
        match row {
            Row::Toggle { get, .. } => {
                let on = (*get)();
                let bg = if ui.hover == Hit::Row(i) { p.card_hot } else { p.card };
                let mut sp = pal(ui.dark);
                if !row_enabled(row) {
                    sp.accent = sp.dis;
                    sp.off = sp.dis;
                }
                draw_switch(hdc, &switch_rect(&r, dpi), on, bg, &sp, dpi);
            }
            Row::Ext { idx } => {
                let on = explorer::assoc_on(*idx);
                let bg = if ui.hover == Hit::Row(i) { p.card_hot } else { p.card };
                draw_switch(hdc, &switch_rect(&r, dpi), on, bg, &p, dpi);
            }
            Row::Number { min, max, get, edit, .. } => {
                let (mi, fi, pi) = num_rects(&r, dpi);
                let v = (*get)();
                let en = row_enabled(row);
                let fill_of = |hit: Hit, enabled: bool| {
                    let hot = enabled && en && ui.hover == hit;
                    let down = hot && ui.down == hit;
                    if down { p.btn_down } else if hot { p.btn_hot } else { p.btn }
                };
                draw_button(hdc, &mi, fill_of(Hit::Minus(i), v > *min), p.card, &p, dpi);
                draw_field(hdc, &fi, if en { p.field } else { p.card }, p.card, &p, dpi, en && *edit && ui.edit_row == Some(i));
                draw_button(hdc, &pi, fill_of(Hit::Plus(i), v < *max), p.card, &p, dpi);
            }
            Row::Key { act, .. } => {
                let hot = ui.hover == Hit::Row(i);
                let capturing = ui.cap == Some(*act);
                let fill = if capturing { p.btn_down } else if hot { p.btn_hot } else { p.btn };
                draw_button(hdc, &key_rect(&r, dpi), fill, p.card, &p, dpi);
            }
            Row::Info { .. } => {}
            Row::Size { idx, .. } => {
                let capturing = ui.cap == Some(A_SIZE1 + *idx);
                let fill = if capturing { p.btn_down } else if ui.hover == Hit::Row(i) { p.btn_hot } else { p.btn };
                draw_button(hdc, &key_rect(&r, dpi), fill, p.card, &p, dpi);
                let (mi, fi, pi) = size_num_rects(&r, dpi);
                let v = cfg().sizes[*idx];
                let fill_of = |hit: Hit, enabled: bool| {
                    let hot = enabled && ui.hover == hit;
                    if hot && ui.down == hit { p.btn_down } else if hot { p.btn_hot } else { p.btn }
                };
                draw_button(hdc, &mi, fill_of(Hit::Minus(i), v > SIZE_MIN), p.card, &p, dpi);
                draw_size_field(hdc, &fi, p.field, p.card, &p, dpi, ui.edit_row == Some(i) || ui.combo == Some(i), ui.hover == Hit::Drop(i));
                draw_button(hdc, &pi, fill_of(Hit::Plus(i), v < SIZE_MAXIMIZE), p.card, &p, dpi);
            }
            Row::Choice { opts, get, .. } => {
                let hot = ui.hover == Hit::Row(i);
                let cb = combo_rect(&r, dpi);
                let fill = if hot { p.btn_hot } else { p.btn };
                draw_combo(hdc, &cb, fill, p.card, &p, dpi, ui.combo == Some(i));
                let opts = choice_opts(opts);
                if let Some(color) = closed_swatch(opts, (*get)()) {
                    draw_swatch(hdc, &cb, color, fill, &p, dpi);
                }
            }
            Row::Button { .. } => {
                let b = btn_rect(&r, dpi);
                let hot = ui.hover == Hit::Row(i);
                let down = hot && ui.down == Hit::Row(i);
                let fill = if down { p.btn_down } else if hot { p.btn_hot } else { p.btn };
                draw_button(hdc, &b, fill, p.card, &p, dpi);
            }
            Row::Section(_) => {}
        }
    }
    let _ = RestoreDC(hdc, saved);

    if let Some(g) = sub_group(ui.tab) {
        let n = SUB_GROUPS[g].2.len();
        for i in 0..n {
            draw_sub_tab(hdc, &sub_tab_rect(i, n, dpi, cw), i == ui.sub[g], ui.hover == Hit::Sub(i), ui.dark, dpi);
        }
    }
}

/// 하위 탭 모양의 버튼(설정창 · 구성 요소 창 공용): 아웃라인 버튼
unsafe fn draw_sub_tab(hdc: HDC, r: &RECT, on: bool, hot: bool, dark: bool, dpi: u32) {
    let mut p = pal(dark);
    p.accent = if dark { rgb(75, 143, 250) } else { rgb(47, 111, 224) };
    draw_field(hdc, r, sub_tab_fill(on, hot, dark), p.bg, &p, dpi, on);
}

/// 하위 탭 버튼의 바탕색: 고른 탭, 마우스를 올린 탭, 그 밖
fn sub_tab_fill(on: bool, hot: bool, dark: bool) -> COLORREF {
    if on {
        if dark {
            rgb(35, 50, 79)
        } else {
            rgb(221, 233, 252)
        }
    } else if hot {
        pal(dark).hot
    } else {
        pal(dark).bg
    }
}

/// 하위 탭 버튼의 아이콘 + 글자를 버튼 가운데에 그린다
unsafe fn draw_sub_label(hdc: HDC, font: HFONT, name: &str, r: &RECT, color: COLORREF, fill: COLORREF, dpi: u32) {
    let flags = DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    let Some(glyph) = subicon::glyph(name) else {
        draw_text(hdc, font, name, r, color, DT_CENTER | flags);
        return;
    };
    let w16: Vec<u16> = name.encode_utf16().collect();
    let mut text = windows::Win32::Foundation::SIZE::default();
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = GetTextExtentPoint32W(hdc, &w16, &mut text);
    SelectObject(hdc, old);

    let (size, gap) = (sc(12, dpi), sc(6, dpi));
    let x = r.left + (r.right - r.left - size - gap - text.cx).max(0) / 2;
    let y = r.top + (r.bottom - r.top - size) / 2;
    let mix = |a: u32| {
        let ch = |shift: u32| (((fill.0 >> shift) & 0xFF) * (255 - a) + ((color.0 >> shift) & 0xFF) * a + 127) / 255;
        COLORREF(ch(0) | (ch(8) << 8) | (ch(16) << 16))
    };
    for (i, &a) in subicon::coverage(glyph, size).iter().enumerate() {
        if a > 0 {
            let _ = SetPixelV(hdc, x + i as i32 % size, y + i as i32 / size, mix(a as u32));
        }
    }
    draw_text(hdc, font, name, &rect(x + size + gap, r.top, r.right, r.bottom), color, DT_LEFT | flags);
}

unsafe fn paint(hwnd: HWND) {
    let ui = ui_get();
    let dpi = GetDpiForWindow(hwnd).max(96);
    paint_buffered(hwnd, |hdc, rc| {
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let big = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w * SS, h * SS);
        let old = SelectObject(big, HGDIOBJ(bmp.0));
        SKIP_TEXT.with(|f| f.set(true));
        paint_pass(big, &ui, SS, w, h, dpi);
        SKIP_TEXT.with(|f| f.set(false));
        SetStretchBltMode(hdc, HALFTONE);
        let _ = SetBrushOrgEx(hdc, 0, 0, None);
        let _ = StretchBlt(hdc, 0, 0, w, h, big, 0, 0, w * SS, h * SS, SRCCOPY);
        SelectObject(big, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(big);
        paint_controls(hdc, &ui, w, h, dpi);
        SKIP_SHAPES.with(|f| f.set(true));
        paint_pass(hdc, &ui, 1, w, h, dpi);
        SKIP_SHAPES.with(|f| f.set(false));
    });
}

// --- 마우스 처리
fn mouse_xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32)
}

unsafe fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    (rc.right - rc.left, rc.bottom - rc.top)
}

unsafe fn hit_test(hwnd: HWND, x: i32, y: i32) -> Hit {
    let dpi = GetDpiForWindow(hwnd).max(96);
    let ui = ui_get();
    if x < sc(NAV_W, dpi) {
        for i in 0..TABS.len() {
            if in_rect(&nav_item(i, dpi), x, y) {
                return Hit::Tab(i);
            }
        }
        return Hit::None;
    }
    let (cw, ch) = client_size(hwnd);
    let rows = rows_of(&ui);
    if y < sc(head_h(rows), dpi) {
        if let Some(g) = sub_group(ui.tab) {
            let n = SUB_GROUPS[g].2.len();
            if let Some(i) = (0..n).find(|&i| in_rect(&sub_tab_rect(i, n, dpi, cw), x, y)) {
                return Hit::Sub(i);
            }
        }
        return Hit::None;
    }
    if x >= cw - sc(24, dpi) {
        if let Some((ty, th, _, _, _)) = thumb_geom(rows, dpi, ch, ui.scroll) {
            return if y < ty {
                Hit::TrackUp
            } else if y >= ty + th {
                Hit::TrackDown
            } else {
                Hit::Thumb
            };
        }
    }
    let rects = row_rects(rows, dpi, ui.scroll, cw);
    for (i, r) in rects.iter().enumerate() {
        if !row_enabled(&rows[i]) {
            continue;
        }
        match &rows[i] {
            Row::Toggle { .. } | Row::Ext { .. } => {
                if in_rect(r, x, y) {
                    return Hit::Row(i);
                }
            }
            Row::Button { .. } => {
                if in_rect(&btn_rect(r, dpi), x, y) {
                    return Hit::Row(i);
                }
            }
            Row::Number { edit, .. } => {
                let (mi, fi, pi) = num_rects(r, dpi);
                if in_rect(&mi, x, y) {
                    return Hit::Minus(i);
                }
                if in_rect(&pi, x, y) {
                    return Hit::Plus(i);
                }
                if *edit && in_rect(&fi, x, y) {
                    return Hit::Field(i);
                }
            }
            Row::Choice { .. } => {
                if in_rect(&combo_rect(r, dpi), x, y) {
                    return Hit::Row(i);
                }
            }
            Row::Key { .. } => {
                if in_rect(&key_rect(r, dpi), x, y) {
                    return Hit::Row(i);
                }
            }
            Row::Size { .. } => {
                let (mi, fi, pi) = size_num_rects(r, dpi);
                if in_rect(&key_rect(r, dpi), x, y) {
                    return Hit::Row(i);
                }
                if in_rect(&mi, x, y) {
                    return Hit::Minus(i);
                }
                if in_rect(&pi, x, y) {
                    return Hit::Plus(i);
                }
                if in_rect(&size_drop_rect(&fi, dpi), x, y) {
                    return Hit::Drop(i);
                }
                if in_rect(&fi, x, y) {
                    return Hit::Field(i);
                }
            }
            Row::Info { .. } => {}
            Row::Section(_) => {}
        }
    }
    Hit::None
}

// --- 숫자 값 직접 입력: 값 칸을 누르면 그 자리에 입력 박스(EDIT)가 나타난다
thread_local! {
    static EDIT_OLD_PROC: Cell<isize> = const { Cell::new(0) };
    static EDIT_BRUSH: Cell<usize> = const { Cell::new(0) };
    static EDIT_FONT: Cell<usize> = const { Cell::new(0) };
}

unsafe extern "system" fn num_edit_proc(h: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let parent = ui_get().hwnd;
    match msg {
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if vk == VK_RETURN.0 as u32 {
                edit_end(parent, true, true);
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 as u32 {
                edit_end(parent, false, true);
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            // Enter / Esc 가 소리(삑)를 내지 않게 삼킨다
            if wparam.0 == 13 || wparam.0 == 27 {
                return LRESULT(0);
            }
        }
        _ => {}
    }
    let old = EDIT_OLD_PROC.with(|c| c.get());
    CallWindowProcW(std::mem::transmute::<isize, WNDPROC>(old), h, msg, wparam, lparam)
}

/// 값 칸 자리에 입력 박스를 만들고 글자를 모두 선택해 둔다
unsafe fn edit_begin(hwnd: HWND, i: usize) {
    edit_end(hwnd, true, false); // 다른 칸에 입력 중이었다면 먼저 확정
    let ui = ui_get();
    let rows = rows_of(&ui);
    let (text, unit, min) = match rows.get(i) {
        Some(r @ Row::Number { get, unit, min, edit: true, .. }) if row_enabled(r) => (format!("{}", get()), *unit, *min),
        Some(Row::Size { idx, .. }) => {
            ui_set(|u| u.cap = None);
            let v = cfg().sizes[*idx];
            (if v >= SIZE_MAXIMIZE || v <= SIZE_OFF { String::new() } else { v.to_string() }, "%", SIZE_MIN)
        }
        _ => return,
    };
    let dpi = GetDpiForWindow(hwnd).max(96);
    let (cw, _) = client_size(hwnd);
    let rects = row_rects(rows, dpi, ui.scroll, cw);
    let (_, fi, _) = if matches!(rows[i], Row::Size { .. }) {
        let (_, f, _) = size_num_rects(&rects[i], dpi);
        (rect(0, 0, 0, 0), size_field_inner(&f, dpi), rect(0, 0, 0, 0))
    } else {
        num_rects(&rects[i], dpi)
    };
    let font = mkfont(sc(12, dpi), 400);
    let hdc = GetDC(hwnd);
    let oldf = SelectObject(hdc, HGDIOBJ(font.0));
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut tm);
    SelectObject(hdc, oldf);
    ReleaseDC(hwnd, hdc);
    let lh = tm.tmHeight.max(1);
    let cy = (fi.top + fi.bottom) / 2;
    let hdc2 = GetDC(hwnd);
    let (nr, _) = field_parts(hdc2, font, &fi, unit, dpi);
    ReleaseDC(hwnd, hdc2);
    let (ex, ew) = (nr.left, (nr.right - nr.left).max(sc(8, dpi)));
    let hinst: HINSTANCE = GetModuleHandleW(None).map(|m| m.into()).unwrap_or_default();
    let es_num = if min >= 0 { ES_NUMBER_ } else { 0 };
    let e = match CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        &HSTRING::from(text.as_str()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_CENTER_ | ES_AUTOHSCROLL_ | es_num),
        ex,
        cy - lh / 2,
        ew,
        lh,
        hwnd,
        None,
        hinst,
        None,
    ) {
        Ok(e) => e,
        Err(_) => {
            let _ = DeleteObject(HGDIOBJ(font.0));
            return;
        }
    };
    let brush = CreateSolidBrush(pal(ui.dark).field);
    EDIT_FONT.with(|c| c.set(font.0 as usize));
    EDIT_BRUSH.with(|c| c.set(brush.0 as usize));
    SendMessageW(e, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    SendMessageW(e, EM_SETLIMITTEXT_, WPARAM(6), LPARAM(0));
    let old = SetWindowLongPtrW(e, GWLP_WNDPROC, num_edit_proc as *const () as usize as isize);
    EDIT_OLD_PROC.with(|c| c.set(old));
    ui_set(|u| {
        u.edit_row = Some(i);
        u.edit = e;
    });
    let _ = SetFocus(e);
    SendMessageW(e, EM_SETSEL_, WPARAM(0), LPARAM(-1));
    let _ = InvalidateRect(hwnd, None, false);
}

/// 입력 박스를 없앤다
unsafe fn edit_end(parent: HWND, commit: bool, refocus: bool) {
    let ui = ui_get();
    let row = match ui.edit_row {
        Some(r) => r,
        None => return,
    };
    let e = ui.edit;
    if ui.combo.is_some() {
        combo_close();
    }
    // 상태를 먼저 지워서, 아래에서 초점이 옮겨가며 들어오는 EN_KILLFOCUS 알림은 무시되게 한다
    ui_set(|u| {
        u.edit_row = None;
        u.edit = HWND::default();
    });
    let mut val: Option<i32> = None;
    if commit && IsWindow(e).as_bool() {
        let n = GetWindowTextLengthW(e).max(0) as usize;
        let mut buf = vec![0u16; n + 1];
        let got = GetWindowTextW(e, &mut buf).max(0) as usize;
        let s = String::from_utf16_lossy(&buf[..got.min(n)]);
        let digits: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
        val = digits.parse::<i32>().ok();
    }
    if refocus && IsWindow(parent).as_bool() {
        let _ = SetFocus(parent);
    }
    if IsWindow(e).as_bool() {
        let _ = DestroyWindow(e);
    }
    let f = EDIT_FONT.with(|c| c.replace(0));
    if f != 0 {
        let _ = DeleteObject(HGDIOBJ(f as *mut _));
    }
    let b = EDIT_BRUSH.with(|c| c.replace(0));
    if b != 0 {
        let _ = DeleteObject(HGDIOBJ(b as *mut _));
    }
    if let Some(v) = val {
        let rows = rows_of(&ui);
        match rows.get(row) {
            Some(Row::Number { min, max, set, .. }) => (*set)(v.clamp(*min, *max)),
            Some(Row::Size { idx, .. }) => {
                let i = *idx;
                apply(|c| c.sizes[i] = v.clamp(SIZE_MIN, SIZE_MAX));
            }
            _ => {}
        }
    }
    if IsWindow(parent).as_bool() {
        let _ = InvalidateRect(parent, None, false);
    }
}

/// 화면 크기 줄의 목록(최대화 등)을 펼친다
unsafe fn size_combo_open(hwnd: HWND, i: usize) {
    let ui = ui_get();
    if let Some(Row::Size { idx, .. }) = rows_of(&ui).get(i) {
        let v = cfg().sizes[*idx];
        let pos = SIZE_COMBO_VALS.iter().position(|x| *x == v);
        combo_open(hwnd, i, pos.unwrap_or(0));
        if pos.is_none() {
            ui_set(|u| u.combo_hot = -1);
        }
    }
}

unsafe fn activate(hwnd: HWND, hit: Hit) {
    let ui = ui_get();
    match hit {
        Hit::Tab(i) => {
            if i < TABS.len() {
                if TABS[i].name == "탐색기 연동" {
                    explorer::refresh_all(); // 탭을 열 때마다 지금 Windows 의 기본 앱 / 메뉴 상태를 다시 읽는다
                }
                ui_set(|u| {
                    u.tab = i;
                    u.scroll = 0;
                    u.cap = None;
                });
            }
        }
        Hit::Sub(i) => {
            ui_set(|u| {
                if let Some(g) = sub_group(u.tab) {
                    u.sub[g] = i;
                }
                u.scroll = 0;
                u.cap = None;
            });
            let _ = InvalidateRect(hwnd, None, false);
        }
        Hit::Row(i) => {
            let rows = rows_of(&ui);
            match &rows[i] {
                Row::Toggle { get, set, .. } => {
                    let (g, s) = (*get, *set);
                    s(!g());
                }
                Row::Ext { idx } => {
                    explorer::assoc_toggle(hwnd, *idx);
                    let _ = InvalidateRect(hwnd, None, false);
                }
                Row::Button { run, .. } => {
                    let r = *run;
                    r(hwnd);
                    let _ = InvalidateRect(hwnd, None, false);
                }
                Row::Key { act, .. } => {
                    ui_set(|u| u.cap = Some(*act));
                    let _ = SetFocus(hwnd);
                }
                Row::Size { idx, .. } => {
                    let act = A_SIZE1 + *idx;
                    ui_set(|u| u.cap = Some(act));
                    let _ = SetFocus(hwnd);
                }
                Row::Info { .. } => {}
                Row::Choice { opts, get, .. } => {
                    if is_audio_opts(opts) {
                        audio_dev_refresh();
                    }
                    let cur = (*get)().min(choice_opts(opts).len().saturating_sub(1));
                    combo_open(hwnd, i, cur);
                }
                Row::Number { .. } | Row::Section(_) => {}
            }
        }
        Hit::Minus(i) | Hit::Plus(i) => {
            let rows = rows_of(&ui);
            if let Row::Number { min, max, step, get, set, .. } = &rows[i] {
                let cur = (*get)();
                let nv = if matches!(hit, Hit::Minus(_)) { cur - *step } else { cur + *step };
                (*set)(nv.clamp(*min, *max));
            } else if let Row::Size { idx, .. } = &rows[i] {
                let (idx, cur) = (*idx, cfg().sizes[*idx]);
                let nv = if matches!(hit, Hit::Minus(_)) {
                    if cur <= SIZE_OFF { SIZE_OFF } else if cur >= SIZE_MAXIMIZE { SIZE_MAX } else { (cur - SIZE_STEP).max(SIZE_MIN) }
                } else if cur <= SIZE_OFF {
                    SIZE_MIN
                } else if cur >= SIZE_MAX {
                    SIZE_MAXIMIZE
                } else {
                    (cur + SIZE_STEP).min(SIZE_MAX)
                };
                apply(|c| c.sizes[idx] = nv);
            }
        }
        Hit::Field(i) => {
            edit_begin(hwnd, i);
        }
        Hit::Drop(i) => size_combo_open(hwnd, i),
        Hit::ComboItem(k) => combo_choose(k),
        Hit::None | Hit::Thumb | Hit::TrackUp | Hit::TrackDown => {}
    }
}

/// −/+ 버튼을 누르고 있을 때의 반복: 타이머 번호, 처음 기다리는 시간, 반복 간격(밀리초)
const STEP_TIMER: usize = 1;
const STEP_DELAY_MS: u32 = 400;
const STEP_REPEAT_MS: u32 = 60;

/// −/+ 버튼이 바꾸는 값(반복 중 끝값에 닿았는지 확인한다)
fn step_value(hit: Hit) -> Option<i32> {
    let (Hit::Minus(i) | Hit::Plus(i)) = hit else { return None };
    match rows_of(&ui_get()).get(i) {
        Some(Row::Number { get, .. }) => Some((*get)()),
        Some(Row::Size { idx, .. }) => Some(cfg().sizes[*idx]),
        _ => None,
    }
}

unsafe fn apply_dark_title(hwnd: HWND, dark: bool) {
    let v: i32 = dark as i32;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const i32 as *const std::ffi::c_void, 4);
    // 타이틀 바를 창 바탕과 같은 색으로 칠한다(Windows 11 부터)
    let bg = pal(dark).bg;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &bg as *const COLORREF as *const std::ffi::c_void, 4);
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_OPEN_COMPONENTS => {
            compwin::open(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lparam);
            if let Some((sy, s0)) = ui_get().drag {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let (_, ch) = client_size(hwnd);
                let ui = ui_get();
                let rows = rows_of(&ui);
                if let Some((_, th, maxs, _, view_h)) = thumb_geom(rows, dpi, ch, ui.scroll) {
                    let range = (view_h - th).max(1) as i64;
                    let ns = (s0 as i64 + (y - sy) as i64 * maxs as i64 / range).clamp(0, maxs as i64) as i32;
                    if ns != ui.scroll {
                        ui_set(|u| u.scroll = ns);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
                return LRESULT(0);
            }
            let hit = hit_test(hwnd, x, y);
            let ui = ui_get();
            if !ui.tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                ui_set(|u| u.tracking = true);
            }
            if hit != ui.hover {
                ui_set(|u| u.hover = hit);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            if ui_get().combo.is_some() {
                combo_close();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER if wparam.0 == STEP_TIMER => {
            let down = ui_get().down;
            if !matches!(down, Hit::Minus(_) | Hit::Plus(_)) {
                let _ = KillTimer(hwnd, STEP_TIMER);
                return LRESULT(0);
            }
            SetTimer(hwnd, STEP_TIMER, STEP_REPEAT_MS, None);
            // 버튼 밖으로 벗어나면 멈추고, 다시 올리면 이어서 반복한다
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = ScreenToClient(hwnd, &mut pt);
            if hit_test(hwnd, pt.x, pt.y) == down {
                let before = step_value(down);
                activate(hwnd, down);
                if step_value(down) == before {
                    let _ = KillTimer(hwnd, STEP_TIMER);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let _ = KillTimer(hwnd, STEP_TIMER);
            ui_set(|u| {
                u.drag = None;
                u.down = Hit::None;
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            ui_set(|u| {
                u.tracking = false;
                u.hover = Hit::None;
            });
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_COMMAND => {
            if ((wparam.0 >> 16) & 0xFFFF) as u32 == EN_KILLFOCUS_ && lparam.0 != 0 && HWND(lparam.0 as *mut _) == ui_get().edit {
                edit_end(hwnd, true, false);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLOREDIT => {
            let ui = ui_get();
            if lparam.0 != 0 && HWND(lparam.0 as *mut _) == ui.edit {
                let p = pal(ui.dark);
                let hdc = HDC(wparam.0 as *mut _);
                SetTextColor(hdc, p.text);
                SetBkColor(hdc, p.field);
                let b = EDIT_BRUSH.with(|c| c.get());
                if b != 0 {
                    return LRESULT(b as isize);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            edit_end(hwnd, true, true);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lparam);
            edit_end(hwnd, true, true);
            let hit = hit_test(hwnd, x, y);
            if ui_get().combo.is_some() {
                combo_close();
                return LRESULT(0);
            }
            match hit {
                Hit::Thumb => {
                    ui_set(|u| {
                        u.drag = Some((y, u.scroll));
                        u.down = Hit::Thumb;
                        u.cap = None;
                    });
                    SetCapture(hwnd);
                    let _ = InvalidateRect(hwnd, None, false);
                    return LRESULT(0);
                }
                Hit::TrackUp | Hit::TrackDown => {
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    let (_, ch) = client_size(hwnd);
                    let ui = ui_get();
                    let rows = rows_of(&ui);
                    if let Some((_, _, maxs, _, view_h)) = thumb_geom(rows, dpi, ch, ui.scroll) {
                        let page = (view_h - sc(40, dpi)).max(1);
                        let ns = (if hit == Hit::TrackUp { ui.scroll - page } else { ui.scroll + page }).clamp(0, maxs);
                        ui_set(|u| {
                            u.scroll = ns;
                            u.cap = None;
                        });
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
            ui_set(|u| {
                u.down = hit;
                u.cap = None;
            });
            if hit != Hit::None {
                SetCapture(hwnd);
            }
            if matches!(hit, Hit::Minus(_) | Hit::Plus(_)) {
                activate(hwnd, hit);
                SetTimer(hwnd, STEP_TIMER, STEP_DELAY_MS, None);
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lparam);
            let down = ui_get().down;
            let _ = ReleaseCapture();
            let hit = hit_test(hwnd, x, y);
            ui_set(|u| {
                u.down = Hit::None;
                u.drag = None;
                u.hover = hit;
            });
            if hit != Hit::None && hit == down && !matches!(hit, Hit::Minus(_) | Hit::Plus(_)) {
                activate(hwnd, hit);
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let dpi = GetDpiForWindow(hwnd).max(96);
            let (_, ch) = client_size(hwnd);
            edit_end(hwnd, true, true); // 스크롤하면 칸 위치가 바뀌므로 입력 중인 값은 먼저 확정
            let ui = ui_get();
            // 선택 상자 목록이 펼쳐져 있으면 휠은 목록만 움직인다(넘치지 않으면 목록을 접는다)
            if ui.combo.is_some() {
                combo_wheel(delta);
                return LRESULT(0);
            }
            let rows = rows_of(&ui);
            let maxs = max_scroll(rows, dpi, ch);
            let ns = (ui.scroll - delta * sc(56, dpi) / 120).clamp(0, maxs);
            if ns != ui.scroll {
                ui_set(|u| u.scroll = ns);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_SYSKEYDOWN if ui_get().cap.is_some() && wparam.0 != VK_F4.0 as usize => SendMessageW(hwnd, WM_KEYDOWN, wparam, lparam),
        WM_SYSCHAR if wparam.0 != ' ' as usize => LRESULT(0),
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let uic = ui_get();
            if uic.combo.is_some() {
                if let Some((_, _, count, vis)) = combo_geo(&uic) {
                    let cnt = count as i32;
                    let (mut hot, mut scroll) = (uic.combo_hot, uic.combo_scroll);
                    if vk == VK_ESCAPE.0 as u32 {
                        combo_close();
                        return LRESULT(0);
                    }
                    if vk == VK_RETURN.0 as u32 || vk == VK_SPACE.0 as u32 {
                        if hot >= 0 {
                            combo_choose(hot as usize);
                        } else {
                            combo_close();
                        }
                        return LRESULT(0);
                    }
                    if vk == VK_UP.0 as u32 {
                        hot = if hot < 0 { 0 } else { (hot - 1).max(0) };
                    } else if vk == VK_DOWN.0 as u32 {
                        hot = (hot + 1).min(cnt - 1);
                    } else if vk == VK_HOME.0 as u32 {
                        hot = 0;
                    } else if vk == VK_END.0 as u32 {
                        hot = cnt - 1;
                    }
                    if hot >= 0 {
                        let v = vis as i32;
                        if hot < scroll {
                            scroll = hot;
                        } else if hot >= scroll + v {
                            scroll = hot - v + 1;
                        }
                    }
                    scroll = scroll.clamp(0, (cnt - vis as i32).max(0));
                    ui_set(|u| {
                        u.combo_hot = hot;
                        u.combo_scroll = scroll;
                    });
                    combo_tip_hide();
                    combo_repaint();
                    return LRESULT(0);
                }
            }
            if let Some(act) = ui_get().cap {
                // 단축키 입력 중: Esc 취소, Delete 해제, 보조키만 누르면 기다림
                if vk == VK_ESCAPE.0 as u32 {
                    ui_set(|u| u.cap = None);
                } else if is_modifier_vk(vk) {
                } else if vk == VK_DELETE.0 as u32 {
                    ui_set(|u| u.cap = None);
                    assign_key(hwnd, act, 0, false);
                } else {
                    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                    let alt = if GetKeyState(VK_MENU.0 as i32) < 0 { KEY_ALT } else { 0 };
                    ui_set(|u| u.cap = None);
                    assign_key(hwnd, act, norm_vk(vk as u16) | alt, ctrl);
                }
                let _ = InvalidateRect(hwnd, None, false);
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 as u32 {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            edit_end(hwnd, true, true);
            let d = app_dark();
            ui_set(|u| u.dark = d);
            apply_dark_title(hwnd, d);
            let _ = InvalidateRect(hwnd, None, false);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DPICHANGED => {
            edit_end(hwnd, true, true);
            let r = *(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            combo_close();
            ui_set(|u| u.scroll = 0);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_DESTROY => {
            edit_end(hwnd, true, false);
            combo_close();
            ui_set(|u| {
                u.hwnd = HWND::default();
                u.tracking = false;
                u.hover = Hit::None;
                u.down = Hit::None;
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// --- 열기
pub unsafe fn open(main: HWND) {
    let cur = ui_get();
    if !cur.hwnd.0.is_null() && IsWindow(cur.hwnd).as_bool() {
        let _ = ShowWindow(cur.hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(cur.hwnd);
        return;
    }
    let hinst: HINSTANCE = match GetModuleHandleW(None) {
        Ok(h) => h.into(),
        Err(_) => return,
    };
    let icon = LoadIconW(hinst, PCWSTR(1usize as *const u16)).unwrap_or_default();
    register(hinst, w!("MpvPlayerSettings"), Some(settings_proc), WNDCLASS_STYLES(0), true, HBRUSH::default(), icon);

    let dpi = GetDpiForWindow(main).max(96);
    let s = get();
    // WS_CLIPCHILDREN: 값 입력 박스(자식 창) 위로 설정창이 다시 칠해지지 않게 한다
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let ex = if s.topmost || s.fullscreen { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let mut rc = rect(0, 0, sc(CLIENT_W, dpi), sc(CLIENT_H, dpi));
    let _ = AdjustWindowRectExForDpi(&mut rc, style, false, ex, dpi);
    let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);

    // 메인 창 가운데에 띄우되 화면 작업 영역을 벗어나지 않게 한다
    let mut mr = RECT::default();
    let _ = GetWindowRect(main, &mut mr);
    let mut x = mr.left + ((mr.right - mr.left) - ww) / 2;
    let mut y = mr.top + ((mr.bottom - mr.top) - wh) / 2;
    let mon = MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        let wk = mi.rcWork;
        x = x.min(wk.right - ww).max(wk.left);
        y = y.min(wk.bottom - wh).max(wk.top);
    }

    let dark = app_dark();
    ui_set(|u| {
        u.main = main;
        u.tab = 0;
        u.scroll = 0;
        u.hover = Hit::None;
        u.down = Hit::None;
        u.tracking = false;
        u.dark = dark;
        u.edit_row = None;
        u.edit = HWND::default();
    });
    let hwnd = match CreateWindowExW(ex, w!("MpvPlayerSettings"), w!("MD 플레이어 설정"), style, x, y, ww, wh, HWND::default(), None, hinst, None) {
        Ok(h) => h,
        Err(_) => return,
    };
    ui_set(|u| u.hwnd = hwnd);
    apply_dark_title(hwnd, dark);
    show_without_flash(hwnd);
}

/// 처음 그리기 전의 창은 흰 바탕으로 보여 번쩍인다
unsafe fn show_without_flash(hwnd: HWND) {
    set_dwm_transitions_off(hwnd, true);
    settings_cloak(hwnd, true);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = UpdateWindow(hwnd);
    let _ = DwmFlush();
    settings_cloak(hwnd, false);
    set_dwm_transitions_off(hwnd, false);
}

unsafe fn settings_cloak(hwnd: HWND, on: bool) {
    let v: i32 = on as i32;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const i32 as *const std::ffi::c_void, 4);
}
