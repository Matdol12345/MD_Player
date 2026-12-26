//! 영상의 소리를 자막(SRT)으로 자동 생성한다

use std::cell::RefCell;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::GetShortPathNameW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::comp::{self, Item, Kind, ITEMS};
use crate::t2;
use crate::{exe_dir, ini_string, mpv_cmd, osd, same_path, with_mpv_r, CUR_PATH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

/// 인식 언어: 자동 감지, 자주 쓰는 네 가지, 그 아래는 Whisper 가 지원하는 나머지(가나다순)
pub const LANGS: &[(&str, &str)] = &[
    ("auto", "자동 감지"), ("ko", "한국어"), ("en", "영어"), ("ja", "일본어"),
    ("zh", "중국어"), ("gl", "갈리시아어"), ("yue", "광둥어"), ("gu", "구자라트어"),
    ("el", "그리스어"), ("nl", "네덜란드어"), ("ne", "네팔어"), ("no", "노르웨이어"),
    ("nn", "노르웨이어(뉘노르스크)"), ("da", "덴마크어"), ("de", "독일어"), ("lo", "라오어"),
    ("lv", "라트비아어"), ("la", "라틴어"), ("ru", "러시아어"), ("ro", "루마니아어"),
    ("lb", "룩셈부르크어"), ("lt", "리투아니아어"), ("ln", "링갈라어"), ("mr", "마라티어"),
    ("mi", "마오리어"), ("mk", "마케도니아어"), ("mg", "말라가시어"), ("ml", "말라얄람어"),
    ("ms", "말레이어"), ("mt", "몰타어"), ("mn", "몽골어"), ("eu", "바스크어"),
    ("ba", "바시키르어"), ("my", "버마어"), ("vi", "베트남어"), ("be", "벨라루스어"),
    ("bn", "벵골어"), ("bs", "보스니아어"), ("bg", "불가리아어"), ("br", "브르타뉴어"),
    ("sa", "산스크리트어"), ("sr", "세르비아어"), ("so", "소말리아어"), ("sn", "쇼나어"),
    ("su", "순다어"), ("sw", "스와힐리어"), ("sv", "스웨덴어"), ("es", "스페인어"),
    ("sk", "슬로바키아어"), ("sl", "슬로베니아어"), ("sd", "신디어"), ("si", "싱할라어"),
    ("ar", "아랍어"), ("hy", "아르메니아어"), ("as", "아삼어"), ("is", "아이슬란드어"),
    ("ht", "아이티 크리올어"), ("az", "아제르바이잔어"), ("af", "아프리칸스어"), ("sq", "알바니아어"),
    ("am", "암하라어"), ("et", "에스토니아어"), ("oc", "오크어"), ("yo", "요루바어"),
    ("ur", "우르두어"), ("uz", "우즈베크어"), ("uk", "우크라이나어"), ("cy", "웨일스어"),
    ("yi", "이디시어"), ("it", "이탈리아어"), ("id", "인도네시아어"), ("jw", "자바어"),
    ("ka", "조지아어"), ("cs", "체코어"), ("kk", "카자흐어"), ("ca", "카탈루냐어"),
    ("kn", "칸나다어"), ("hr", "크로아티아어"), ("km", "크메르어"), ("tl", "타갈로그어"),
    ("ta", "타밀어"), ("tg", "타지크어"), ("tt", "타타르어"), ("th", "태국어"),
    ("te", "텔루구어"), ("tk", "투르크멘어"), ("tr", "튀르키예어"), ("bo", "티베트어"),
    ("ps", "파슈토어"), ("pa", "펀자브어"), ("fo", "페로어"), ("fa", "페르시아어"),
    ("pt", "포르투갈어"), ("pl", "폴란드어"), ("fr", "프랑스어"), ("fi", "핀란드어"),
    ("haw", "하와이어"), ("ha", "하우사어"), ("hu", "헝가리어"), ("he", "히브리어"),
    ("hi", "힌디어"),
];

const fn lang_labels() -> [&'static str; LANGS.len()] {
    let mut out = [""; LANGS.len()];
    let mut i = 0;
    while i < LANGS.len() {
        out[i] = LANGS[i].1;
        i += 1;
    }
    out
}

/// 설정창 선택 상자용 이름 목록(LANGS 와 같은 순서)
pub static LANG_LABELS: [&str; LANGS.len()] = lang_labels();

/// 사용 방식(설정창 선택 상자의 순서)
pub const MODE_OFF: u8 = 0;
pub const MODE_MANUAL: u8 = 1;
pub const MODE_AUTO: u8 = 2;

/// 파일을 연 뒤 자막이 있는지 판단하기까지 기다리는 시간(트랙과 외부 자막이 다 붙을 때까지)
const AUTO_WAIT_MS: u128 = 1500;
/// 이 시간이 지나도 영상이 열리지 않으면 자동 생성을 포기한다
const AUTO_GIVE_UP_MS: u128 = 60_000;

// --- 설정 (MD_Player.ini의 whisper_* 키)

#[derive(Clone)]
pub struct Settings {
    pub mode: u8, // MODE_OFF / MODE_MANUAL / MODE_AUTO
    pub model: String, // 모델 파일 이름(비어 있으면 자동 선택)
    pub lang: String, // auto / ko / en
    pub live: bool, // 실시간 표시
    pub vad: bool, // 무음 구간 감지(VAD 모델이 있을 때만 적용)
    pub args: String, // whisper-cli에 덧붙일 인자(직접 편집용)
    pub ffmpeg: String, // ffmpeg.exe 경로 직접 지정(직접 편집용)
    pub whisper: String, // whisper-cli.exe 경로 직접 지정(직접 편집용)
    pub engine: String, // 쓸 엔진 폴더(cuda12 ...)
    pub t2: bool, // 인식 엔진: false = Whisper, true = Transcribe
    pub t2_engine: String, // Transcribe 엔진 폴더(cuda ...)
    pub t2_model: String, // Transcribe 모델 파일 이름
    pub t2_path: String, // crispasr.exe 경로 직접 지정
}

impl Settings {
    fn new() -> Settings {
        Settings { mode: MODE_MANUAL, model: String::new(), lang: String::from("auto"), live: false, vad: true, args: String::new(), ffmpeg: String::new(), whisper: String::new(), engine: String::new(), t2: true, t2_engine: String::new(), t2_model: String::new(), t2_path: String::new() }
    }
}

thread_local! {
    static SET: RefCell<Settings> = RefCell::new(Settings::new());
    static LAST_SUFFIX: RefCell<String> = RefCell::new(String::new());
    /// 자동 생성을 할지 판단을 기다리는 파일과, 기다리기 시작한 때
    static AUTO_PENDING: RefCell<Option<(String, Instant)>> = RefCell::new(None);
}

pub fn settings() -> Settings {
    SET.with(|s| s.borrow().clone())
}

fn update(f: impl FnOnce(&mut Settings)) {
    SET.with(|s| f(&mut s.borrow_mut()));
}

pub fn load_settings() {
    let mut s = Settings::new();
    if let Some(v) = ini_string("whisper_mode").and_then(|v| v.trim().parse::<u8>().ok()) {
        if v <= MODE_AUTO {
            s.mode = v;
        }
    }
    if let Some(v) = ini_string("whisper_model") {
        s.model = v;
    }
    if let Some(v) = ini_string("whisper_lang") {
        if LANGS.iter().any(|(c, _)| *c == v) {
            s.lang = v;
        }
    }
    if let Some(v) = ini_string("whisper_live") {
        s.live = v == "1";
    }
    if let Some(v) = ini_string("whisper_vad") {
        s.vad = v != "0";
    }
    if let Some(v) = ini_string("whisper_args") {
        s.args = v;
    }
    if let Some(v) = ini_string("ffmpeg_path") {
        s.ffmpeg = v;
    }
    if let Some(v) = ini_string("whisper_path") {
        s.whisper = v;
    }
    if let Some(v) = ini_string("whisper_engine") {
        if ENGINES.contains(&v.as_str()) {
            s.engine = v;
        }
    }
    if let Some(v) = ini_string("sub_engine") {
        s.t2 = v == "transcribe2";
    }
    if let Some(v) = ini_string("t2_engine") {
        s.t2_engine = v;
    }
    if let Some(v) = ini_string("crispasr_path") {
        s.t2_path = v;
    }
    if let Some(v) = ini_string("t2_model") {
        s.t2_model = v;
    }
    fix_lang(&mut s);
    SET.with(|x| *x.borrow_mut() = s);
}

/// save_cfg()가 ini를 다시 쓸 때 덧붙이는 줄들
pub fn ini_lines() -> String {
    let s = settings();
    let mut t = String::new();
    if !s.model.is_empty() {
        t += &format!("whisper_model={}\n", s.model);
    }
    t += &format!("whisper_mode={}\n", s.mode);
    t += &format!("whisper_lang={}\n", s.lang);
    t += &format!("whisper_vad={}\n", s.vad as u8);
    t += &format!("whisper_live={}\n", s.live as u8);
    if !s.args.is_empty() {
        t += &format!("whisper_args={}\n", s.args);
    }
    if !s.ffmpeg.is_empty() {
        t += &format!("ffmpeg_path={}\n", s.ffmpeg);
    }
    if !s.whisper.is_empty() {
        t += &format!("whisper_path={}\n", s.whisper);
    }
    if !s.engine.is_empty() {
        t += &format!("whisper_engine={}\n", s.engine);
    }
    t += &format!("sub_engine={}\n", if s.t2 { "transcribe2" } else { "whisper" });
    if !s.t2_path.is_empty() {
        t += &format!("crispasr_path={}\n", s.t2_path);
    }
    if !s.t2_engine.is_empty() {
        t += &format!("t2_engine={}\n", s.t2_engine);
    }
    if !s.t2_model.is_empty() {
        t += &format!("t2_model={}\n", s.t2_model);
    }
    t
}

/// 사용 안 함이 아닌가
pub fn enabled() -> bool {
    settings().mode != MODE_OFF
}

/// 설정창용: 사용 방식 바꾸기
pub fn set_mode(mode: u8) {
    let mode = mode.min(MODE_AUTO);
    if settings().mode == mode {
        return;
    }
    update(|s| s.mode = mode);
    AUTO_PENDING.with(|p| p.borrow_mut().take());
    if mode == MODE_OFF {
        cancel();
    } else if mode == MODE_AUTO {
        let cur = CUR_PATH.with(|c| c.borrow().clone());
        on_new_file(&cur);
    }
}

pub fn set_model(file: &str) {
    update(|s| s.model = file.to_string());
    osd(&format!("자막 생성 모델: {file}"));
}

/// 설정창용: whisper-cli 에 덧붙일 추가 인수
pub fn set_args(a: &str) {
    update(|s| s.args = a.trim().to_string());
}

/// 설정창용: 모델을 자동 선택으로 되돌린다
pub fn set_model_auto() {
    update(|s| s.model.clear());
    osd("자막 생성 모델: 자동 선택");
}

/// 지금 인식 엔진에서 고를 수 있는 언어의 번호(LANGS 순서)
pub fn lang_list() -> Vec<usize> {
    let t2 = settings().t2;
    (0..LANGS.len()).filter(|&i| !t2 || t2::supports(LANGS[i].0)).collect()
}

/// Transcribe 가 지원하지 않는 언어가 골라져 있으면 "자동 감지"로 되돌린다(목록에 없는 값이 남지 않게)
fn fix_lang(s: &mut Settings) {
    if s.t2 && !t2::supports(&s.lang) {
        s.lang = String::from("auto");
    }
}

/// 설정창용: 지금 선택된 인식 언어의 번호(LANGS 순서)
pub fn lang_index() -> usize {
    let l = settings().lang;
    LANGS.iter().position(|(c, _)| *c == l).unwrap_or(0)
}

/// 설정창용: 실시간 표시 켜고 끄기(다음에 시작하는 작업부터)
pub fn set_live(on: bool) {
    update(|s| s.live = on);
}

/// 설정창용: 무음 구간 감지(VAD) 켜고 끄기(알림 없음)
pub fn set_vad(on: bool) {
    update(|s| s.vad = on);
}

/// 설정창용: ffmpeg.exe / whisper-cli.exe 경로 지정(빈 문자열이면 자동 찾기)
pub fn set_tool_path(ffmpeg: bool, path: &str) {
    update(|s| {
        if ffmpeg {
            s.ffmpeg = path.to_string();
        } else {
            s.whisper = path.to_string();
        }
    });
}

/// 설정창용: crispasr.exe 경로 지정(빈 문자열이면 받은 엔진을 쓴다)
pub fn set_t2_path(path: &str) {
    update(|s| s.t2_path = path.to_string());
}

/// Transcribe 에서 쓸 실행기: 직접 지정한 파일이 있으면 그것, 아니면 받은 엔진
pub fn t2_engine_path() -> Option<PathBuf> {
    let custom = settings().t2_path;
    if !custom.is_empty() && Path::new(&custom).is_file() {
        return Some(PathBuf::from(custom));
    }
    t2_selected(Kind::T2Engine).map(comp::target)
}

/// 구성 요소 창: 쓸 엔진을 고른다
pub fn set_engine(kind: &str) {
    update(|s| {
        s.engine = kind.to_string();
        s.whisper.clear();
    });
}

/// Transcribe 에서 쓸 엔진이나 모델: 고른 것이 설치되어 있으면 그것, 아니면 설치된 것 가운데 목록의 첫 번째
pub fn t2_selected(kind: Kind) -> Option<&'static Item> {
    let set = settings();
    let chosen = if kind == Kind::T2Engine { set.t2_engine } else { set.t2_model };
    let installed = || ITEMS.iter().filter(move |x| x.kind == kind && comp::installed(x));
    installed().find(|x| x.key == chosen).or_else(|| installed().next())
}

/// 설정창용: Transcribe 모델을 자동 선택(설치된 것 가운데 첫 번째)으로 되돌린다
pub fn set_t2_model_auto() {
    update(|s| s.t2_model.clear());
    osd("Transcribe 모델: 자동 선택");
}

/// 설정창용: 인식 엔진 바꾸기(다음에 시작하는 작업부터)
pub fn set_recog(t2: bool) {
    update(|s| {
        s.t2 = t2;
        fix_lang(s);
    });
    osd(&format!("자막 인식 엔진: {}", engine_name(t2)));
}

pub fn engine_name(t2: bool) -> &'static str {
    if t2 { "Transcribe" } else { "Whisper" }
}

/// 지금 고른 인식 엔진으로 만들 때 없는 파일
pub fn missing() -> Vec<&'static str> {
    missing_for(settings().t2)
}

fn missing_for(t2: bool) -> Vec<&'static str> {
    let mut m = Vec::new();
    if ffmpeg_path().is_none() {
        m.push("ffmpeg.exe");
    }
    if t2 {
        if t2_engine_path().is_none() {
            m.push("CrispASR 엔진");
        }
        if t2_selected(Kind::T2Model).is_none() {
            m.push("Transcribe 모델");
        }
    } else {
        if whisper_path().is_none() {
            m.push("whisper-cli.exe");
        }
        if selected_file().is_none() {
            m.push("모델 파일 (ggml-*.bin)");
        }
    }
    m
}

/// 구성 요소 창: Transcribe 엔진·모델을 고른다
pub fn set_t2(it: &Item) {
    match it.kind {
        Kind::T2Engine => update(|s| {
            s.t2_engine = it.key.to_string();
            s.t2_path.clear();
        }),
        Kind::T2Model => update(|s| s.t2_model = it.key.to_string()),
        _ => return,
    }
    osd(&format!("Transcribe: {}", it.name));
}

/// 설정창용: 모델·언어·VAD·프로그램 경로를 기본값으로(추가 인수는 직접 적은 것이라 유지)
pub fn reset_settings() {
    update(|s| {
        let args = std::mem::take(&mut s.args);
        *s = Settings::new();
        s.args = args;
    });
}

pub fn set_lang(idx: usize) {
    if let Some((code, label)) = LANGS.get(idx) {
        update(|s| s.lang = code.to_string());
        osd(&format!("자막 생성 언어: {label}"));
    }
}

#[allow(dead_code)]
pub fn toggle_vad() {
    let on = !settings().vad;
    update(|s| s.vad = on);
    if on && find_vad_model().is_none() {
        osd("VAD: 켬 (VAD 모델 ggml-silero-*.bin 이 없어 적용되지 않음)");
    } else {
        osd(if on { "VAD(무음 구간 감지): 켬" } else { "VAD(무음 구간 감지): 끔" });
    }
}

// --- 외부 파일 찾기: ffmpeg.exe, whisper-cli.exe, 모델

fn find_tool(exe_name: &str, user: &str, subdirs: &[&str]) -> Option<PathBuf> {
    if !user.is_empty() {
        let p = PathBuf::from(user);
        if p.is_file() {
            return Some(p);
        }
    }
    let d = exe_dir();
    for s in subdirs {
        let c = if s.is_empty() { d.join(exe_name) } else { d.join(s).join(exe_name) };
        if c.is_file() {
            return Some(c);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let c = dir.join(exe_name);
            if c.is_file() {
                return Some(c);
            }
        }
    }
    None
}

pub fn ffmpeg_path() -> Option<PathBuf> {
    find_tool("ffmpeg.exe", &settings().ffmpeg, &["whisper\\ffmpeg", "", "tools", "ffmpeg", "ffmpeg\\bin", "bin"])
}

/// 엔진 폴더 이름(자동으로 고를 때의 우선순위)
const ENGINES: [&str; 4] = ["cuda12", "cuda11", "blas", "cpu"];

pub fn whisper_path() -> Option<PathBuf> {
    let set = settings();
    // 고른 엔진을 먼저, 그다음 NVIDIA(CUDA)용, CPU용
    let mut dirs: Vec<String> = Vec::new();
    for k in std::iter::once(set.engine.as_str()).chain(ENGINES) {
        if !k.is_empty() {
            dirs.push(format!("whisper\\engine\\{k}"));
        }
    }
    let mut refs: Vec<&str> = dirs.iter().map(String::as_str).collect();
    refs.extend(["", "tools", "whisper", "whisper\\Release", "Release", "bin"]);
    find_tool("whisper-cli.exe", &set.whisper, &refs)
}

fn model_dirs() -> Vec<PathBuf> {
    let d = exe_dir();
    vec![d.join("whisper").join("models"), d.join("models"), d.join("whisper"), d.join("tools").join("models"), d]
}

pub struct ModelInfo {
    pub file: String,
    pub path: PathBuf,
    pub mb: u64,
}

fn scan_ggml() -> Vec<ModelInfo> {
    let mut out: Vec<ModelInfo> = Vec::new();
    for dir in model_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let low = name.to_ascii_lowercase();
            if !(low.starts_with("ggml-") && low.ends_with(".bin")) {
                continue;
            }
            if out.iter().any(|m| m.file.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let mb = e.metadata().map(|m| m.len() / (1024 * 1024)).unwrap_or(0);
            out.push(ModelInfo { file: name, path: e.path(), mb });
        }
    }
    out.sort_by(|a, b| a.file.to_ascii_lowercase().cmp(&b.file.to_ascii_lowercase()));
    out
}

/// 음성 인식 모델 목록(VAD 모델은 제외)
pub fn list_models() -> Vec<ModelInfo> {
    scan_ggml().into_iter().filter(|m| !m.file.to_ascii_lowercase().contains("silero")).collect()
}

fn find_vad_model() -> Option<PathBuf> {
    scan_ggml().into_iter().find(|m| m.file.to_ascii_lowercase().contains("silero")).map(|m| m.path)
}

pub fn vad_available() -> bool {
    find_vad_model().is_some()
}

/// 선택한 모델이 있으면 그것, 없으면 정확도/속도 균형이 좋은 순서로 자동 선택
fn pick_model(models: &[ModelInfo], chosen: &str) -> Option<usize> {
    if !chosen.is_empty() {
        if let Some(i) = models.iter().position(|m| m.file.eq_ignore_ascii_case(chosen)) {
            return Some(i);
        }
    }
    for key in ["large-v3-turbo", "large-v3", "medium", "small", "base", "tiny"] {
        if let Some(i) = models.iter().position(|m| m.file.to_ascii_lowercase().contains(key)) {
            return Some(i);
        }
    }
    if models.is_empty() { None } else { Some(0) }
}

pub fn selected_file() -> Option<String> {
    let models = list_models();
    pick_model(&models, &settings().model).map(|i| models[i].file.clone())
}

// --- 저장 위치

fn stem_of(video: &str) -> String {
    Path::new(video).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| String::from("subtitle"))
}

/// 영상 옆에 저장하는 파일
fn srt_target(video: &str) -> PathBuf {
    Path::new(video).with_file_name(format!("{}.ai.srt", stem_of(video)))
}

/// 영상 폴더에 쓸 수 없을 때(읽기 전용 등) 쓰는 대체 위치
fn srt_fallback(video: &str) -> PathBuf {
    exe_dir().join("subs").join(format!("{}.ai.srt", stem_of(video)))
}

fn nonempty(p: &Path) -> bool {
    p.metadata().map(|m| m.is_file() && m.len() > 0).unwrap_or(false)
}

pub fn existing_srt(video: &str) -> Option<PathBuf> {
    if video.is_empty() || video.contains("://") {
        return None;
    }
    [srt_target(video), srt_fallback(video)].into_iter().find(|p| nonempty(p))
}

pub fn existing_for_current() -> bool {
    let p = CUR_PATH.with(|c| c.borrow().clone());
    existing_srt(&p).is_some()
}

// --- 작업 상태 (작업 스레드 ↔ 메인 스레드)

enum Outcome {
    Done { video: String, srt: PathBuf },
    Failed(String),
    Cancelled,
}

struct Shared {
    running: bool,
    cancel: bool,
    child: Option<Child>,
    /// 1: 소리 추출, 2: 음성 인식
    stage: u8,
    pct: i32,
    stage_start: Option<Instant>,
    /// (남은 초, 그 값을 계산한 때)
    eta: Option<(u64, Instant)>,
    name: String,
    video: String,
    /// 자동으로 시작한 작업인가
    auto: bool,
    /// 다른 파일의 자동 생성에 자리를 내주려고 취소한 경우(취소 안내를 띄우지 않는다)
    quiet: bool,
    result: Option<Outcome>,
    /// 실시간 표시 작업인가
    live: bool,
    /// 지금 재생 위치(초)
    pos: f64,
    /// 새로 붙이거나 다시 읽을 중간 자막
    update: Option<PathBuf>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    running: false,
    cancel: false,
    child: None,
    stage: 1,
    pct: 0,
    stage_start: None,
    eta: None,
    name: String::new(),
    video: String::new(),
    auto: false,
    quiet: false,
    result: None,
    live: false,
    pos: 0.0,
    update: None,
});

fn sh() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// 지금 단계의 진행률(0~100)
pub fn progress_percent() -> Option<i32> {
    let g = sh();
    if g.running { Some(g.pct) } else { None }
}

pub(crate) fn mmss(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// 진행률 p(%)까지 elapsed 초가 걸렸을 때 남은 시간(초)
fn estimate_left(elapsed: f64, p: i32) -> Option<u64> {
    if !(5..100).contains(&p) || elapsed < 3.0 {
        return None;
    }
    Some((elapsed * f64::from(100 - p) / f64::from(p)).round() as u64)
}

/// 제목 표시줄 뒤에 붙일 진행 상황
pub fn title_suffix() -> String {
    let g = sh();
    if !g.running {
        return String::new();
    }
    let stage = if g.live { "실시간" } else if g.stage == 1 { "소리 추출" } else { "음성 인식" };
    let mut t = format!("   ·   자막 생성: {stage} {}%", g.pct);
    if let Some((left, at)) = g.eta {
        t += &format!(" (남은 시간 약 {})", mmss(left.saturating_sub(at.elapsed().as_secs()).max(1)));
    }
    t
}

fn set_stage(stage: u8) {
    let mut g = sh();
    g.stage = stage;
    g.pct = 0;
    g.stage_start = Some(Instant::now());
    g.eta = None;
}

fn set_progress(pct: i32) {
    let mut g = sh();
    let pct = pct.min(100);
    if pct > g.pct {
        g.pct = pct;
        let elapsed = g.stage_start.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        g.eta = estimate_left(elapsed, pct).map(|s| (s, Instant::now()));
    }
}

fn cancelled() -> bool {
    sh().cancel
}

/// 진행 중인 작업 취소: 외부 프로세스를 종료하면 작업 스레드가 알아서 정리하고 끝난다
pub fn cancel() {
    let mut g = sh();
    if !g.running {
        return;
    }
    g.cancel = true;
    if let Some(c) = g.child.as_mut() {
        let _ = c.kill();
    }
}

/// 프로그램 종료 시: 외부 프로세스가 남지 않도록 정리
pub fn shutdown() {
    cancel();
    let _ = std::fs::remove_dir_all(tmp_dir());
}

fn tmp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("MD_Player_sub_{}", std::process::id()))
}

// --- 외부 프로세스 실행과 출력 해석

/// '\r' 또는 '\n'으로 줄을 나눠 읽는다(ffmpeg/whisper가 \r로 진행률을 덮어쓰기 때문)
fn read_lines<R: Read>(mut r: R, mut f: impl FnMut(&str)) {
    let mut buf = [0u8; 4096];
    let mut cur: Vec<u8> = Vec::new();
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !cur.is_empty() {
                            f(&String::from_utf8_lossy(&cur));
                            cur.clear();
                        }
                    } else if cur.len() < 8192 {
                        cur.push(b);
                    }
                }
            }
        }
    }
    if !cur.is_empty() {
        f(&String::from_utf8_lossy(&cur));
    }
}

/// ffmpeg -progress 출력의 out_time_us=NNN 에서 초 단위 시간을 읽는다
fn parse_ffmpeg_time(line: &str) -> Option<f64> {
    let v = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))?;
    let us: i64 = v.trim().parse().ok()?;
    Some(us.max(0) as f64 / 1_000_000.0)
}

/// whisper-cli -pp 출력에서 퍼센트를 읽는다
fn parse_whisper_progress(line: &str) -> Option<i32> {
    let i = line.find("progress =")?;
    let rest = line[i + "progress =".len()..].trim_start();
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num.parse::<i32>().ok().map(|p| p.clamp(0, 100))
}

/// ffmpeg -progress 의 "키=값" 줄인지(오류 로그와 구분)
fn is_kv_line(l: &str) -> bool {
    match l.split_once('=') {
        Some((k, _)) => !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => false,
    }
}

fn on_line(stage: u8, dur: f64, line: &str, tail: &Mutex<Vec<String>>) {
    let l = line.trim();
    if l.is_empty() {
        return;
    }
    if stage == 1 {
        if let Some(t) = parse_ffmpeg_time(l) {
            if dur > 0.0 {
                set_progress(((t / dur).clamp(0.0, 1.0) * 100.0) as i32);
            }
            return;
        }
        if is_kv_line(l) {
            return;
        }
    } else if let Some(p) = parse_whisper_progress(l) {
        set_progress(p);
        return;
    }
    let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
    t.push(l.to_string());
    if t.len() > 40 {
        t.remove(0);
    }
}

/// 프로세스를 실행하고 종료 코드를 돌려준다
fn run_child(cmd: Command, stage: u8, dur: f64, use_stdout: bool, log: &mut Vec<String>) -> Result<i32, String> {
    run_child_poll(cmd, stage, dur, use_stdout, log, || {})
}

/// run_child 와 같고, 기다리는 동안 poll 을 부른다
fn run_child_poll(mut cmd: Command, stage: u8, dur: f64, use_stdout: bool, log: &mut Vec<String>, mut poll: impl FnMut()) -> Result<i32, String> {
    cmd.stdin(Stdio::null()).stderr(Stdio::piped());
    cmd.stdout(if use_stdout { Stdio::piped() } else { Stdio::null() });
    cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    let mut child = cmd.spawn().map_err(|e| format!("프로그램을 실행하지 못했습니다: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    {
        let mut g = sh();
        if g.cancel {
            let _ = child.kill();
        }
        g.child = Some(child);
    }
    let tail: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    if let Some(o) = stdout {
        let t = tail.clone();
        readers.push(std::thread::spawn(move || read_lines(o, |l| on_line(stage, dur, l, &t))));
    }
    if let Some(e) = stderr {
        let t = tail.clone();
        readers.push(std::thread::spawn(move || read_lines(e, |l| on_line(stage, dur, l, &t))));
    }
    let code = loop {
        let state = {
            let mut g = sh();
            match g.child.as_mut() {
                Some(c) => match c.try_wait() {
                    Ok(Some(s)) => Some(s.code().unwrap_or(-1)),
                    Ok(None) => None,
                    Err(_) => Some(-1),
                },
                None => Some(-1),
            }
        };
        if let Some(c) = state {
            break c;
        }
        poll();
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    sh().child = None;
    // 취소했을 때는 출력 스레드를 기다리지 않는다(자식이 만든 하위 프로세스가 파이프를 쥐고 있어도 멈추지 않도록)
    if !cancelled() {
        for r in readers {
            let _ = r.join();
        }
    }
    log.extend(tail.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
    Ok(code)
}

/// whisper-cli는 인자를 ANSI로 받는 빌드가 있어 한글 경로가 깨질 수 있다
fn ascii_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if s.is_ascii() {
        return p.to_path_buf();
    }
    unsafe {
        let mut buf = vec![0u16; 1024];
        let n = GetShortPathNameW(&HSTRING::from(s.as_str()), Some(&mut buf)) as usize;
        if n > 0 && n < buf.len() {
            let sp = String::from_utf16_lossy(&buf[..n]);
            if sp.is_ascii() {
                return PathBuf::from(sp);
            }
        }
    }
    p.to_path_buf()
}

// --- 작업 본체 (별도 스레드)

struct Job {
    video: String,
    dur: f64,
    ffmpeg: PathBuf,
    whisper: PathBuf,
    model: PathBuf,
    vad: Option<PathBuf>,
    lang: String,
    args: String,
    audio_index: Option<i64>,
    threads: usize,
    live: bool,
    /// Transcribe 로 만드는가(이때 whisper 는 crispasr.exe 경로)
    t2: bool,
}

fn write_log(title: &str, log: &[String]) -> PathBuf {
    let p = exe_dir().join("MD_Player_subgen.log");
    let mut t = format!("[{title}]\n");
    for l in log {
        t += l;
        t += "\n";
    }
    let _ = std::fs::write(&p, t);
    p
}

fn fail(title: &str, hint: &str, log: &[String]) -> Outcome {
    let p = write_log(title, log);
    let last: Vec<&str> = log.iter().rev().take(5).map(|s| s.as_str()).collect::<Vec<_>>().into_iter().rev().collect();
    let mut msg = format!("{title}\n");
    if !hint.is_empty() {
        msg += &format!("\n{hint}\n");
    }
    if !last.is_empty() {
        msg += &format!("\n[마지막 출력]\n{}\n", last.join("\n"));
    }
    msg += &format!("\n전체 기록: {}", p.display());
    Outcome::Failed(msg)
}

fn run_job_inner(job: &Job, tmp: &Path) -> Outcome {
    let mut log: Vec<String> = Vec::new();
    let _ = std::fs::remove_dir_all(tmp);
    if let Err(e) = std::fs::create_dir_all(tmp) {
        return fail("임시 폴더를 만들 수 없습니다", &e.to_string(), &log);
    }

    let ffmpeg_cmd = |map: Option<i64>| {
        let mut c = Command::new(&job.ffmpeg);
        c.current_dir(tmp);
        c.args(["-y", "-nostdin", "-loglevel", "error", "-progress", "pipe:1", "-nostats", "-i"]);
        c.arg(&job.video);
        if let Some(i) = map {
            c.arg("-map").arg(format!("0:{i}"));
        }
        c.args(["-vn", "-sn", "-dn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "audio.wav"]);
        c
    };
    let mut code = match run_child(ffmpeg_cmd(job.audio_index), 1, job.dur, true, &mut log) {
        Ok(c) => c,
        Err(e) => return fail("ffmpeg 실행 실패", &e, &log),
    };
    if cancelled() {
        return Outcome::Cancelled;
    }
    if code != 0 && job.audio_index.is_some() {
        log.clear();
        set_stage(1);
        code = match run_child(ffmpeg_cmd(None), 1, job.dur, true, &mut log) {
            Ok(c) => c,
            Err(e) => return fail("ffmpeg 실행 실패", &e, &log),
        };
        if cancelled() {
            return Outcome::Cancelled;
        }
    }
    let wav = tmp.join("audio.wav");
    if code != 0 || !wav.metadata().map(|m| m.len() > 44).unwrap_or(false) {
        return fail("오디오 추출에 실패했습니다", "영상에 오디오 트랙이 없거나 ffmpeg가 읽을 수 없는 파일입니다.", &log);
    }
    set_stage(2);
    log.clear();
    if job.t2 {
        return run_t2(job, tmp, &wav);
    }
    let c = whisper_cmd(job, tmp, &job.lang, true);
    let code = match run_child(c, 2, job.dur, false, &mut log) {
        Ok(c) => c,
        Err(e) => return fail("whisper-cli 실행 실패", &e, &log),
    };
    if cancelled() {
        return Outcome::Cancelled;
    }
    if code != 0 {
        return whisper_fail(code, &log);
    }

    let raw = match std::fs::read(tmp.join("out.srt")) {
        Ok(b) => b,
        Err(_) => return fail("자막 파일이 만들어지지 않았습니다", "whisper-cli가 결과를 쓰지 못했습니다.", &log),
    };
    let text = String::from_utf8_lossy(&raw).into_owned();
    if text.trim().len() < 8 {
        return fail("인식된 음성이 없습니다", "대사가 없거나 너무 작은 영상일 수 있습니다. 언어를 직접 지정해 보세요.", &log);
    }
    save_result(job, &text, &log)
}

/// 표본을 30초 이하 조각으로 나눠 CrispASR 에 한 번에 넘긴다(모델은 한 번만 읽는다)
fn t2_recognize(job: &Job, tmp: &Path, samples: &[i16], lang: &str, progress: bool, log: &mut Vec<String>) -> Result<Vec<t2::Word>, Outcome> {
    let pieces = t2::pieces(samples);
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    let input = |i: usize| tmp.join(format!("p{i:05}.wav"));
    let result = |i: usize| tmp.join(format!("p{i:05}.json"));
    for (i, &(a, b)) in pieces.iter().enumerate() {
        if cancelled() {
            return Err(Outcome::Cancelled);
        }
        // 앞 구간의 결과가 남아 있으면 이번 결과로 잘못 읽는다
        let _ = std::fs::remove_file(result(i));
        if let Err(e) = std::fs::write(input(i), t2::wav_bytes(&samples[a..b])) {
            return Err(fail("임시 파일을 쓸 수 없습니다", &e.to_string(), log));
        }
    }

    let mut c = Command::new(&job.whisper);
    c.current_dir(tmp);
    c.args(["--backend", "cohere_v2", "-m"]).arg(ascii_path(&job.model));
    c.args(["-l", lang, "--transcript-mode", "clean", "-ojf", "-t"]).arg(job.threads.to_string());
    for i in 0..pieces.len() {
        c.arg("-f").arg(format!("p{i:05}.wav"));
    }
    let mut done = 0;
    let stage = if progress { 2 } else { 0 };
    let code = run_child_poll(c, stage, job.dur, false, log, || {
        if progress {
            while done < pieces.len() && result(done).is_file() {
                done += 1;
            }
            set_progress((done * 100 / pieces.len()) as i32);
        }
    })
    .map_err(|e| fail("CrispASR 실행 실패", &e, log))?;
    if cancelled() {
        return Err(Outcome::Cancelled);
    }

    let ms = |n: usize| (n * 1000 / t2::RATE) as u64;
    let mut words = Vec::new();
    for (i, &(a, b)) in pieces.iter().enumerate() {
        let read = std::fs::read(result(i)).map_err(|e| e.to_string());
        match read.and_then(|r| t2::words_of(&String::from_utf8_lossy(&r), ms(a), ms(b - a))) {
            Ok(w) => words.extend(w),
            Err(e) => {
                log.push(format!("결과 {}/{}: {e}", i + 1, pieces.len()));
                return Err(t2_fail(code, log));
            }
        }
    }
    if words.is_empty() && code != 0 {
        return Err(t2_fail(code, log));
    }
    Ok(words)
}

fn read_samples(wav: &Path) -> Option<Vec<i16>> {
    std::fs::read(wav).ok().and_then(|b| t2::wav_samples(&b))
}

/// Transcribe 전체 생성
fn run_t2(job: &Job, tmp: &Path, wav: &Path) -> Outcome {
    let mut log: Vec<String> = Vec::new();
    let Some(samples) = read_samples(wav) else {
        return fail("추출한 소리를 읽을 수 없습니다", "", &log);
    };
    let _ = std::fs::remove_file(wav);
    let words = match t2_recognize(job, tmp, &samples, &job.lang, true, &mut log) {
        Ok(w) => w,
        Err(o) => return o,
    };
    let cues = t2::cues(&words);
    if cues.is_empty() {
        return fail("인식된 음성이 없습니다", "대사가 없거나 너무 작은 영상일 수 있습니다. 언어를 직접 지정해 보세요.", &log);
    }
    save_result(job, &write_srt(&cues), &log)
}

fn t2_fail(code: i32, log: &[String]) -> Outcome {
    let hint = if code as u32 == 0xC000_0135 || code as u32 == 0xC000_007B {
        "필요한 DLL이 없습니다. Microsoft Visual C++ 재배포 가능 패키지(x64)를 설치해 주세요."
    } else if code as u32 == 0xC000_001D {
        "이 CPU에서 지원하지 않는 명령이 사용되었습니다(AVX2 필요). Whisper 엔진을 사용해 주세요."
    } else {
        "구성 요소 관리에서 다른 CrispASR 엔진(CUDA 12.6 또는 CPU)이나 Nano 모델을 골라 보세요."
    };
    fail(&format!("음성 인식에 실패했습니다 (종료 코드 {code})"), hint, log)
}

fn whisper_cmd(job: &Job, tmp: &Path, lang: &str, progress: bool) -> Command {
    let mut c = Command::new(&job.whisper);
    c.current_dir(tmp);
    c.arg("-m").arg(ascii_path(&job.model));
    c.args(["-f", "audio.wav", "-l", lang, "-osrt", "-of", "out", "-sns", "-t"]);
    c.arg(job.threads.to_string());
    if progress {
        c.arg("-pp");
    }
    if let Some(v) = &job.vad {
        c.arg("--vad").arg("-vm").arg(ascii_path(v));
    }
    for a in job.args.split_whitespace() {
        c.arg(a);
    }
    c
}

fn whisper_fail(code: i32, log: &[String]) -> Outcome {
    let hint = if code as u32 == 0xC000_0135 || code as u32 == 0xC000_007B {
        "필요한 DLL이 없습니다. Microsoft Visual C++ 재배포 가능 패키지(x64)를 설치해 주세요. 이전에 받은 CUDA 11.8 엔진은 삭제하고 다시 받아 주세요."
    } else {
        "모델 파일이 손상되었거나 whisper-cli 옵션(whisper_args)이 맞지 않을 수 있습니다."
    };
    fail(&format!("음성 인식에 실패했습니다 (종료 코드 {code})"), hint, log)
}

/// 영상 옆에 저장한다(쓸 수 없으면 프로그램 폴더)
fn save_result(job: &Job, text: &str, log: &[String]) -> Outcome {
    let target = srt_target(&job.video);
    let saved = if std::fs::write(&target, text).is_ok() {
        Some(target)
    } else {
        let fb = srt_fallback(&job.video);
        if let Some(d) = fb.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if std::fs::write(&fb, text).is_ok() { Some(fb) } else { None }
    };
    match saved {
        Some(srt) => Outcome::Done { video: job.video.clone(), srt },
        None => fail("자막 파일을 저장할 수 없습니다", "영상 폴더와 프로그램 폴더에 쓸 수 없습니다.", log),
    }
}

// --- 실시간 표시: 재생 위치부터 짧은 구간씩 인식해 바로 자막에 더한다

/// 첫 구간(과 건너뛴 직후)은 짧게 해서 빨리 보여 주고, 이어지는 구간은 길게 해서 모델 읽는 시간을 줄인다(초)
const LIVE_FIRST: f64 = 30.0;
const LIVE_NEXT: f64 = 60.0;

/// (시작 ms, 끝 ms, 글)
pub(crate) type Cue = (u64, u64, String);

fn parse_stamp(s: &str) -> Option<u64> {
    let (hms, ms) = s.trim().split_once([',', '.'])?;
    let mut t = 0u64;
    for p in hms.split(':') {
        t = t * 60 + p.parse::<u64>().ok()?;
    }
    Some(t * 1000 + ms.parse::<u64>().ok()?)
}

fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub(crate) fn parse_srt(text: &str) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let l = line.trim();
        if let Some((a, b)) = l.split_once("-->") {
            open = false;
            if let (Some(a), Some(b)) = (parse_stamp(a), parse_stamp(b)) {
                out.push((a, b, String::new()));
                open = true;
            }
        } else if l.is_empty() {
            open = false;
        } else if open {
            if let Some(c) = out.last_mut() {
                if !c.2.is_empty() {
                    c.2.push('\n');
                }
                c.2.push_str(l);
            }
        }
    }
    out.retain(|c| !c.2.is_empty());
    out
}

pub(crate) fn write_srt(cues: &[Cue]) -> String {
    cues.iter().enumerate().map(|(i, c)| format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(c.0), stamp(c.1), c.2)).collect()
}

/// 처리한 구간을 더하고 겹치거나 맞닿은 구간은 합친다
fn add_span(done: &mut Vec<(f64, f64)>, a: f64, b: f64) {
    done.push((a, b));
    done.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(a, b) in done.iter() {
        match out.last_mut() {
            Some(l) if a <= l.1 + 0.5 => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        }
    }
    *done = out;
}

/// 다음에 처리할 곳: (시작, 빈 구간의 끝)
fn next_gap(done: &[(f64, f64)], pos: f64, dur: f64) -> Option<(f64, f64)> {
    let mut gaps = Vec::new();
    let mut at = 0.0;
    for &(a, b) in done {
        if a - at > 0.5 {
            gaps.push((at, a));
        }
        at = b;
    }
    if dur - at > 0.5 {
        gaps.push((at, dur));
    }
    match gaps.iter().find(|g| g.1 > pos) {
        // 재생 위치가 빈 곳 안쪽으로 많이 들어가 있으면(건너뛰기) 그 위치부터
        Some(&(a, b)) if pos - a > 10.0 => Some((pos - 2.0, b)),
        Some(&g) => Some(g),
        None => gaps.first().copied(),
    }
}

fn run_live(job: &Job, tmp: &Path) -> Outcome {
    let mut log: Vec<String> = Vec::new();
    let _ = std::fs::remove_dir_all(tmp);
    if let Err(e) = std::fs::create_dir_all(tmp) {
        return fail("임시 폴더를 만들 수 없습니다", &e.to_string(), &log);
    }
    let dur = job.dur;
    let mut cues: Vec<Cue> = Vec::new();
    let mut done: Vec<(f64, f64)> = Vec::new();
    let mut lang = job.lang.clone();
    let mut map = job.audio_index;
    let mut last_end = -1.0;
    let began = Instant::now();
    let wav = tmp.join("audio.wav");
    let out = tmp.join("out.srt");
    loop {
        if cancelled() {
            return Outcome::Cancelled;
        }
        let pos = sh().pos;
        let Some((start, gap_end)) = next_gap(&done, pos.clamp(0.0, dur), dur) else { break };
        let want = if (start - last_end).abs() < 0.5 { LIVE_NEXT } else { LIVE_FIRST };
        // 끝에 자투리가 남지 않게 한다
        let end = if gap_end - (start + want) < 5.0 { gap_end } else { start + want };

        log.clear();
        let extract = |map: Option<i64>, log: &mut Vec<String>| {
            let _ = std::fs::remove_file(&wav);
            let mut c = Command::new(&job.ffmpeg);
            c.current_dir(tmp);
            c.args(["-y", "-nostdin", "-loglevel", "error", "-ss"]).arg(format!("{start:.3}"));
            c.arg("-t").arg(format!("{:.3}", end - start)).arg("-i").arg(&job.video);
            if let Some(i) = map {
                c.arg("-map").arg(format!("0:{i}"));
            }
            c.args(["-vn", "-sn", "-dn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "audio.wav"]);
            run_child(c, 0, dur, false, log)
        };
        let mut code = match extract(map, &mut log) {
            Ok(c) => c,
            Err(e) => return fail("ffmpeg 실행 실패", &e, &log),
        };
        if code != 0 && map.is_some() && !cancelled() {
            map = None;
            log.clear();
            code = match extract(None, &mut log) {
                Ok(c) => c,
                Err(e) => return fail("ffmpeg 실행 실패", &e, &log),
            };
        }
        if cancelled() {
            return Outcome::Cancelled;
        }
        if code != 0 {
            return fail("오디오 추출에 실패했습니다", "영상에 오디오 트랙이 없거나 ffmpeg가 읽을 수 없는 파일입니다.", &log);
        }

        let mut new: Vec<Cue> = Vec::new();
        let heard = wav.metadata().map(|m| m.len() > 32_000).unwrap_or(false);
        if heard && job.t2 {
            log.clear();
            let Some(samples) = read_samples(&wav) else {
                return fail("추출한 소리를 읽을 수 없습니다", "", &log);
            };
            new = match t2_recognize(job, tmp, &samples, &lang, false, &mut log) {
                Ok(w) => t2::cues(&w),
                Err(o) => return o,
            };
            if lang == "auto" {
                if let Some(code) = t2::guess_lang(&new) {
                    lang = code.to_string();
                }
            }
        } else if heard {
            log.clear();
            let _ = std::fs::remove_file(&out);
            let code = match run_child(whisper_cmd(job, tmp, &lang, false), 0, dur, false, &mut log) {
                Ok(c) => c,
                Err(e) => return fail("whisper-cli 실행 실패", &e, &log),
            };
            if cancelled() {
                return Outcome::Cancelled;
            }
            if code != 0 {
                return whisper_fail(code, &log);
            }
            let Ok(raw) = std::fs::read(&out) else {
                return fail("자막 파일이 만들어지지 않았습니다", "whisper-cli가 결과를 쓰지 못했습니다.", &log);
            };
            new = parse_srt(&String::from_utf8_lossy(&raw));
            // 자동 감지: 처음 말이 인식된 구간의 언어로 고정해 구간마다 언어가 바뀌지 않게 한다
            if lang == "auto" && !new.is_empty() {
                if let Some(code) = log.iter().find_map(|l| l.split_once("auto-detected language: ")).and_then(|(_, r)| r.split_whitespace().next()) {
                    lang = code.to_string();
                }
            }
        }

        let len_ms = ((end - start) * 1000.0) as u64;
        let mut covered = end;
        if end < gap_end {
            if let Some(last) = new.last() {
                if last.1 + 1000 >= len_ms && last.0 > len_ms / 2 {
                    covered = start + last.0 as f64 / 1000.0;
                    new.pop();
                }
            }
        }
        let base = (start * 1000.0) as u64;
        cues.extend(new.into_iter().filter(|c| c.0 < len_ms).map(|c| (base + c.0, base + c.1.min(len_ms), c.2)));
        cues.sort_by_key(|c| c.0);
        add_span(&mut done, start, covered);
        last_end = covered;

        // 지금까지의 자막을 메인 스레드에 알린다
        let partial = tmp.join("live.ai.srt");
        if !cues.is_empty() && std::fs::write(&partial, write_srt(&cues)).is_ok() {
            sh().update = Some(partial);
        }
        let total: f64 = done.iter().map(|s| s.1 - s.0).sum();
        let pct = ((total / dur) * 100.0).min(100.0) as i32;
        let mut g = sh();
        g.pct = pct;
        g.eta = estimate_left(began.elapsed().as_secs_f64(), pct).map(|s| (s, Instant::now()));
    }
    if cues.is_empty() {
        return fail("인식된 음성이 없습니다", "대사가 없거나 너무 작은 영상일 수 있습니다. 언어를 직접 지정해 보세요.", &log);
    }
    save_result(job, &write_srt(&cues), &log)
}

fn run_job(job: Job) {
    let tmp = tmp_dir();
    let outcome = if job.live { run_live(&job, &tmp) } else { run_job_inner(&job, &tmp) };
    let _ = std::fs::remove_dir_all(&tmp);
    let mut g = sh();
    g.running = false;
    g.child = None;
    g.result = Some(outcome);
}

// --- 시작 / 메인 스레드 쪽 처리

fn msgbox(text: &str, title: &str) {
    let owner = crate::get().main;
    unsafe {
        crate::settings::notify(owner, title, text);
    }
    crate::poke();
}

fn setup_help() -> String {
    String::from("설정창 자막 탭의 \"구성 요소 관리\"에서 내려받을 수 있습니다.")
}

pub fn tools_report() {
    if settings().t2 {
        let name = |k| t2_selected(k).map_or("없음", |i| i.name);
        let ff = ffmpeg_path().map_or(String::from("없음"), |p| p.display().to_string());
        let mut t = format!("인식 엔진: Transcribe\nffmpeg.exe: {ff}\n실행기: {}\n모델: {}\n", t2_engine_path().map_or(String::from("없음"), |p| p.display().to_string()), name(Kind::T2Model));
        if !missing().is_empty() {
            t += &format!("\n{}", setup_help());
        }
        msgbox(&t, "자막 자동 생성 - 필요한 파일");
        return;
    }
    let ff = ffmpeg_path();
    let wh = whisper_path();
    let models = list_models();
    let pick = pick_model(&models, &settings().model);
    let vad = find_vad_model();
    let show = |p: &Option<PathBuf>| p.as_ref().map(|x| x.display().to_string()).unwrap_or_else(|| String::from("없음"));
    let mut t = String::new();
    t += &format!("ffmpeg.exe: {}\n", show(&ff));
    t += &format!("whisper-cli.exe: {}\n", show(&wh));
    match pick {
        Some(i) => t += &format!("모델: {} ({} MB)\n", models[i].file, models[i].mb),
        None => t += "모델: 없음\n",
    }
    t += &format!("VAD 모델: {}\n", show(&vad));
    t += &format!("인식 언어: {}\n", LANGS.iter().find(|(c, _)| *c == settings().lang).map(|(_, l)| *l).unwrap_or("자동 감지"));
    if ff.is_none() || wh.is_none() || pick.is_none() {
        t += "\n";
        t += &setup_help();
    }
    msgbox(&t, "자막 자동 생성 - 필요한 파일");
}

pub fn open_models_folder() {
    let dir = exe_dir().join("whisper").join("models");
    let _ = std::fs::create_dir_all(&dir);
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(dir.to_string_lossy().as_ref()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// 현재 선택된 오디오 트랙의 ffmpeg 스트림 번호(내장 트랙일 때만)
fn audio_ff_index() -> Option<i64> {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("track-list/count").unwrap_or(0);
        for i in 0..n {
            if m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default() != "audio" {
                continue;
            }
            if !m.get_property::<bool>(&format!("track-list/{i}/selected")).unwrap_or(false) {
                continue;
            }
            if m.get_property::<bool>(&format!("track-list/{i}/external")).unwrap_or(false) {
                return None;
            }
            return m.get_property::<i64>(&format!("track-list/{i}/ff-index")).ok();
        }
        None
    })
    .flatten()
}

/// 자막 파일을 재생 중인 영상에 붙인다
pub(crate) fn load_srt(srt: &Path) {
    let s = srt.to_string_lossy().into_owned();
    match find_sub(&s) {
        Some(id) => {
            mpv_cmd("sub-reload", &[&id.to_string()]);
            mpv_cmd("set", &["sid", &id.to_string()]);
        }
        None => mpv_cmd("sub-add", &[s.as_str(), "select", "AI 자막"]),
    }
    mpv_cmd("set", &["sub-visibility", "yes"]);
}

/// 그 파일에서 불러온 자막 트랙 번호
pub(crate) fn find_sub(s: &str) -> Option<i64> {
    let norm = |x: &str| x.replace('/', "\\");
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("track-list/count").unwrap_or(0);
        for i in 0..n {
            if m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default() != "sub" {
                continue;
            }
            let ext = m.get_property::<String>(&format!("track-list/{i}/external-filename")).unwrap_or_default();
            if !ext.is_empty() && same_path(&norm(&ext), &norm(&s)) {
                return m.get_property::<i64>(&format!("track-list/{i}/id")).ok();
            }
        }
        None
    })
    .flatten()
}

/// 실시간 중간 자막: 처음에는 붙여서 선택하고, 그다음부터는 다시 읽기만 한다
fn apply_live(srt: &Path) {
    let Some(id) = find_sub(&srt.to_string_lossy()) else {
        load_srt(srt);
        osd("실시간 자막을 표시합니다");
        return;
    };
    let sid = with_mpv_r(|m| m.get_property::<String>("sid").ok()).flatten();
    mpv_cmd("sub-reload", &[&id.to_string()]);
    if let Some(v) = sid {
        if v != id.to_string() {
            mpv_cmd("set", &["sid", &v]);
        }
    }
}

/// 자막 생성 시작(G 키, 메뉴)
pub fn start(force: bool) {
    if !enabled() {
        return;
    }
    let video = CUR_PATH.with(|c| c.borrow().clone());
    if video.is_empty() || crate::get().idle {
        osd("재생 중인 파일이 없습니다");
        return;
    }
    if video.contains("://") {
        osd("인터넷 스트림은 자막 생성을 지원하지 않습니다");
        return;
    }
    if !Path::new(&video).is_file() {
        osd("파일을 찾을 수 없습니다");
        return;
    }
    if let Some(p) = progress_percent() {
        osd(&format!("이미 자막을 생성하는 중입니다 ({p}%) - 메뉴에서 취소할 수 있습니다"));
        return;
    }
    if crate::translate::running() {
        osd("자막 번역이 끝난 뒤에 생성할 수 있습니다");
        return;
    }
    if !force {
        if let Some(ex) = existing_srt(&video) {
            load_srt(&crate::translate::translated(&ex).unwrap_or(ex));
            osd("저장된 자동 자막을 불러왔습니다");
            crate::poke();
            return;
        }
    }
    launch(video, false);
}

/// 외부 파일을 확인하고 작업 스레드를 띄운다
fn launch(video: String, auto: bool) {
    let set = settings();
    let mut use_t2 = set.t2;
    if use_t2 && !t2::supports(&set.lang) {
        let label = LANGS.iter().find(|(c, _)| *c == set.lang).map_or("", |(_, l)| *l);
        if auto {
            osd(&format!("Transcribe는 {label}를 지원하지 않아 Whisper로 만듭니다"));
        } else {
            let text = format!("Transcribe는 선택한 인식 언어({label})를 지원하지 않습니다.\n\n이번에는 Whisper로 만들까요?");
            let yes = unsafe { crate::settings::confirm(crate::get().main, "자막 자동 생성", &text, "Whisper로", "취소") };
            crate::poke();
            if !yes {
                return;
            }
        }
        use_t2 = false;
    }
    let missing = missing_for(use_t2);
    if !missing.is_empty() {
        if auto {
            osd(&format!("자막 자동 생성에 필요한 파일이 없습니다: {}", missing.join(", ")));
        } else {
            let owner = crate::get().main;
            let text = format!("자막 자동 생성에 필요한 파일이 없습니다.\n\n없는 항목: {}\n\n구성 요소 관리 창을 열까요?", missing.join(", "));
            let yes = unsafe { crate::settings::confirm(owner, "자막 자동 생성", &text, "열기", "취소") };
            crate::poke();
            if yes {
                unsafe { crate::settings::open_recog_components(owner, use_t2) };
            }
        }
        return;
    }
    let found = if use_t2 {
        t2_engine_path().zip(t2_selected(Kind::T2Model)).map(|(e, m)| (e, comp::target(m)))
    } else {
        let models = list_models();
        whisper_path().zip(pick_model(&models, &set.model).map(|i| models[i].path.clone()))
    };
    let (Some(ffmpeg), Some((whisper, model))) = (ffmpeg_path(), found) else { return };

    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let job = Job {
        video: video.clone(),
        dur: crate::get().dur,
        ffmpeg,
        whisper,
        model,
        vad: if set.vad && !use_t2 { find_vad_model() } else { None },
        lang: set.lang.clone(),
        args: set.args.clone(),
        audio_index: audio_ff_index(),
        threads: cores.saturating_sub(2).clamp(2, 8),
        // 길이를 알 수 없으면 구간을 나눌 수 없어 한 번에 만든다
        live: set.live && crate::get().dur > 0.0,
        t2: use_t2,
    };
    let pos = with_mpv_r(|m| m.get_property::<f64>("time-pos").ok()).flatten().unwrap_or(0.0);
    {
        let mut g = sh();
        g.running = true;
        g.cancel = false;
        g.child = None;
        g.name = Path::new(&video).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        g.video = video;
        g.auto = auto;
        g.quiet = false;
        g.result = None;
        g.live = job.live;
        g.pos = pos;
        g.update = None;
    }
    set_stage(1);
    let head = if auto { "자막이 없어 자동 생성을 시작합니다" } else { "자막 생성을 시작합니다" };
    osd(&format!("{head} ({})", engine_name(job.t2)));
    std::thread::spawn(move || run_job(job));
}

// --- 자막 없는 파일 자동 생성

/// 다른 파일이 열릴 때마다 호출한다
pub fn on_new_file(path: &str) {
    let want = settings().mode == MODE_AUTO && !path.is_empty() && !path.contains("://");
    AUTO_PENDING.with(|p| *p.borrow_mut() = if want { Some((path.to_string(), Instant::now())) } else { None });
}

/// (영상 트랙이 있는가, 소리 트랙이 있는가, 자막 트랙이 있는가)
fn track_kinds() -> Option<(bool, bool, bool)> {
    with_mpv_r(|m| {
        let n = m.get_property::<i64>("track-list/count").unwrap_or(0);
        if n <= 0 {
            return None;
        }
        let (mut video, mut audio, mut sub) = (false, false, false);
        for i in 0..n {
            match m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default().as_str() {
                "video" => video |= !m.get_property::<bool>(&format!("track-list/{i}/albumart")).unwrap_or(false),
                "audio" => audio = true,
                "sub" => sub = true,
                _ => {}
            }
        }
        Some((video, audio, sub))
    })
    .flatten()
}

/// 영상 옆에 같은 이름의 자막 파일이 있는가(mpv 가 자동으로 불러오지 않는 설정일 때를 위해)
fn has_sidecar(video: &str) -> bool {
    ["srt", "smi", "sami", "ass", "ssa", "vtt", "sub"].iter().any(|e| Path::new(video).with_extension(e).is_file())
}

fn auto_step() {
    let Some((path, since)) = AUTO_PENDING.with(|p| p.borrow().clone()) else { return };
    let drop_pending = || AUTO_PENDING.with(|p| p.borrow_mut().take());
    if settings().mode != MODE_AUTO || CUR_PATH.with(|c| *c.borrow() != path) {
        drop_pending();
        return;
    }
    let waited = since.elapsed().as_millis();
    if waited < AUTO_WAIT_MS {
        return;
    }
    let st = crate::get();
    let kinds = if st.idle || st.dur <= 0.0 { None } else { track_kinds() };
    let Some((video, audio, sub)) = kinds else {
        if waited > AUTO_GIVE_UP_MS {
            drop_pending();
        }
        return;
    };
    if !video || !audio || sub || has_sidecar(&path) || !Path::new(&path).is_file() {
        drop_pending();
        return;
    }
    if let Some(ex) = existing_srt(&path) {
        drop_pending();
        load_srt(&crate::translate::translated(&ex).unwrap_or(ex));
        osd("저장된 자동 자막을 불러왔습니다");
        return;
    }
    // 다른 작업이 진행 중이면: 앞 파일의 자동 작업은 멈추고 이 파일을 먼저 한다
    let (running, running_auto, same) = {
        let g = sh();
        (g.running, g.auto, same_path(&g.video, &path))
    };
    if running {
        if same {
            drop_pending();
        } else if running_auto {
            sh().quiet = true;
            cancel();
        }
        return;
    }
    if crate::translate::running() {
        return;
    }
    drop_pending();
    launch(path, true);
}

/// 메인 스레드에서 주기적으로 호출
pub fn tick() -> bool {
    // 실시간 작업: 재생 위치를 알려 주고, 다른 파일로 바뀌면 멈추고, 새 중간 자막을 붙인다
    let (live, running, video, update) = {
        let mut g = sh();
        (g.live, g.running, g.video.clone(), g.update.take())
    };
    if live && (running || update.is_some()) {
        if same_path(&CUR_PATH.with(|c| c.borrow().clone()), &video) {
            if let Some(p) = with_mpv_r(|m| m.get_property::<f64>("time-pos").ok()).flatten() {
                sh().pos = p;
            }
            if let Some(u) = update {
                apply_live(&u);
            }
        } else if running && !cancelled() {
            sh().quiet = true;
            cancel();
        }
    }
    let (result, name, quiet) = {
        let mut g = sh();
        (g.result.take(), g.name.clone(), g.quiet)
    };
    let mut changed = false;
    if let Some(r) = result {
        changed = true;
        match r {
            Outcome::Done { video, srt } => {
                let cur = CUR_PATH.with(|c| c.borrow().clone());
                if same_path(&cur, &video) {
                    let partial = tmp_dir().join("live.ai.srt");
                    let old = find_sub(&partial.to_string_lossy());
                    let sid = with_mpv_r(|m| m.get_property::<String>("sid").ok()).flatten();
                    load_srt(&srt);
                    if let Some(id) = old {
                        if let Some(v) = sid.filter(|v| *v != id.to_string()) {
                            mpv_cmd("set", &["sid", &v]);
                        }
                        mpv_cmd("sub-remove", &[&id.to_string()]);
                    }
                    osd("자막 생성 완료 - 자동 자막을 적용했습니다");
                } else {
                    osd(&format!("자막 생성 완료: {name}"));
                }
                if crate::translate::auto() {
                    crate::translate::start_generated(video, srt);
                }
            }
            Outcome::Cancelled => {
                if !quiet {
                    osd("자막 생성을 취소했습니다");
                }
            }
            Outcome::Failed(msg) => {
                osd("자막 생성 실패");
                msgbox(&msg, "자막 자동 생성");
            }
        }
    }
    for m in crate::comp::take_messages() {
        osd(&m);
    }
    auto_step();
    let suffix = title_suffix();
    LAST_SUFFIX.with(|c| {
        if *c.borrow() != suffix {
            *c.borrow_mut() = suffix;
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whisper_progress_lines() {
        assert_eq!(parse_whisper_progress("whisper_print_progress_callback: progress =  10%"), Some(10));
        assert_eq!(parse_whisper_progress("whisper_print_progress_callback: progress = 100%"), Some(100));
        assert_eq!(parse_whisper_progress("whisper_init_from_file: loading model"), None);
    }

    #[test]
    fn ffmpeg_progress_lines() {
        assert_eq!(parse_ffmpeg_time("out_time_us=2500000"), Some(2.5));
        assert_eq!(parse_ffmpeg_time("out_time_us=N/A"), None);
        assert_eq!(parse_ffmpeg_time("progress=continue"), None);
        assert!(is_kv_line("progress=end"));
        assert!(is_kv_line("total_size=1234"));
        assert!(!is_kv_line("Error opening input: No such file or directory"));
        assert!(!is_kv_line("[mp4 @ 0000] moov atom not found"));
    }

    #[test]
    fn splits_cr_and_lf() {
        let data = b"a\rb\r\nc\n\nd".to_vec();
        let mut out: Vec<String> = Vec::new();
        read_lines(&data[..], |l| out.push(l.to_string()));
        assert_eq!(out, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn srt_names() {
        let p = srt_target("C:\\영상\\movie.2024.mkv");
        assert!(p.to_string_lossy().ends_with("movie.2024.ai.srt"));
    }

    #[test]
    fn languages() {
        assert_eq!(LANGS.len(), 101);
        assert_eq!(LANG_LABELS[0], "자동 감지");
        let mut codes: Vec<&str> = LANGS.iter().map(|(c, _)| *c).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), LANGS.len());
    }

    #[test]
    fn live_helpers() {
        let c = parse_srt("1\r\n00:00:01,500 --> 00:01:02,000\r\n안녕\r\n\r\n");
        assert_eq!(c, vec![(1500, 62_000, "안녕".to_string())]);
        assert_eq!(parse_srt(&write_srt(&c)), c);
        let mut d = Vec::new();
        assert_eq!(next_gap(&d, 0.0, 100.0), Some((0.0, 100.0)));
        assert_eq!(next_gap(&d, 50.0, 100.0), Some((48.0, 100.0)));
        add_span(&mut d, 48.0, 100.0);
        assert_eq!(next_gap(&d, 60.0, 100.0), Some((0.0, 48.0)));
        add_span(&mut d, 0.0, 48.0);
        assert_eq!(next_gap(&d, 60.0, 100.0), None);
    }

    #[test]
    fn time_left() {
        assert_eq!(estimate_left(10.0, 50), Some(10));
        assert_eq!(estimate_left(10.0, 2), None);
        assert_eq!(estimate_left(1.0, 50), None);
        assert_eq!(mmss(80), "1:20");
        assert_eq!(mmss(3725), "1:02:05");
    }

    fn mi(f: &str) -> ModelInfo {
        ModelInfo { file: f.to_string(), path: PathBuf::from(f), mb: 1 }
    }

    #[test]
    fn model_choice() {
        let v = vec![mi("ggml-base.bin"), mi("ggml-small.bin"), mi("ggml-large-v3-turbo-q5_0.bin")];
        assert_eq!(pick_model(&v, ""), Some(2));
        assert_eq!(pick_model(&v, "GGML-small.bin"), Some(1));
        assert_eq!(pick_model(&v, "missing.bin"), Some(2));
        assert_eq!(pick_model(&[], ""), None);
    }
}
