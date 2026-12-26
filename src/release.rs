//! 마무리와 배포
//!
//! - 예기치 않은 오류(panic)를 MD_Player_error.log 에 기록하고 안내 창을 띄운다(창 없는 프로그램이라 그냥 사라지는 것을 막는다).
//! - libmpv-2.dll 이 없거나 불러올 수 없을 때, 윈도우의 영문 시스템 오류 대신 이유를 설명하는 안내 창을 띄운다.
//! - 정보 창(버전, mpv/FFmpeg 버전, 라이선스 안내)과 라이선스 폴더 열기.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL,
};

use crate::{exe_dir, poke, st, with_mpv_r};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// --- 오류 기록

/// 오류 기록 파일 위치
fn log_path() -> PathBuf {
    let p = exe_dir().join("MD_Player_error.log");
    let ok = std::fs::OpenOptions::new().create(true).append(true).open(&p).is_ok();
    if ok {
        p
    } else {
        std::env::temp_dir().join("MD_Player_error.log")
    }
}

/// 유닉스 시각(초)을 "YYYY-MM-DD HH:MM:SS UTC" 로 바꾼다(외부 크레이트 없이)
fn utc_stamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rem / 3600, (rem % 3600) / 60, rem % 60)
}

/// 오류 기록 파일에 한 항목을 덧붙인다
pub fn log_error(text: &str) {
    let p = log_path();
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        // 오래된 기록이 끝없이 커지지 않도록 512KB를 넘으면 처음부터 다시 쓴다
        if f.metadata().map(|m| m.len() > 512 * 1024).unwrap_or(false) {
            drop(f);
            if let Ok(mut f2) = std::fs::File::create(&p) {
                let _ = writeln!(f2, "[{}] v{VERSION}\n{text}\n", utc_stamp());
            }
            return;
        }
        let _ = writeln!(f, "[{}] v{VERSION}\n{text}\n", utc_stamp());
    }
}

/// panic(프로그램 내부 오류)이 나면 기록하고 안내한다
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            String::from("(알 수 없는 오류)")
        };
        log_error(&format!("panic: {msg}\n위치: {loc}"));
        let text = format!(
            "예기치 않은 오류가 발생해 프로그램을 종료합니다.\n\n{msg}\n\n자세한 내용은 아래 파일에 기록했습니다.\n{}",
            log_path().display()
        );
        unsafe {
            MessageBoxW(HWND::default(), &HSTRING::from(text), w!("MD 플레이어 오류"), MB_OK | MB_ICONERROR);
        }
    }));
}

// --- libmpv 사전 점검

// PE_BEGIN DLL 파일의 가져오기 표를 읽어, 로드할 때 바로 필요한 DLL 이름들을 돌려준다(지연 로드는 빼고)
fn pe_imports(d: &[u8]) -> Vec<String> {
    let u16at = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32at = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let read = || -> Option<Vec<String>> {
        let pe = u32at(0x3C)?;
        if d.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let nsec = u16at(pe + 6)?;
        let opt = pe + 24;
        let dirs = opt + if u16at(opt)? == 0x20B { 112 } else { 96 };
        let table = u32at(dirs + 8)?;
        let secs = opt + u16at(pe + 20)?;
        let off = |rva: usize| -> Option<usize> {
            (0..nsec).find_map(|i| {
                let h = secs + i * 40;
                let (va, size, raw) = (u32at(h + 12)?, u32at(h + 16)?, u32at(h + 20)?);
                (rva >= va && rva < va + size).then(|| rva - va + raw)
            })
        };
        let mut at = off(table)?;
        let mut names = Vec::new();
        loop {
            let name = u32at(at + 12)?;
            if name == 0 {
                break;
            }
            let n = off(name)?;
            let len = d.get(n..)?.iter().position(|&c| c == 0)?;
            names.push(String::from_utf8_lossy(&d[n..n + len]).into_owned());
            at += 20;
        }
        Some(names)
    };
    read().unwrap_or_default()
}
// PE_END

fn can_load(name: &str) -> bool {
    unsafe { LoadLibraryW(&HSTRING::from(name)) }.is_ok()
}

/// path 가 필요로 하는 DLL 중 불러올 수 없는 것을 찾는다
fn find_missing(path: &std::path::Path, seen: &mut Vec<String>, out: &mut Vec<String>) {
    let Ok(data) = std::fs::read(path) else { return };
    for name in pe_imports(&data) {
        let key = name.to_ascii_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if can_load(&name) {
            continue;
        }
        let sys = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32");
        match [exe_dir().join(&name), sys.join(&name)].into_iter().find(|f| f.exists()) {
            Some(f) => {
                let before = out.len();
                find_missing(&f, seen, out);
                if out.len() == before {
                    out.push(format!("{name} (파일은 있으나 불러오기 실패)"));
                }
            }
            None => out.push(name),
        }
    }
}

/// libmpv-2.dll 을 프로그램 폴더에서 먼저 불러 본다
pub fn check_libmpv() -> bool {
    let p = exe_dir().join("libmpv-2.dll");
    let r = unsafe { LoadLibraryW(&HSTRING::from(p.to_string_lossy().as_ref())) };
    match r {
        Ok(_) => true,
        Err(e) => {
            let exists = p.exists();
            log_error(&format!("libmpv-2.dll 불러오기 실패: {e}\n경로: {} (파일 있음: {exists})", p.display()));
            let mut missing = Vec::new();
            if exists {
                find_missing(&p, &mut Vec::new(), &mut missing);
            }
            let why = if !missing.is_empty() {
                log_error(&format!("없는 DLL: {}", missing.join(", ")));
                format!(
                    "이 윈도우에 아래 DLL 이 없습니다(그래픽 드라이버가 없는 PC, 경량화한 WinPE 등).\n\
                     같은 버전 윈도우의 64비트 파일을 MD_Player.exe 옆에 두고 다시 실행해 주세요.\n\n{}",
                    missing.join("\n")
                )
            } else if exists {
                "파일은 있지만 불러올 수 없습니다.\n\
                 - MD_Player.exe 와 libmpv-2.dll 의 비트 수(64비트)가 같은지\n\
                 - 파일이 손상되지 않았는지 확인해 주세요."
                    .to_string()
            } else {
                "MD_Player.exe 와 같은 폴더에 libmpv-2.dll 이 없습니다.\n\
                 libmpv-2.dll 을 MD_Player.exe 옆에 두고 다시 실행해 주세요."
                    .to_string()
            };
            let text = format!("동영상 재생 엔진(libmpv-2.dll)을 불러올 수 없습니다.\n\n{why}\n\n찾은 위치: {}", p.display());
            unsafe {
                crate::settings::notify(HWND::default(), "MD 플레이어", &text);
            }
            false
        }
    }
}

// --- 정보 창, 폴더/페이지 열기

pub(crate) fn shell_open(target: &str) {
    unsafe {
        let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(target), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn open_licenses_folder() {
    let dir = exe_dir().join("licenses");
    let target = if dir.is_dir() { dir } else { exe_dir() };
    shell_open(target.to_string_lossy().as_ref());
}

/// 정보 창: 버전, 무료 소프트웨어 안내, 라이선스 안내, 공식 사이트·후원 링크. [라이선스 폴더]를 누르면 폴더를 연다.
pub fn show_about(main: HWND) {
    let mpv_ver = with_mpv_r(|m| m.get_property::<String>("mpv-version").unwrap_or_default()).unwrap_or_default();
    let ff_ver = with_mpv_r(|m| m.get_property::<String>("ffmpeg-version").unwrap_or_default()).unwrap_or_default();
    let shown = |s: String| if s.is_empty() { String::from("(알 수 없음)") } else { s };
    let text = format!(
        "MD 플레이어 {VERSION}\n\
         libmpv 기반 동영상 플레이어\n\n\
         재생 엔진: {}\n\
         FFmpeg: {}\n\n\
         이 프로그램은 GNU GPL v3 로 배포되는 무료 소프트웨어입니다.\n\
         개인, 기업, 관공서, 학교 등 누구나 자유롭게 사용할 수 있으며 자유롭게 배포할 수도 있습니다.\n\n\
         본 프로그램은 있는 그대로(AS IS) 제공되며, 특정 목적에 대한 적합성이나 오류 없음을 보증하지\n않습니다.\n\n\
         본 프로그램의 사용 또는 사용 불능으로 인해 발생하는 데이터 손실, 시스템 오류 등 모든 직·간접적\n손해에 대해 제작자는 어떠한 책임도 지지 않으며, 사용에 따른 모든 책임은 사용자에게 있습니다.\n\n\
         자막 자동 생성(Whisper)에 필요한 엔진·모델·ffmpeg 는 설정창 자막 탭의 \"구성 요소 관리\"에서\n내려받습니다.\n\
         재생 엔진(libmpv-2.dll)과 FFmpeg 는 함께 들어 있는 DLL 빌드의 라이선스(GPL 또는 LGPL)를 따릅니다.\n사용한 구성 요소와 라이선스 안내는 licenses 폴더의 파일을 확인해 주세요.",
        shown(mpv_ver),
        shown(ff_ver)
    );
    let links = [
        ("공식 사이트: ", "https://metdol.tistory.com", "https://metdol.tistory.com"),
        ("GitHub: ", "https://github.com/Matdol12345/MD_Player", "https://github.com/Matdol12345/MD_Player"),
        ("", "커피 한 잔 후원하기", "https://metdol.tistory.com/entry/%ED%9B%84%EC%9B%90%ED%95%98%EA%B8%B0"),
    ];
    st(|s| s.modal = true);
    let r = unsafe { crate::settings::about_dialog(main, "MD 플레이어 정보", &text, "라이선스 폴더", "닫기", &links, "Copyright (C) 2026 MatDol. GNU GPL v3") };
    st(|s| s.modal = false);
    poke();
    if r {
        open_licenses_folder();
    }
}

/// 재생 엔진 초기화에 실패했을 때의 안내(원인 기록 포함)
pub fn mpv_init_failed(owner: HWND, err: &str) {
    log_error(&format!("libmpv 초기화 실패: {err}"));
    let text = format!(
        "재생 엔진(libmpv) 초기화에 실패했습니다.\n\n{err}\n\n\
         그래픽 드라이버 문제일 수 있습니다. MD_Player.ini 에 gpu_api=d3d11 을 적고 다시 실행해 보세요.\n\
         자세한 내용은 아래 파일에 기록했습니다.\n{}",
        log_path().display()
    );
    unsafe {
        crate::settings::notify(owner, "MD 플레이어 오류", &text);
    }
}
