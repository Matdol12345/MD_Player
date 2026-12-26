//! 자막 생성 구성 요소(엔진·모델·ffmpeg)의 목록, 다운로드, 설치, 삭제

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Security::Cryptography::{BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCRYPT_HASH_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE};

use crate::exe_dir;

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Engine,
    Model,
    Vad,
    Ffmpeg,
    /// YouTube 주소에서 영상 주소를 얻는 프로그램
    Ytdlp,
    /// yt-dlp 가 YouTube 를 풀 때 쓰는 JavaScript 실행기
    Deno,
    /// 자막 번역 엔진(llama.cpp 의 llama-server)
    LlmEngine,
    /// CUDA 번역 엔진이 쓰는 NVIDIA 런타임 DLL
    LlmRuntime,
    /// 번역 모델(.gguf)
    LlmModel,
    /// Transcribe 실행기(CrispASR)
    T2Engine,
    /// Transcribe 모델(.gguf)
    T2Model,
}

#[derive(Clone, Copy)]
pub enum Check {
    Sha1(&'static str),
    Sha256(&'static str),
    /// 배포처가 함께 올려 두는 SHA-256 파일의 주소(계속 새 버전으로 바뀌는 파일용)
    Sha256Url(&'static str),
    /// 여러 파일의 해시가 적힌 목록의 주소와, 그 안에서 찾을 파일 이름
    Sha256List(&'static str, &'static str),
}

pub struct Item {
    pub kind: Kind,
    /// 엔진은 폴더 이름, 모델·VAD 는 파일 이름, ffmpeg 는 실행 파일 이름
    pub key: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    /// 받는 크기(표시용)
    pub bytes: u64,
    pub url: &'static str,
    pub check: Check,
}

macro_rules! engine_url {
    ($f:literal) => {
        concat!("https://github.com/ggml-org/whisper.cpp/releases/download/b5907/", $f)
    };
}
macro_rules! model_url {
    ($f:literal) => {
        concat!("https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/", $f)
    };
}

macro_rules! crispasr_url {
    ($f:literal) => {
        concat!("https://github.com/CrispStrobe/CrispASR/releases/download/v0.8.61/", $f)
    };
}

pub static ITEMS: &[Item] = &[
    Item { kind: Kind::Engine, key: "cuda12", name: "CUDA 12.4 (권장)", desc: "NVIDIA 그래픽카드", bytes: 735_571_214,
        url: engine_url!("whisper-bin-win-cuda-12.4.0-x64.zip"), check: Check::Sha256("34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039") },
    Item { kind: Kind::Engine, key: "cuda11", name: "CUDA 11.8", desc: "NVIDIA 그래픽카드 (12.4가 안 될 때)", bytes: 766_166_703,
        url: engine_url!("whisper-bin-win-cuda-11.8.0-x64.zip"), check: Check::Sha256("0ac127220f4f2f97b93a183327a67d177cdbd8c755f0d5c91b56fda7196eff77") },
    Item { kind: Kind::Engine, key: "blas", name: "BLAS", desc: "CPU 가속", bytes: 21_955_392,
        url: engine_url!("whisper-blas-bin-x64.zip"), check: Check::Sha256("98a4691eb23a3a2afe91b0773bea5b2b4bcd5e7432a49e588724e84268711f11") },
    Item { kind: Kind::Engine, key: "cpu", name: "CPU", desc: "모든 PC", bytes: 9_168_428,
        url: engine_url!("whisper-bin-x64.zip"), check: Check::Sha256("ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b") },
    Item { kind: Kind::Model, key: "ggml-tiny.bin", name: "tiny", desc: "가장 빠름, 정확도 낮음", bytes: 77_691_713,
        url: model_url!("ggml-tiny.bin"), check: Check::Sha1("bd577a113a864445d4c299885e0cb97d4ba92b5f") },
    Item { kind: Kind::Model, key: "ggml-base.bin", name: "base", desc: "빠름", bytes: 147_951_465,
        url: model_url!("ggml-base.bin"), check: Check::Sha1("465707469ff3a37a2b9b8d8f89f2f99de7299dac") },
    Item { kind: Kind::Model, key: "ggml-small.bin", name: "small", desc: "보통", bytes: 487_601_967,
        url: model_url!("ggml-small.bin"), check: Check::Sha1("55356645c2b361a969dfd0ef2c5a50d530afd8d5") },
    Item { kind: Kind::Model, key: "ggml-large-v3-turbo-q5_0.bin", name: "large-v3-turbo-q5_0 (권장)", desc: "정확하고 빠름", bytes: 574_041_195,
        url: model_url!("ggml-large-v3-turbo-q5_0.bin"), check: Check::Sha1("e050f7970618a659205450ad97eb95a18d69c9ee") },
    Item { kind: Kind::Model, key: "ggml-medium.bin", name: "medium", desc: "정확함, 느림", bytes: 1_533_763_059,
        url: model_url!("ggml-medium.bin"), check: Check::Sha1("fd9727b6e1217c2f614f9b698455c4ffd82463b4") },
    Item { kind: Kind::Model, key: "ggml-large-v3-turbo.bin", name: "large-v3-turbo", desc: "정확함", bytes: 1_624_555_275,
        url: model_url!("ggml-large-v3-turbo.bin"), check: Check::Sha1("4af2b29d7ec73d781377bfd1758ca957a807e941") },
    Item { kind: Kind::Model, key: "ggml-large-v3.bin", name: "large-v3", desc: "가장 정확함, 가장 느림", bytes: 3_095_033_483,
        url: model_url!("ggml-large-v3.bin"), check: Check::Sha1("ad82bf6a9043ceed055076d0fd39f5f186ff8062") },
    Item { kind: Kind::Vad, key: "ggml-silero-v5.1.2.bin", name: "VAD (무음 구간 감지)", desc: "모델을 받을 때 함께 받음", bytes: 885_098,
        url: "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v5.1.2.bin",
        check: Check::Sha256("29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf") },
    Item { kind: Kind::Ffmpeg, key: "ffmpeg.exe", name: "ffmpeg", desc: "영상에서 소리 추출 · gyan.dev essentials 빌드(GPLv3)", bytes: 113_000_000,
        url: "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
        check: Check::Sha256Url("https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip.sha256") },
    Item { kind: Kind::Ytdlp, key: "yt-dlp.exe", name: "yt-dlp", desc: "YouTube 영상 주소 가져오기", bytes: 18_000_000,
        url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        check: Check::Sha256List("https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS", "yt-dlp.exe") },
    Item { kind: Kind::Deno, key: "deno.exe", name: "deno", desc: "yt-dlp 가 쓰는 JavaScript 실행기", bytes: 45_000_000,
        url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
        check: Check::Sha256Url("https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum") },
    Item { kind: Kind::LlmEngine, key: "cuda", name: "llama.cpp CUDA 12.4 (권장)", desc: "NVIDIA 그래픽카드", bytes: 377_413_169,
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13145/llama-b13145-bin-win-cuda-12.4-x64.zip",
        check: Check::Sha256("6f442388f1c6c97cebe249298d46b9b3dd34314b48532a1a2ab3c569b2c8d5ed") },
    Item { kind: Kind::LlmEngine, key: "vulkan", name: "llama.cpp Vulkan", desc: "AMD · Intel 등 그 밖의 그래픽카드", bytes: 38_782_789,
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13145/llama-b13145-bin-win-vulkan-x64.zip",
        check: Check::Sha256("fb1c536678ac01fb08246789acf1d80010ff6be6b805fd429e0f13e64db8f0f9") },
    Item { kind: Kind::LlmRuntime, key: "cublas64_12.dll", name: "CUDA 런타임", desc: "CUDA 엔진을 받을 때 함께 받음", bytes: 391_443_627,
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13145/cudart-llama-bin-win-cuda-12.4-x64.zip",
        check: Check::Sha256("8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6") },
    Item { kind: Kind::LlmModel, key: "Hy-MT3-1.8B-Q4_K_M.gguf", name: "Hy-MT3 1.8B", desc: "가장 빠름", bytes: 1_350_000_000,
        url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf",
        check: Check::Sha256("bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942") },
    Item { kind: Kind::LlmModel, key: "Hy-MT3-7B-Q4_K_M.gguf", name: "Hy-MT3 7B", desc: "정확함", bytes: 5_150_000_000,
        url: "https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q4_K_M.gguf",
        check: Check::Sha256("e08a5098918c6615e1a84fbe714637237bfdc832e17761bdde4bb65878eb17c9") },
    Item { kind: Kind::LlmModel, key: "Hy-MT3-30B-A3B-Q4_K_M.gguf", name: "Hy-MT3 30B-A3B", desc: "가장 정확함", bytes: 19_500_000_000,
        url: "https://huggingface.co/tencent/Hy-MT3-30B-A3B-GGUF/resolve/f42e8581c94e4d1b2259d6171fa199a7fae56edd/Hy-MT3-30B-A3B-Q4_K_M.gguf",
        check: Check::Sha256("6e301af0e6d374ff16953dd61665c53e2993ef0b439e2d5ee28f1b6f6570bfea") },
    Item { kind: Kind::T2Engine, key: "cuda", name: "CrispASR CUDA 12.8 (권장)", desc: "NVIDIA 그래픽카드", bytes: 839_228_921,
        url: crispasr_url!("crispasr-windows-x86_64-cuda.zip"), check: Check::Sha256("4c12cfab5e9cd416c0a122fcee177cd4d955c30ab48f86af5b49923a8ae2d363") },
    Item { kind: Kind::T2Engine, key: "cuda126", name: "CrispASR CUDA 12.6", desc: "구형 NVIDIA (GTX 10 시리즈 등)", bytes: 786_265_246,
        url: crispasr_url!("crispasr-windows-x86_64-cuda126.zip"), check: Check::Sha256("653fd35bbb3fedeccfb320f48052045d359460d6d0ea981977347449a4b6d02b") },
    Item { kind: Kind::T2Engine, key: "cpu", name: "CrispASR CPU", desc: "AVX2 지원 CPU", bytes: 10_057_571,
        url: crispasr_url!("crispasr-windows-x86_64-cpu.zip"), check: Check::Sha256("35dcb2920a5b0f8f2f9c4f70245baa3ba02b3ad67658e6415273898bb9ae7dee") },
    Item { kind: Kind::T2Model, key: "cohere-transcribe-2-q5_k.gguf", name: "Transcribe (2B Q5_K)", desc: "정확함, 그래픽카드 권장", bytes: 1_517_371_360,
        url: "https://huggingface.co/cstr/cohere-transcribe-2.0-GGUF/resolve/2965d8452a2b9f951439f66bc287ec469a4118af/cohere-transcribe-2-q5_k.gguf",
        check: Check::Sha256("f13ebce25f139a2cff7055b185a54238bc63f47f849ca41cedc5592a9761bb41") },
    Item { kind: Kind::T2Model, key: "cohere-transcribe-2-nano-q5_k.gguf", name: "Transcribe Nano (Q5_K)", desc: "가볍고 빠름, CPU용", bytes: 339_000_000,
        url: "https://huggingface.co/cstr/cohere-transcribe-2.0-nano-GGUF/resolve/9a191d6b52e9f34aeb69411cb801c0ec4931f857/cohere-transcribe-2-nano-q5_k.gguf",
        check: Check::Sha256("3382370e11f8bc6bf69e98873af20fc8fdb04f30bdc57521640f740405f5acbe") },
];

// --- 위치

pub fn root() -> PathBuf {
    exe_dir().join("whisper")
}

fn download_dir() -> PathBuf {
    root().join("download")
}

/// Transcribe 구성 요소의 위치
pub fn t2_root() -> PathBuf {
    exe_dir().join("transcribe")
}

/// 자막 번역 구성 요소의 위치
pub fn llm_root() -> PathBuf {
    exe_dir().join("translate")
}

/// 이 프로그램이 내려받아 설치하는 파일의 위치(설치 여부와 삭제의 기준)
pub fn target(it: &Item) -> PathBuf {
    match it.kind {
        Kind::Engine => root().join("engine").join(it.key).join("whisper-cli.exe"),
        Kind::Model | Kind::Vad => root().join("models").join(it.key),
        Kind::Ffmpeg => root().join("ffmpeg").join(it.key),
        Kind::Ytdlp | Kind::Deno => crate::ytdl::dir().join(it.key),
        Kind::LlmEngine => llm_root().join("engine").join(it.key).join("llama-server.exe"),
        Kind::LlmRuntime => llm_root().join("cuda-runtime").join(it.key),
        Kind::LlmModel => llm_root().join("models").join(it.key),
        Kind::T2Engine => t2_root().join("engine").join(it.key).join("crispasr.exe"),
        Kind::T2Model => t2_root().join("models").join(it.key),
    }
}

pub fn installed(it: &Item) -> bool {
    target(it).is_file()
}

/// 설치한 파일을 지운다
pub fn remove(it: &Item) -> Result<(), String> {
    let t = target(it);
    let r = match it.kind {
        Kind::Engine | Kind::LlmEngine | Kind::LlmRuntime | Kind::T2Engine => t.parent().map_or(Ok(()), std::fs::remove_dir_all),
        _ => std::fs::remove_file(&t),
    };
    if it.kind == Kind::Ffmpeg {
        let _ = std::fs::remove_file(t.with_file_name("LICENSE.txt"));
    }
    r.map_err(|e| format!("지우지 못했습니다. 사용 중인 파일인지 확인해 주세요. ({e})"))
}

// --- PC 사양과 번역 모델 권장 표시

/// (전용 그래픽 메모리, 일반 메모리) 바이트
pub fn hardware() -> (u64, u64) {
    static HW: std::sync::OnceLock<(u64, u64)> = std::sync::OnceLock::new();
    *HW.get_or_init(|| (video_memory(), system_memory()))
}

/// 전용 메모리가 가장 큰 그래픽카드의 용량
fn video_memory() -> u64 {
    let mut best = 0;
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return 0 };
        let mut n = 0;
        while let Ok(adapter) = factory.EnumAdapters1(n) {
            n += 1;
            if let Ok(d) = adapter.GetDesc1() {
                if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                    best = best.max(d.DedicatedVideoMemory as u64);
                }
            }
        }
    }
    best
}

fn system_memory() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        m.ullTotalPhys
    } else {
        0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// 그래픽카드에 다 올라가는 모델 가운데 가장 큰 것
    Best,
    /// 그래픽카드에 다 올라가지만 더 큰 모델도 올라감
    Light,
    /// 일반 메모리를 함께 써야 함
    Shared,
    No,
}

/// 모델 파일 말고도 필요한 메모리(문맥·작업 공간)의 어림값
const LLM_EXTRA: u64 = 1_500_000_000;
/// 윈도우와 다른 프로그램 몫으로 남겨 둘 일반 메모리
const RAM_KEEP: u64 = 6_000_000_000;

fn fit_of(size: u64, sizes: &[u64], vram: u64, ram: u64) -> Fit {
    let on_gpu = |s: u64| s + LLM_EXTRA <= vram;
    let in_memory = |s: u64| s + LLM_EXTRA <= vram + ram.saturating_sub(RAM_KEEP);
    if on_gpu(size) {
        if sizes.iter().any(|&s| s > size && on_gpu(s)) {
            Fit::Light
        } else {
            Fit::Best
        }
    } else if in_memory(size) {
        if !sizes.iter().any(|&s| on_gpu(s)) && sizes.iter().all(|&s| s >= size) {
            Fit::Best
        } else {
            Fit::Shared
        }
    } else {
        Fit::No
    }
}

/// 번역 모델이 이 PC 에 맞는 정도
pub fn model_fit(it: &Item) -> Fit {
    let sizes: Vec<u64> = ITEMS.iter().filter(|x| x.kind == Kind::LlmModel).map(|x| x.bytes).collect();
    let (vram, ram) = hardware();
    fit_of(it.bytes, &sizes, vram, ram)
}

// --- 진행 상태

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Idle,
    /// 받는 중: (받은 크기, 전체 크기, 초당 바이트)
    Loading(u64, u64, u64),
    Verifying(u8),
    Extracting,
    Failed(String),
}

impl State {
    pub fn busy(&self) -> bool {
        matches!(self, State::Loading(..) | State::Verifying(_) | State::Extracting)
    }
}

struct Slot {
    state: State,
    cancel: bool,
    child: Option<Child>,
}

struct Shared {
    slots: Vec<Slot>,
    /// 메인 창이 OSD 로 띄울 알림
    messages: Vec<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { slots: Vec::new(), messages: Vec::new() });

fn sh() -> MutexGuard<'static, Shared> {
    let mut g = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    while g.slots.len() < ITEMS.len() {
        g.slots.push(Slot { state: State::Idle, cancel: false, child: None });
    }
    g
}

pub fn state(i: usize) -> State {
    sh().slots.get(i).map_or(State::Idle, |s| s.state.clone())
}

pub fn take_messages() -> Vec<String> {
    std::mem::take(&mut sh().messages)
}

fn set_state(i: usize, s: State) {
    sh().slots[i].state = s;
}

fn cancelled(i: usize) -> bool {
    sh().slots[i].cancel
}

pub fn cancel(i: usize) {
    let mut g = sh();
    let s = &mut g.slots[i];
    if s.state.busy() {
        s.cancel = true;
        if let Some(c) = s.child.as_mut() {
            let _ = c.kill();
        }
    } else {
        s.state = State::Idle;
    }
}

/// 프로그램 종료 시: 받는 중인 작업을 멈추고 임시 파일을 지운다
pub fn shutdown() {
    let mut busy = Vec::new();
    {
        let mut g = sh();
        for (i, s) in g.slots.iter_mut().enumerate() {
            if s.state.busy() {
                s.cancel = true;
                if let Some(c) = s.child.as_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                busy.push(i);
            }
        }
    }
    for i in busy {
        clean(i);
    }
    let _ = std::fs::remove_dir(download_dir());
}

// --- 내려받기

/// 다운로드를 시작한다
pub fn start(i: usize) {
    let Some(it) = ITEMS.get(i) else { return };
    {
        let mut g = sh();
        if g.slots[i].state.busy() {
            return;
        }
        g.slots[i] = Slot { state: State::Loading(0, it.bytes, 0), cancel: false, child: None };
    }
    std::thread::spawn(move || {
        let result = run(i, &ITEMS[i]);
        clean(i);
        let _ = std::fs::remove_dir(download_dir());
        let mut g = sh();
        let was_cancelled = g.slots[i].cancel;
        g.slots[i].child = None;
        g.slots[i].state = match result {
            _ if was_cancelled => State::Idle,
            Ok(()) => {
                g.messages.push(format!("다운로드 완료: {}", ITEMS[i].name));
                State::Idle
            }
            Err(e) => {
                g.messages.push(format!("다운로드 실패: {}", ITEMS[i].name));
                State::Failed(e)
            }
        };
    });
    if it.kind == Kind::Model && !crate::subgen::vad_available() {
        if let Some(v) = ITEMS.iter().position(|x| x.kind == Kind::Vad) {
            start(v);
        }
    }
    if it.kind == Kind::LlmEngine && it.key == "cuda" {
        if let Some(r) = ITEMS.iter().position(|x| x.kind == Kind::LlmRuntime && !installed(x)) {
            start(r);
        }
    }
}

/// 임시 파일 이름(프로그램을 여러 개 띄워도 겹치지 않게 프로세스 번호를 붙인다)
fn tmp_name(i: usize, ext: &str) -> String {
    format!("{}_{i}.{ext}", std::process::id())
}

fn clean(i: usize) {
    let d = download_dir();
    for ext in ["part", "head", "sha"] {
        let _ = std::fs::remove_file(d.join(tmp_name(i, ext)));
    }
    let _ = std::fs::remove_dir_all(d.join(tmp_name(i, "x")));
}

/// Windows 에 들어 있는 도구(PATH 의 다른 프로그램이 걸리지 않게 System32 에서 찾는다)
fn system_tool(name: &str) -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let p = Path::new(&root).join("System32").join(name);
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("{name} 이 없습니다. Windows 10 (1803) 이상이 필요합니다."))
    }
}

/// 자식 프로세스를 실행하고 끝날 때까지 기다린다
fn run_child(i: usize, mut cmd: Command, mut tick: impl FnMut()) -> Result<(), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd.spawn().map_err(|e| format!("실행하지 못했습니다: {e}"))?;
    let err = child.stderr.take();
    {
        let mut g = sh();
        if g.slots[i].cancel {
            let _ = child.kill();
        }
        g.slots[i].child = Some(child);
    }
    let reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(mut e) = err {
            let _ = e.read_to_end(&mut b);
        }
        String::from_utf8_lossy(&b).trim().to_string()
    });
    let ok = loop {
        let done = match sh().slots[i].child.as_mut() {
            Some(c) => match c.try_wait() {
                Ok(Some(s)) => Some(s.success()),
                Ok(None) => None,
                Err(_) => Some(false),
            },
            None => Some(false),
        };
        if let Some(ok) = done {
            break ok;
        }
        tick();
        std::thread::sleep(Duration::from_millis(100));
    };
    sh().slots[i].child = None;
    let msg = reader.join().unwrap_or_default();
    if ok {
        Ok(())
    } else {
        Err(msg.lines().last().unwrap_or("알 수 없는 오류").to_string())
    }
}

fn curl(dir: &Path, url: &str, out: &str, head: Option<&str>) -> Result<Command, String> {
    let mut c = Command::new(system_tool("curl.exe")?);
    c.current_dir(dir);
    c.args(["--location", "--fail", "--silent", "--show-error", "--retry", "2", "--connect-timeout", "30", "--speed-limit", "1", "--speed-time", "60"]);
    if let Some(h) = head {
        c.args(["--dump-header", h]);
    }
    c.args(["--output", out, url]);
    Ok(c)
}

/// 응답 머리글에서 실제 파일(200 응답)의 Content-Length. 리디렉션 응답의 값은 쓰지 않는다
fn content_length(head: &str) -> Option<u64> {
    let (mut ok, mut len) = (false, None);
    for l in head.lines() {
        if l.starts_with("HTTP/") {
            ok = l.split_whitespace().nth(1) == Some("200");
        } else if let Some((k, v)) = l.split_once(':') {
            if ok && k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse::<u64>().ok();
            }
        }
    }
    len
}

fn is_sha256(t: &str) -> bool {
    t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit())
}

/// 해시 파일에서 SHA-256 값을 찾는다
fn parse_sha256(text: &str) -> Option<String> {
    text.split_whitespace().find(|t| is_sha256(t)).map(|t| t.to_ascii_lowercase())
}

/// 여러 파일이 적힌 목록에서 name 의 SHA-256 값을 찾는다
fn parse_sha256_list(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        let (hash, file) = (w.next()?, w.next()?);
        (file.trim_start_matches('*') == name && is_sha256(hash)).then(|| hash.to_ascii_lowercase())
    })
}

fn run(i: usize, it: &Item) -> Result<(), String> {
    let dir = download_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("프로그램 폴더에 쓸 수 없습니다. 쓰기 가능한 폴더로 옮겨 주세요. ({e})"))?;
    clean(i);
    let (part, head) = (tmp_name(i, "part"), tmp_name(i, "head"));

    let (sha1, want) = match it.check {
        Check::Sha1(h) => (true, h.to_string()),
        Check::Sha256(h) => (false, h.to_string()),
        Check::Sha256Url(u) => {
            let f = tmp_name(i, "sha");
            run_child(i, curl(&dir, u, &f, None)?, || {}).map_err(|e| format!("확인 파일을 받지 못했습니다: {e}"))?;
            let text = std::fs::read_to_string(dir.join(&f)).map_err(|e| e.to_string())?;
            (false, parse_sha256(&text).ok_or("확인 파일의 형식이 다릅니다.")?)
        }
        Check::Sha256List(u, name) => {
            let f = tmp_name(i, "sha");
            run_child(i, curl(&dir, u, &f, None)?, || {}).map_err(|e| format!("확인 파일을 받지 못했습니다: {e}"))?;
            let text = std::fs::read_to_string(dir.join(&f)).map_err(|e| e.to_string())?;
            (false, parse_sha256_list(&text, name).ok_or("확인 파일의 형식이 다릅니다.")?)
        }
    };

    let (part_path, head_path) = (dir.join(&part), dir.join(&head));
    let mut total = it.bytes;
    let mut marks: Vec<(Instant, u64)> = vec![(Instant::now(), 0)];
    run_child(i, curl(&dir, it.url, &part, Some(&head))?, || {
        let got = std::fs::metadata(&part_path).map_or(0, |m| m.len());
        if let Some(n) = std::fs::read_to_string(&head_path).ok().and_then(|h| content_length(&h)) {
            total = n;
        }
        let now = Instant::now();
        marks.push((now, got));
        while marks.len() > 2 && now.duration_since(marks[1].0) > Duration::from_secs(3) {
            marks.remove(0);
        }
        let secs = now.duration_since(marks[0].0).as_secs_f64();
        let speed = if secs > 0.5 { (got.saturating_sub(marks[0].1) as f64 / secs) as u64 } else { 0 };
        set_state(i, State::Loading(got, total.max(got), speed));
    })
    .map_err(|e| format!("받지 못했습니다: {e}"))?;

    set_state(i, State::Verifying(0));
    let got = hash_file(&part_path, sha1, |p| {
        set_state(i, State::Verifying(p));
        !cancelled(i)
    })?;
    if !got.eq_ignore_ascii_case(&want) {
        return Err("받은 파일이 원본과 다릅니다. 다시 받아 주세요.".to_string());
    }

    install(i, it, &dir, &part)
}

fn install(i: usize, it: &Item, dir: &Path, part: &str) -> Result<(), String> {
    let dest = target(it);
    let parent = dest.parent().ok_or("설치 위치가 잘못되었습니다.")?;
    let fail = |e: std::io::Error| format!("설치하지 못했습니다: {e}");
    if matches!(it.kind, Kind::Model | Kind::Vad | Kind::Ytdlp | Kind::LlmModel | Kind::T2Model) {
        std::fs::create_dir_all(parent).map_err(fail)?;
        let _ = std::fs::remove_file(&dest);
        return std::fs::rename(dir.join(part), &dest).map_err(fail);
    }
    set_state(i, State::Extracting);
    let x = tmp_name(i, "x");
    std::fs::create_dir_all(dir.join(&x)).map_err(fail)?;
    let mut c = Command::new(system_tool("tar.exe")?);
    c.current_dir(dir);
    c.args(["-xf", part, "-C", x.as_str()]);
    run_child(i, c, || {}).map_err(|e| format!("압축을 풀지 못했습니다: {e}"))?;
    let exe = match it.kind {
        Kind::Engine => "whisper-cli.exe",
        Kind::Deno => "deno.exe",
        Kind::LlmEngine => "llama-server.exe",
        Kind::LlmRuntime => "cublas64_12.dll",
        Kind::T2Engine => "crispasr.exe",
        _ => "ffmpeg.exe",
    };
    let found = find_file(&dir.join(&x), exe, 4).ok_or_else(|| format!("압축 파일 안에 {exe} 가 없습니다."))?;
    if cancelled(i) {
        return Ok(());
    }
    if matches!(it.kind, Kind::Engine | Kind::LlmEngine | Kind::LlmRuntime | Kind::T2Engine) {
        let from = found.parent().ok_or("압축 파일의 구조가 다릅니다.")?;
        if let Some(up) = parent.parent() {
            std::fs::create_dir_all(up).map_err(fail)?;
        }
        if parent.exists() {
            std::fs::remove_dir_all(parent).map_err(fail)?;
        }
        rename_retry(from, parent).map_err(fail)
    } else {
        std::fs::create_dir_all(parent).map_err(fail)?;
        let _ = std::fs::remove_file(&dest);
        std::fs::rename(&found, &dest).map_err(fail)?;
        // 라이선스 파일은 ffmpeg 압축에만 들어 있다
        if let Some(l) = find_file(&dir.join(&x), "LICENSE", 3) {
            let _ = std::fs::copy(l, parent.join("LICENSE.txt"));
        }
        Ok(())
    }
}

/// 방금 푼 파일은 백신 검사 때문에 잠깐 잠길 수 있어서 몇 번 다시 시도한다
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..20 {
        if std::fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    std::fs::rename(from, to)
}

fn find_file(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let mut subs = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            subs.push(p);
        } else if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    subs.iter().find_map(|s| find_file(s, name, depth - 1))
}

/// 파일의 SHA-1 / SHA-256 (Windows CNG)
fn hash_file(path: &Path, sha1: bool, mut progress: impl FnMut(u8) -> bool) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let total = f.metadata().map(|m| m.len()).unwrap_or(0).max(1);
    let err = || "파일 검사를 할 수 없습니다.".to_string();
    unsafe {
        let mut h = BCRYPT_HASH_HANDLE::default();
        let alg = if sha1 { BCRYPT_SHA1_ALG_HANDLE } else { BCRYPT_SHA256_ALG_HANDLE };
        if BCryptCreateHash(alg, &mut h, None, None, 0).is_err() {
            return Err(err());
        }
        let mut buf = vec![0u8; 1 << 20];
        let (mut done, mut last) = (0u64, 0u8);
        let read = loop {
            match f.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if BCryptHashData(h, &buf[..n], 0).is_err() {
                        break Err(err());
                    }
                    done += n as u64;
                    let pct = (done * 100 / total).min(100) as u8;
                    if pct != last {
                        last = pct;
                        if !progress(pct) {
                            break Err("취소했습니다.".to_string());
                        }
                    }
                }
                Err(e) => break Err(e.to_string()),
            }
        };
        let mut out = vec![0u8; if sha1 { 20 } else { 32 }];
        let finished = BCryptFinishHash(h, &mut out, 0).is_ok();
        let _ = BCryptDestroyHash(h);
        read?;
        if !finished {
            return Err(err());
        }
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommend() {
        let sizes = [1_350_000_000, 5_150_000_000, 19_500_000_000];
        let all = |vram: u64, ram: u64| sizes.map(|s| fit_of(s, &sizes, vram * 1_073_741_824, ram * 1_073_741_824));
        assert_eq!(all(8, 32), [Fit::Light, Fit::Best, Fit::Shared]);
        assert_eq!(all(8, 16), [Fit::Light, Fit::Best, Fit::No]);
        assert_eq!(all(24, 32), [Fit::Light, Fit::Light, Fit::Best]);
        assert_eq!(all(0, 16), [Fit::Best, Fit::Shared, Fit::No]);
    }

    #[test]
    fn catalog() {
        for it in ITEMS {
            assert!(it.url.starts_with("https://"));
            assert!(it.url.is_ascii());
            match it.check {
                Check::Sha1(h) => assert!(h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()), "{}", it.key),
                Check::Sha256(h) => assert!(h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()), "{}", it.key),
                Check::Sha256Url(u) => assert!(u.starts_with("https://")),
                Check::Sha256List(u, name) => assert!(u.starts_with("https://") && !name.is_empty()),
            }
        }
    }

    #[test]
    fn headers() {
        let h = "HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\nHTTP/1.1 200 OK\r\ncontent-length: 885098\r\n\r\n";
        assert_eq!(content_length(h), Some(885_098));
        assert_eq!(content_length("HTTP/1.1 200 OK\r\n"), None);
        let s = "A".repeat(64);
        assert_eq!(parse_sha256(&format!("{s}  file.zip\n")), Some("a".repeat(64)));
        assert_eq!(parse_sha256("<html>"), None);
        let h = "B".repeat(64);
        assert_eq!(parse_sha256(&format!("Algorithm : SHA256\r\nHash      : {h}\r\nPath      : x.zip\r\n")), Some("b".repeat(64)));
        let list = format!("{}  yt-dlp\n{}  yt-dlp.exe\n", "c".repeat(64), "d".repeat(64));
        assert_eq!(parse_sha256_list(&list, "yt-dlp.exe"), Some("d".repeat(64)));
        assert_eq!(parse_sha256_list(&list, "none"), None);
    }
}
