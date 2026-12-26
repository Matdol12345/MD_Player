//! 생성한 자막(.ai.srt)을 로컬 AI 로 한국어로 번역한다(.ai.ko.srt)

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::comp::{self, Fit, Item, Kind, ITEMS};
use crate::subgen;
use crate::{exe_dir, ini_string, mpv_cmd, osd, same_path, with_mpv_r, CUR_PATH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
const TITLE: &str = "자막 번역";
/// 모델을 읽는 데 기다리는 최대 시간
const LOAD_LIMIT: Duration = Duration::from_secs(600);
/// 문맥으로 함께 알려 주는 앞 자막 수
const CONTEXT: usize = 3;
/// 고를 수 있는 동시 번역 줄 수(설정창 선택 상자의 순서)
pub const PARALLEL: [usize; 6] = [0, 1, 2, 4, 6, 8];

// --- 설정 (MD_Player.ini 의 translate_* 키)

thread_local! {
    /// (고른 엔진, 고른 모델)
    static CHOICE: RefCell<(String, String)> = RefCell::new(Default::default());
    /// 연 파일에 번역 자막이 있으면 잠시 뒤 바꿔 보여 주기 위해 기다리는 파일
    static PENDING: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
    /// (자막 생성 후 자동 번역, 연산 장치: DEV_*)
    static OPTIONS: std::cell::Cell<(bool, u8)> = const { std::cell::Cell::new((false, DEV_AUTO)) };
    /// 동시 번역 줄 수(0 = 자동)
    static LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LAST_SUFFIX: RefCell<String> = const { RefCell::new(String::new()) };
}

/// 연산 장치(설정창 선택 상자의 순서)
pub const DEV_AUTO: u8 = 0;
pub const DEV_GPU: u8 = 1;
pub const DEV_CPU: u8 = 2;

pub fn auto() -> bool {
    OPTIONS.with(|o| o.get().0)
}

pub fn set_auto(on: bool) {
    OPTIONS.with(|o| o.set((on, o.get().1)));
}

pub fn device() -> u8 {
    OPTIONS.with(|o| o.get().1)
}

pub fn set_device(v: u8) {
    OPTIONS.with(|o| o.set((o.get().0, v.min(DEV_CPU))));
}

/// 설정창 선택 상자의 번호
pub fn parallel_index() -> usize {
    let n = LINES.with(|l| l.get());
    PARALLEL.iter().position(|&v| v == n).unwrap_or(0)
}

pub fn set_parallel_index(i: usize) {
    LINES.with(|l| l.set(PARALLEL.get(i).copied().unwrap_or(0)));
}

/// 그래픽 메모리에서 모델을 올리고 남는 용량으로 정한 줄 수(어림값)
fn suggest(device: u8, vram: u64, model: u64) -> usize {
    if device == DEV_CPU || vram == 0 {
        return 1;
    }
    // 모델이 다 올라가지 않으면 많이 보내도 빨라지기 어렵다
    if model + 1_500_000_000 > vram {
        return 2;
    }
    match vram - model {
        0..=2_499_999_999 => 2,
        2_500_000_000..=5_999_999_999 => 4,
        6_000_000_000..=11_999_999_999 => 6,
        _ => 8,
    }
}

/// 지금 고른 모델·연산 장치와 이 PC 의 그래픽 메모리에 권하는 줄 수
pub fn suggested_lines() -> usize {
    suggest(device(), comp::hardware().0, model().map_or(5_150_000_000, |m| m.bytes))
}

/// 자막 탭 기본값으로
pub fn reset_settings() {
    CHOICE.with(|c| *c.borrow_mut() = Default::default());
    OPTIONS.with(|o| o.set((false, DEV_AUTO)));
    set_parallel_index(0);
}

pub fn load_settings() {
    let v = |k| ini_string(k).unwrap_or_default();
    CHOICE.with(|c| *c.borrow_mut() = (v("translate_engine"), v("translate_model")));
    set_auto(v("translate_auto").trim() == "1");
    set_device(v("translate_device").trim().parse().unwrap_or(DEV_AUTO));
    let lines = v("translate_parallel").trim().parse().unwrap_or(0);
    set_parallel_index(PARALLEL.iter().position(|&n| n == lines).unwrap_or(0));
}

pub fn ini_lines() -> String {
    let (e, m) = CHOICE.with(|c| c.borrow().clone());
    let mut t = format!("translate_auto={}\ntranslate_device={}\n", auto() as u8, device());
    t += &format!("translate_parallel={}\n", PARALLEL[parallel_index()]);
    if !e.is_empty() {
        t += &format!("translate_engine={e}\n");
    }
    if !m.is_empty() {
        t += &format!("translate_model={m}\n");
    }
    t
}

/// 구성 요소 창의 "사용"
pub fn choose(it: &Item) {
    CHOICE.with(|c| match it.kind {
        Kind::LlmEngine => c.borrow_mut().0 = it.key.to_string(),
        Kind::LlmModel => c.borrow_mut().1 = it.key.to_string(),
        _ => {}
    });
    osd(&format!("번역에 사용: {}", it.name));
}

fn find(kind: Kind, key: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|x| x.kind == kind && x.key == key && comp::installed(x))
}

/// 받아 둔 것만으로 실행할 수 있는 엔진인가(CUDA 는 런타임도 있어야 한다)
fn usable_engine(key: &str) -> Option<&'static Item> {
    let runtime = ITEMS.iter().any(|x| x.kind == Kind::LlmRuntime && comp::installed(x));
    find(Kind::LlmEngine, key).filter(|_| key != "cuda" || runtime)
}

/// 번역에 쓸 엔진: 고른 것, 없으면 CUDA → Vulkan
pub fn engine() -> Option<&'static Item> {
    let chosen = CHOICE.with(|c| c.borrow().0.clone());
    usable_engine(&chosen).or_else(|| usable_engine("cuda")).or_else(|| usable_engine("vulkan"))
}

/// 번역에 쓸 모델: 고른 것, 없으면 받아 둔 것 가운데 이 PC 에 가장 알맞은 것
pub fn model() -> Option<&'static Item> {
    let chosen = CHOICE.with(|c| c.borrow().1.clone());
    find(Kind::LlmModel, &chosen).or_else(|| {
        ITEMS.iter().filter(|x| x.kind == Kind::LlmModel && comp::installed(x)).min_by_key(|x| match comp::model_fit(x) {
            Fit::Best => (0, 0),
            Fit::Light => (1, u64::MAX - x.bytes),
            Fit::Shared => (2, x.bytes),
            Fit::No => (3, x.bytes),
        })
    })
}

// --- 작업 상태

enum Outcome {
    Done { video: String, srt: PathBuf },
    /// 원본이 이미 한국어
    Korean,
    Failed(String),
    Cancelled,
}

struct Shared {
    running: bool,
    cancel: bool,
    child: Option<Child>,
    done: usize,
    total: usize,
    /// 첫 줄 번역을 시작한 때(남은 시간 계산용)
    since: Option<Instant>,
    /// since 를 잡을 때 이미 번역되어 있던 줄 수(다시 시도한 경우)
    base: usize,
    /// 실시간 번역인가
    live: bool,
    /// 지금 재생 위치(ms)
    pos: u64,
    /// 화면에 반영할 중간 결과가 새로 저장됨
    update: bool,
    video: String,
    source: Option<Source>,
    /// 실패해서 줄 수를 줄여 다시 시도할 때 알릴 새 줄 수
    retry: Option<usize>,
    result: Option<Outcome>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared::new());

impl Shared {
    const fn new() -> Self {
        Shared { running: false, cancel: false, child: None, done: 0, total: 0, since: None, base: 0, live: false, pos: 0, update: false, video: String::new(), source: None, retry: None, result: None }
    }
}

/// 실시간 번역의 중간 결과 파일
fn live_path() -> PathBuf {
    std::env::temp_dir().join(format!("MD_Player_{}.live.srt", std::process::id()))
}

fn sh() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

fn cancelled() -> bool {
    sh().cancel
}

pub fn running() -> bool {
    sh().running
}

/// 진행률(0~100)
pub fn progress_percent() -> Option<i32> {
    let g = sh();
    g.running.then(|| (g.done * 100 / g.total.max(1)) as i32)
}

pub fn title_suffix() -> String {
    let g = sh();
    if !g.running {
        return String::new();
    }
    let name = if g.live { "실시간 번역" } else { "전체 번역" };
    let Some(since) = g.since else {
        let what = if g.total == 0 { "자막 읽는 중" } else { "모델 읽는 중" };
        return format!("   ·   {name}: {what}");
    };
    let mut t = format!("   ·   {name}: {}% ({}/{})", g.done * 100 / g.total.max(1), g.done, g.total);
    let now = g.done.saturating_sub(g.base);
    if now >= 5 {
        let left = since.elapsed().as_secs_f64() / now as f64 * (g.total - g.done) as f64;
        t += &format!(" 남은 시간 약 {}", subgen::mmss((left.round() as u64).max(1)));
    }
    t
}

fn kill(g: &mut Shared) {
    if let Some(c) = g.child.as_mut() {
        let _ = c.kill();
    }
}

pub fn cancel() {
    let mut g = sh();
    if g.running {
        g.cancel = true;
        kill(&mut g);
    }
}

/// 프로그램 종료 시: 번역 서버가 남지 않도록 끝날 때까지 기다린다
pub fn shutdown() {
    let busy = running();
    cancel();
    if let Some(mut c) = sh().child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    // 작업 스레드가 지우기 전에 프로그램이 끝날 수 있다(번역 중 종료 = 취소)
    if busy {
        remove_log();
    }
    let _ = std::fs::remove_file(live_path());
}

// --- 번역할 자막과 파일 위치

/// 번역할 원본
#[derive(Clone, PartialEq, Debug)]
enum Source {
    /// 자막 파일
    File(PathBuf),
    /// 영상에 들어 있는 자막 트랙(ffmpeg 스트림 번호)
    Track(i64),
}

const EXTS: [&str; 5] = ["srt", "ass", "ssa", "vtt", "smi"];

/// 생성 자막 movie.ai.srt → movie.ai.ko.srt, 다른 자막 movie.en.srt → movie.en.tr.ko.srt
fn ko_name(source: &Path) -> PathBuf {
    let generated = source.file_stem().is_some_and(|s| s.to_string_lossy().ends_with(".ai"));
    source.with_extension(if generated { "ko.srt" } else { "tr.ko.srt" })
}

fn out_name(video: &str, source: &Source) -> PathBuf {
    match source {
        Source::File(f) => ko_name(f),
        Source::Track(n) => {
            let stem = Path::new(video).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            Path::new(video).with_file_name(format!("{stem}.track{n}.tr.ko.srt"))
        }
    }
}

/// 영상 폴더에 못 써서 프로그램 폴더(subs)에 저장한 것도 찾는다
fn saved(out: &Path) -> Option<PathBuf> {
    let fallback = out.file_name().map(|n| exe_dir().join("subs").join(n));
    [Some(out.to_path_buf()), fallback].into_iter().flatten().find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
}

/// 자막 파일의 번역본
pub fn translated(source: &Path) -> Option<PathBuf> {
    saved(&ko_name(source))
}

/// 번역 자막이면 그 원본
fn original_of(video: &str, ko: &Path) -> Option<Source> {
    let name = ko.file_name()?.to_string_lossy().into_owned();
    let dir = if ko.parent() == Some(exe_dir().join("subs").as_path()) { Path::new(video).parent()? } else { ko.parent()? };
    if let Some(base) = name.strip_suffix(".ai.ko.srt") {
        let p = dir.join(format!("{base}.ai.srt"));
        return Some(Source::File(if p.is_file() { p } else { subgen::existing_srt(video)? }));
    }
    let base = name.strip_suffix(".tr.ko.srt")?;
    if let Some((_, n)) = base.rsplit_once(".track") {
        if let Ok(n) = n.parse() {
            return Some(Source::Track(n));
        }
    }
    EXTS.iter().map(|e| dir.join(format!("{base}.{e}"))).find(|p| p.is_file()).map(Source::File)
}

/// 지금 고른 자막 트랙
fn selected_track(video: &str) -> Option<Result<Source, &'static str>> {
    with_mpv_r(|m| {
        let sid = m.get_property::<String>("sid").ok()?.parse::<i64>().ok()?;
        let n = m.get_property::<i64>("track-list/count").unwrap_or(0);
        let i = (0..n).find(|i| {
            m.get_property::<String>(&format!("track-list/{i}/type")).unwrap_or_default() == "sub"
                && m.get_property::<i64>(&format!("track-list/{i}/id")).ok() == Some(sid)
        })?;
        let text = |k: &str| m.get_property::<String>(&format!("track-list/{i}/{k}")).unwrap_or_default();
        let file = text("external-filename");
        if !file.is_empty() {
            if file.contains("://") {
                return Some(Err("인터넷 자막은 번역을 지원하지 않습니다"));
            }
            let mut p = PathBuf::from(&file);
            if p.is_relative() {
                p = Path::new(video).parent().unwrap_or(Path::new("")).join(p);
            }
            return Some(Ok(Source::File(p)));
        }
        if ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"].contains(&text("codec").as_str()) {
            return Some(Err("그림으로 된 자막은 번역할 수 없습니다"));
        }
        Some(m.get_property::<i64>(&format!("track-list/{i}/ff-index")).map(Source::Track).map_err(|_| "이 자막 트랙은 읽을 수 없습니다"))
    })
    .flatten()
}

/// 번역 대상: 지금 보는 자막(번역 자막이면 그 원본), 없으면 생성 자막
fn current_source(video: &str) -> Result<Source, &'static str> {
    let source = match selected_track(video) {
        Some(s) => s?,
        None => Source::File(subgen::existing_srt(video).ok_or("번역할 자막이 없습니다. 자막을 고르거나 먼저 생성해 주세요")?),
    };
    if matches!(&source, Source::File(f) if same_path(&f.to_string_lossy(), &live_path().to_string_lossy())) {
        return sh().source.clone().ok_or("번역할 자막이 없습니다");
    }
    Ok(match &source {
        Source::File(f) => original_of(video, f).unwrap_or(source),
        Source::Track(_) => source,
    })
}

pub fn translated_for_current() -> bool {
    let video = CUR_PATH.with(|c| c.borrow().clone());
    !video.is_empty() && !video.contains("://") && current_source(&video).is_ok_and(|s| saved(&out_name(&video, &s)).is_some())
}

// --- 시작

fn is_hangul(c: char) -> bool {
    matches!(c, '가'..='힣' | 'ㄱ'..='ㅣ')
}

/// 글자의 절반 이상이 한글이면 이미 한국어 자막으로 본다
fn mostly_korean(cues: &[subgen::Cue]) -> bool {
    let letters = || cues.iter().flat_map(|c| c.2.chars()).filter(|c| c.is_alphabetic());
    let total = letters().count();
    total > 0 && letters().filter(|&c| is_hangul(c)).count() * 2 >= total
}

struct Job {
    video: String,
    source: Source,
    server: PathBuf,
    model: &'static Item,
    device: u8,
    /// 동시에 번역하는 줄 수
    slots: usize,
    ffmpeg: Option<PathBuf>,
}

thread_local! {
    /// 번역을 시작할 때 골라져 있던 자막 트랙(중간에 그만두면 되돌린다)
    static ORIGINAL_SID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// 지금 영상을 번역 중이면 그 방식(true = 실시간)
pub fn current_job_live() -> Option<bool> {
    let video = CUR_PATH.with(|c| c.borrow().clone());
    let g = sh();
    (g.running && same_path(&g.video, &video)).then_some(g.live)
}

/// 번역 시작(메뉴·단축키)
pub fn start(live: bool, force: bool) {
    let video = CUR_PATH.with(|c| c.borrow().clone());
    if video.is_empty() || crate::get().idle {
        osd("재생 중인 파일이 없습니다");
        return;
    }
    if video.contains("://") {
        osd("인터넷 스트림은 자막 번역을 지원하지 않습니다");
        return;
    }
    if current_job_live().is_some_and(|now| now != live) {
        sh().live = live;
        osd(if live { "실시간 번역으로 바꿨습니다" } else { "전체 번역으로 바꿨습니다" });
        crate::poke();
        return;
    }
    if running() {
        osd("이미 자막을 번역하는 중입니다 - 메뉴에서 취소할 수 있습니다");
        return;
    }
    if subgen::progress_percent().is_some() {
        osd("자막 생성이 끝난 뒤에 번역할 수 있습니다");
        return;
    }
    let source = match current_source(&video) {
        Ok(s) => s,
        Err(e) => {
            osd(e);
            return;
        }
    };
    if !force {
        if let Some(ko) = saved(&out_name(&video, &source)) {
            subgen::load_srt(&ko);
            osd("번역해 둔 자막을 불러왔습니다");
            crate::poke();
            return;
        }
    }
    launch(video, source, live, false);
}

/// 자막 생성이 끝난 뒤의 자동 번역
pub fn start_generated(video: String, srt: PathBuf) {
    if !running() {
        launch(video, Source::File(srt), false, true);
    }
}

/// auto 이면 구성 요소가 없어도 안내 창 대신 OSD 만 보여 준다
fn launch(video: String, source: Source, live: bool, auto: bool) {
    let (Some(engine), Some(model)) = (engine(), model()) else {
        if auto {
            osd("번역 구성 요소가 없어 자동 번역을 건너뜁니다");
            return;
        }
        let owner = crate::get().main;
        let text = "자막 번역에 필요한 구성 요소(번역 엔진, 번역 모델)가 없습니다.\n\n구성 요소 관리 창을 열까요?";
        let yes = unsafe { crate::settings::confirm(owner, TITLE, text, "열기", "취소") };
        crate::poke();
        if yes {
            unsafe { crate::settings::open_translate_components(owner) };
        }
        return;
    };
    ORIGINAL_SID.with(|s| *s.borrow_mut() = with_mpv_r(|m| m.get_property::<String>("sid").ok()).flatten());
    let _ = std::fs::remove_file(live_path());
    {
        let mut g = sh();
        *g = Shared::new();
        g.running = true;
        g.live = live;
        g.pos = (crate::get().pos.max(0.0) * 1000.0) as u64;
        g.video = video.clone();
        g.source = Some(source.clone());
    }
    let kind = if live { "실시간 번역" } else { "전체 번역" };
    osd(&format!("{kind}을 시작합니다 ({})", model.name));
    let slots = match PARALLEL[parallel_index()] {
        0 => suggested_lines(),
        n => n,
    };
    let job = Job { video, source, server: comp::target(engine), model, device: device(), slots, ffmpeg: subgen::ffmpeg_path() };
    std::thread::spawn(move || {
        let result = run(&job);
        let mut g = sh();
        kill(&mut g);
        if let Some(mut c) = g.child.take() {
            let _ = c.wait();
        }
        let outcome = match result {
            _ if g.cancel => Outcome::Cancelled,
            Ok(Some(srt)) => Outcome::Done { video: job.video.clone(), srt },
            Ok(None) => Outcome::Korean,
            Err(e) => Outcome::Failed(e),
        };
        // 로그는 실패했을 때만 원인 확인용으로 남긴다(서버가 끝난 뒤라 지울 수 있다)
        if !matches!(outcome, Outcome::Failed(_)) {
            remove_log();
        }
        g.running = false;
        g.result = Some(outcome);
    });
}

/// 서식 표시(<i>, <font ...>, {\an8})를 뺀다
fn strip_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(['<', '{']) {
        let close = if rest.as_bytes()[i] == b'<' { '>' } else { '}' };
        let inner = &rest[i + 1..];
        match inner.find(close).filter(|_| inner.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '\\')) {
            Some(j) => {
                out.push_str(&rest[..i]);
                rest = &inner[j + 1..];
            }
            None => {
                out.push_str(&rest[..=i]);
                rest = inner;
            }
        }
    }
    out + rest
}

/// 원본을 SRT 글로 읽는다
fn read_source(job: &Job) -> Result<String, String> {
    if let Source::File(f) = &job.source {
        if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("srt")) {
            let data = std::fs::read(f).map_err(|e| format!("자막 파일을 읽을 수 없습니다: {e}"))?;
            if let Ok(text) = String::from_utf8(data) {
                return Ok(text);
            }
        }
    }
    let ffmpeg = job.ffmpeg.as_ref().ok_or("이 자막을 읽으려면 ffmpeg 가 필요합니다. 구성 요소 관리 창에서 받아 주세요.")?;
    let tmp = std::env::temp_dir().join(format!("MD_Player_tr_{}.srt", std::process::id()));
    let mut c = Command::new(ffmpeg);
    c.args(["-nostdin", "-v", "error", "-y", "-i"]);
    match &job.source {
        Source::File(f) => c.arg(f),
        Source::Track(n) => c.arg(&job.video).arg("-map").arg(format!("0:{n}")),
    };
    c.args(["-f", "srt"]).arg(&tmp);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    let child = c.spawn().map_err(|e| format!("ffmpeg 를 실행하지 못했습니다: {e}"))?;
    {
        let mut g = sh();
        g.child = Some(child);
        if g.cancel {
            kill(&mut g);
        }
    }
    let ok = loop {
        let state = sh().child.as_mut().map(Child::try_wait);
        match state {
            Some(Ok(None)) => std::thread::sleep(Duration::from_millis(50)),
            Some(Ok(Some(s))) => break s.success(),
            _ => break false,
        }
    };
    sh().child = None;
    let text = std::fs::read_to_string(&tmp);
    let _ = std::fs::remove_file(&tmp);
    text.ok().filter(|_| ok).ok_or_else(|| String::from("자막을 읽지 못했습니다. 문자 인코딩이 UTF-8 이 아닐 수 있습니다."))
}

// --- 작업 본체 (별도 스레드)

fn log_path() -> PathBuf {
    exe_dir().join("MD_Player_translate.log")
}

fn remove_log() {
    let _ = std::fs::remove_file(log_path());
}

fn log_tail() -> String {
    let text = String::from_utf8_lossy(&std::fs::read(log_path()).unwrap_or_default()).into_owned();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(5)..].join("\n")
}

fn server_error(what: &str) -> String {
    format!("{what}\n\n동시 번역 1줄로도 실패했습니다. 그래픽 메모리가 부족하면 더 작은 모델을 선택하거나 연산 장치를 CPU만으로 바꿔 주세요.\n\n[마지막 출력]\n{}\n\n로그: {}", log_tail(), log_path().display())
}

fn exited() -> bool {
    sh().child.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None)))
}

fn start_server(job: &Job, slots: usize) -> Result<SocketAddr, String> {
    let addr = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| format!("통신 포트를 열 수 없습니다: {e}"))?;
    let mut c = Command::new(&job.server);
    c.current_dir(comp::llm_root().join("models"));
    c.arg("-m").arg(job.model.key);
    c.args(["--host", "127.0.0.1", "--port", &addr.port().to_string(), "-c", &(slots * 2048).to_string(), "-np", &slots.to_string()]);
    match job.device {
        DEV_GPU => {
            c.args(["-ngl", "all", "--fit", "off"]);
        }
        DEV_CPU => {
            c.args(["--device", "none"]);
        }
        _ => {}
    }
    let mut path = vec![comp::llm_root().join("cuda-runtime")];
    path.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    if let Ok(p) = std::env::join_paths(path) {
        c.env("PATH", p);
    }
    let log = std::fs::File::create(log_path()).ok();
    let out = |f: &Option<std::fs::File>| f.as_ref().and_then(|f| f.try_clone().ok()).map_or_else(Stdio::null, Stdio::from);
    c.stdin(Stdio::null()).stdout(out(&log)).stderr(out(&log));
    c.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    let child = c.spawn().map_err(|e| format!("번역 엔진을 실행하지 못했습니다: {e}"))?;
    {
        let mut g = sh();
        g.child = Some(child);
        if g.cancel {
            kill(&mut g);
        }
    }
    let begin = Instant::now();
    loop {
        if cancelled() {
            return Err(String::new());
        }
        if exited() {
            return Err(server_error("번역 모델을 읽지 못했습니다."));
        }
        if matches!(http(addr, "GET", "/health", "", Duration::from_secs(5)), Ok((200, _))) {
            return Ok(addr);
        }
        if begin.elapsed() > LOAD_LIMIT {
            return Err(server_error("번역 모델을 읽는 시간이 너무 오래 걸립니다."));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// 작은 HTTP 요청(이 PC 안의 llama-server 전용)
fn http(addr: SocketAddr, method: &str, path: &str, body: &str, limit: Duration) -> std::io::Result<(u16, String)> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
    s.set_read_timeout(Some(limit))?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw)?;
    parse_response(&raw).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "응답 형식 오류"))
}

fn parse_response(raw: &[u8]) -> Option<(u16, String)> {
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..at]).to_ascii_lowercase();
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    let mut rest = &raw[at + 4..];
    if !head.contains("transfer-encoding: chunked") {
        return Some((status, String::from_utf8_lossy(rest).into_owned()));
    }
    let mut body = Vec::new();
    loop {
        let end = rest.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&rest[..end]).ok()?.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            return Some((status, String::from_utf8_lossy(&body).into_owned()));
        }
        body.extend_from_slice(rest.get(end + 2..end + 2 + size)?);
        rest = rest.get(end + 4 + size..)?;
    }
}

fn prompt(context: &[String], text: &str) -> String {
    if context.is_empty() {
        format!("Translate the following text into Korean. Note that you should only output the translated result without any additional explanation:\n{text}")
    } else {
        format!("[Background Information]\n{}\nPlease translate the following text into Korean, taking the provided background information into consideration. Only output the translated result without any additional explanation.\n[Source Text]\n{text}", context.join("\n"))
    }
}

/// 앞 문맥까지 같이 번역해 버린 것처럼 보이는 답
fn suspicious(source: &str, answer: &str) -> bool {
    answer.is_empty() || answer.contains('[') && !source.contains('[') || answer.chars().count() > source.chars().count() * 3 + 40
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn ask(addr: SocketAddr, moe: bool, content: String) -> Result<String, String> {
    let (top_p, top_k, penalty) = if moe { (1.0, 0, 1.0) } else { (0.6, 20, 1.05) };
    let body = serde_json::json!({
        "messages": [{ "role": "user", "content": content }],
        "temperature": 0.7, "top_p": top_p, "top_k": top_k, "repeat_penalty": penalty, "max_tokens": 512,
    });
    let (status, text) = http(addr, "POST", "/v1/chat/completions", &body.to_string(), Duration::from_secs(300)).map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("HTTP {status}: {}", text.chars().take(200).collect::<String>()));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    v["choices"][0]["message"]["content"].as_str().map(one_line).ok_or_else(|| String::from("응답에 번역문이 없습니다"))
}

/// 다음에 번역할 줄
fn next_line(taken: &[bool], ends: &[u64], from: Option<u64>) -> Option<usize> {
    let ahead = from.and_then(|p| (0..taken.len()).find(|&i| !taken[i] && ends[i] > p));
    ahead.or_else(|| taken.iter().position(|t| !t))
}

/// 여러 줄을 동시에 번역한다
fn translate_lines(
    lines: &[String],
    out: &Mutex<Vec<Option<String>>>,
    workers: usize,
    pick: impl Fn(&[bool]) -> Option<usize> + Sync,
    ask: impl Fn(&[String], &str) -> Result<String, String> + Sync,
    progress: impl Fn(usize) + Sync,
    stop: impl Fn() -> bool + Sync,
) -> Result<(), String> {
    let lock = || out.lock().unwrap_or_else(|e| e.into_inner());
    let taken: Vec<bool> = lock().iter().map(Option::is_some).collect();
    let taken = Mutex::new(taken);
    let error = Mutex::new(None::<String>);
    let failed = || error.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    let work = || loop {
        if stop() || failed() {
            return;
        }
        let i = {
            let mut t = taken.lock().unwrap_or_else(|e| e.into_inner());
            let Some(i) = pick(&t) else { return };
            t[i] = true;
            i
        };
        let (source, context) = (&lines[i], &lines[i.saturating_sub(CONTEXT)..i]);
        let answer = ask(context, source).and_then(|a| if suspicious(source, &a) && !context.is_empty() { ask(&[], source) } else { Ok(a) });
        match answer {
            Ok(a) => {
                let done = {
                    let mut o = lock();
                    o[i] = Some(a);
                    o.iter().filter(|x| x.is_some()).count()
                };
                progress(done);
            }
            Err(e) => {
                error.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e);
                return;
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            scope.spawn(work);
        }
    });
    match error.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// 번역된 줄만 바꾼 자막
fn merged(cues: &[subgen::Cue], places: &[usize], answers: &[Option<String>]) -> Vec<subgen::Cue> {
    let mut out = cues.to_vec();
    for (&i, answer) in places.iter().zip(answers) {
        if let Some(a) = answer.as_ref().filter(|a| !a.is_empty()) {
            out[i].2 = a.clone();
        }
    }
    out
}

/// 실시간 번역의 중간 결과 저장 상태
#[derive(Default)]
struct LiveOut {
    /// 파일에 이미 쓴 줄
    written: Vec<bool>,
    last: Option<Instant>,
}

/// 중간 결과를 저장한다
fn write_live(state: &mut LiveOut, cues: &[subgen::Cue], places: &[usize], answers: &[Option<String>]) {
    let (live, pos) = {
        let g = sh();
        (g.live, g.pos)
    };
    if !live {
        return;
    }
    state.written.resize(answers.len(), false);
    let (mut fresh, mut soon) = (false, false);
    for (j, &i) in places.iter().enumerate() {
        if answers[j].is_some() && !state.written[j] {
            fresh = true;
            soon |= cues[i].1 > pos && cues[i].0 < pos + 20_000;
        }
    }
    let waited = state.last.map(|t| t.elapsed());
    let due = |secs: f32| waited.is_none_or(|w| w.as_secs_f32() >= secs);
    if !fresh || !(soon && due(1.5) || state.last.is_some() && due(20.0)) {
        return;
    }
    let path = live_path();
    let part = path.with_extension("part");
    if std::fs::write(&part, subgen::write_srt(&merged(cues, places, answers))).is_ok() && std::fs::rename(&part, &path).is_ok() {
        for (w, a) in state.written.iter_mut().zip(answers) {
            *w = a.is_some();
        }
        state.last = Some(Instant::now());
        sh().update = true;
    }
}

/// 실패하면 동시 번역 줄 수를 절반으로 줄여 다시 시도한다(4 → 2 → 1)
fn retry_fewer<T>(
    mut slots: usize,
    mut attempt: impl FnMut(usize) -> Result<T, String>,
    stop: impl Fn() -> bool,
    mut before_retry: impl FnMut(usize),
) -> Result<T, String> {
    loop {
        match attempt(slots) {
            Err(_) if slots > 1 && !stop() => {
                slots /= 2;
                before_retry(slots);
            }
            result => return result,
        }
    }
}

/// 다시 시도하기 전: 서버를 끝까지 종료해 그래픽 메모리를 돌려받고 진행 상황을 처음으로 되돌린다
fn reset_for_retry(slots: usize) {
    let child = sh().child.take();
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    let mut g = sh();
    g.since = None;
    g.retry = Some(slots);
}

/// 번역해서 저장한 파일
fn run(job: &Job) -> Result<Option<PathBuf>, String> {
    let cues = subgen::parse_srt(&strip_tags(&read_source(job)?));
    if cues.is_empty() {
        return Err("번역할 자막 내용이 없습니다.".to_string());
    }
    if mostly_korean(&cues) {
        return Ok(None);
    }
    let (places, lines): (Vec<usize>, Vec<String>) =
        cues.iter().enumerate().map(|(i, c)| (i, one_line(&c.2))).filter(|(_, t)| t.chars().any(char::is_alphabetic)).unzip();
    sh().total = lines.len();
    let moe = job.model.key.contains("A3B");
    let ends: Vec<u64> = places.iter().map(|&i| cues[i].1).collect();
    let answers = Mutex::new(vec![None; lines.len()]);
    let live_out = Mutex::new(LiveOut::default());
    let attempt = |slots: usize| -> Result<(), String> {
        let addr = start_server(job, slots)?;
        {
            let mut g = sh();
            g.since = Some(Instant::now());
            g.base = g.done;
        }
        translate_lines(
            &lines,
            &answers,
            slots,
            |taken| {
                let from = {
                    let g = sh();
                    g.live.then_some(g.pos)
                };
                next_line(taken, &ends, from)
            },
            |context, source| ask(addr, moe, prompt(context, source)).map_err(|e| server_error(&format!("번역하지 못했습니다: {e}"))),
            |n| {
                {
                    let mut g = sh();
                    g.done = g.done.max(n);
                }
                let snapshot = answers.lock().unwrap_or_else(|e| e.into_inner()).clone();
                write_live(&mut live_out.lock().unwrap_or_else(|e| e.into_inner()), &cues, &places, &snapshot);
            },
            cancelled,
        )
    };
    retry_fewer(job.slots, attempt, cancelled, reset_for_retry)?;
    if cancelled() {
        return Err(String::new());
    }
    let out = merged(&cues, &places, &answers.into_inner().unwrap_or_else(|e| e.into_inner()));
    let text = subgen::write_srt(&out);
    let ko = out_name(&job.video, &job.source);
    if std::fs::write(&ko, &text).is_ok() {
        return Ok(Some(ko));
    }
    let dir = exe_dir().join("subs");
    let _ = std::fs::create_dir_all(&dir);
    let fallback = dir.join(ko.file_name().unwrap_or_default());
    std::fs::write(&fallback, &text).map(|_| Some(fallback)).map_err(|e| format!("번역 자막을 저장할 수 없습니다: {e}"))
}

// --- 메인 스레드 쪽 처리

pub fn on_new_file(path: &str) {
    let leave = {
        let g = sh();
        g.running && g.live && !same_path(&g.video, path)
    };
    if leave {
        cancel();
    }
    let want = !path.is_empty() && !path.contains("://");
    PENDING.with(|p| *p.borrow_mut() = want.then(|| (path.to_string(), Instant::now())));
}

/// 파일을 열었을 때 골라진 자막의 번역본이 있으면 바꿔 보여 준다
fn prefer_translated() {
    let Some((path, since)) = PENDING.with(|p| p.borrow().clone()) else { return };
    if since.elapsed() < Duration::from_millis(2000) {
        return;
    }
    PENDING.with(|p| p.borrow_mut().take());
    if CUR_PATH.with(|c| *c.borrow() != path) {
        return;
    }
    let Some(Ok(source)) = selected_track(&path) else { return };
    if matches!(&source, Source::File(f) if original_of(&path, f).is_some()) {
        return;
    }
    let Some(ko) = saved(&out_name(&path, &source)) else { return };
    let shown = with_mpv_r(|m| m.get_property::<String>("sub-visibility").ok()).flatten();
    subgen::load_srt(&ko);
    if shown.as_deref() == Some("no") {
        mpv_cmd("set", &["sub-visibility", "no"]);
    }
}

/// 실시간 번역의 중간 결과를 화면에 반영한다
fn apply_live() {
    let path = live_path().to_string_lossy().into_owned();
    let Some(id) = subgen::find_sub(&path) else {
        mpv_cmd("sub-add", &[path.as_str(), "select", "실시간 번역"]);
        mpv_cmd("set", &["sub-visibility", "yes"]);
        osd("번역 자막을 표시합니다");
        return;
    };
    let sid = with_mpv_r(|m| m.get_property::<String>("sid").ok()).flatten();
    mpv_cmd("sub-reload", &[&id.to_string()]);
    if let Some(v) = sid.filter(|v| *v != id.to_string()) {
        mpv_cmd("set", &["sid", &v]);
    }
}

/// 중간 결과 자막을 치운다
fn drop_live(restore: bool) {
    let path = live_path();
    if let Some(id) = subgen::find_sub(&path.to_string_lossy()) {
        let showing = with_mpv_r(|m| m.get_property::<String>("sid").ok()).flatten() == Some(id.to_string());
        mpv_cmd("sub-remove", &[&id.to_string()]);
        if let Some(sid) = ORIGINAL_SID.with(|s| s.borrow().clone()).filter(|_| restore && showing) {
            mpv_cmd("set", &["sid", &sid]);
        }
    }
    let _ = std::fs::remove_file(path);
}

/// 메인 스레드에서 주기적으로 호출
pub fn tick() -> bool {
    prefer_translated();
    let (retry, result, update) = {
        let mut g = sh();
        if g.running {
            g.pos = (crate::get().pos.max(0.0) * 1000.0) as u64;
        }
        let here = same_path(&g.video, &CUR_PATH.with(|c| c.borrow().clone()));
        let update = std::mem::take(&mut g.update) && g.running && g.live && !g.cancel && here;
        (g.retry.take(), g.result.take(), update)
    };
    if update {
        apply_live();
    }
    let mut changed = false;
    if let Some(n) = retry.filter(|_| result.is_none()) {
        osd(&format!("번역에 실패해 동시 번역 {n}줄로 다시 시도합니다"));
        changed = true;
    }
    if let Some(r) = result {
        changed = true;
        match r {
            Outcome::Done { video, srt } => {
                if same_path(&CUR_PATH.with(|c| c.borrow().clone()), &video) {
                    subgen::load_srt(&srt);
                    drop_live(false);
                    osd("자막 번역 완료 - 번역 자막을 적용했습니다");
                } else {
                    drop_live(false);
                    osd("자막 번역 완료");
                }
            }
            Outcome::Cancelled => {
                drop_live(true);
                osd("자막 번역을 취소했습니다");
            }
            Outcome::Korean => osd("이미 한국어 자막입니다"),
            Outcome::Failed(msg) => {
                drop_live(true);
                osd("자막 번역 실패");
                unsafe { crate::settings::notify(crate::get().main, TITLE, &msg) };
                crate::poke();
            }
        }
    }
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
    fn live_starts_at_position() {
        let ends = [10, 20, 30, 40];
        assert_eq!(next_line(&[false; 4], &ends, Some(25)), Some(2));
        assert_eq!(next_line(&[false, false, true, true], &ends, Some(25)), Some(0));
        assert_eq!(next_line(&[true; 4], &ends, Some(25)), None);
    }

    #[test]
    fn parallel_keeps_order() {
        let lines: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
        let ask = |context: &[String], source: &str| {
            std::thread::sleep(Duration::from_millis((source.len() % 3) as u64 * 2));
            Ok(format!("{source}/{}", context.len()))
        };
        let out = Mutex::new(vec![None; lines.len()]);
        translate_lines(&lines, &out, 4, |t| next_line(t, &[], None), ask, |_| {}, || false).unwrap();
        let out: Vec<String> = out.into_inner().unwrap().into_iter().map(Option::unwrap).collect();
        assert_eq!(out[0], "line 0/0");
        assert_eq!(out[49], "line 49/3");
        assert!(out.iter().enumerate().all(|(i, t)| t.starts_with(&format!("line {i}/"))));
        let fail = |_: &[String], s: &str| if s == "line 7" { Err("x".to_string()) } else { Ok(s.to_string()) };
        let out = Mutex::new(vec![None; lines.len()]);
        assert_eq!(translate_lines(&lines, &out, 4, |t| next_line(t, &[], None), fail, |_| {}, || false), Err("x".to_string()));
    }

    #[test]
    fn retry_halves_lines() {
        let run = |start: usize, works_at: usize, stopped: bool| {
            let mut tried = Vec::new();
            let result = retry_fewer(
                start,
                |n| {
                    tried.push(n);
                    if n <= works_at { Ok(n) } else { Err("x".to_string()) }
                },
                || stopped,
                |_| {},
            );
            (result.ok(), tried)
        };
        assert_eq!(run(4, 8, false), (Some(4), vec![4]));
        assert_eq!(run(4, 2, false), (Some(2), vec![4, 2]));
        assert_eq!(run(8, 1, false), (Some(1), vec![8, 4, 2, 1]));
        assert_eq!(run(6, 0, false), (None, vec![6, 3, 1]));
        assert_eq!(run(4, 0, true), (None, vec![4]));
    }

    #[test]
    fn suggested() {
        const G: u64 = 1_073_741_824;
        assert_eq!(suggest(DEV_AUTO, 8 * G, 5_150_000_000), 4);
        assert_eq!(suggest(DEV_AUTO, 8 * G, 1_350_000_000), 6);
        assert_eq!(suggest(DEV_AUTO, 6 * G, 5_150_000_000), 2);
        assert_eq!(suggest(DEV_AUTO, 24 * G, 5_150_000_000), 8);
        assert_eq!(suggest(DEV_CPU, 24 * G, 5_150_000_000), 1);
        assert_eq!(suggest(DEV_AUTO, 0, 5_150_000_000), 1);
    }

    #[test]
    fn responses() {
        assert_eq!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"), Some((200, "ok".into())));
        assert_eq!(parse_response(b"HTTP/1.1 503 X\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\n\r\n"), Some((503, "abc".into())));
        assert_eq!(parse_response(b"HTTP/1.1 200 OK"), None);
    }

    #[test]
    fn korean_and_names() {
        let cue = |t: &str| vec![(0, 1, t.to_string())];
        assert!(mostly_korean(&cue("안녕하세요 OK")));
        assert!(!mostly_korean(&cue("Hello there")));
        assert!(!mostly_korean(&cue("♪ 123")));
        assert!(ko_name(Path::new("movie.2024.ai.srt")).ends_with("movie.2024.ai.ko.srt"));
        assert!(ko_name(Path::new("movie.en.ass")).ends_with("movie.en.tr.ko.srt"));
        assert_eq!(strip_tags("<i>Hi</i> {\\an8}a < b <c"), "Hi a < b <c");
        assert!(suspicious("Hi.", ""));
        assert!(!suspicious("Hi.", "안녕."));
    }
}
