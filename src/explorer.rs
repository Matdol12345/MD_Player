// 탐색기 연동 — 설정창 "탐색기 연동" 탭이 쓰는 파일 연결 / 탐색기 우클릭 메뉴

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

use windows::core::{w, IUnknown, IUnknown_Vtbl, Interface, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::Foundation::{HANDLE, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND};
use windows::Win32::Security::{InitializeSecurityDescriptor, SetSecurityDescriptorDacl, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR};
use windows::Win32::System::Com::{
    CLSIDFromString, CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetKeySecurity, RegSetValueExW, HKEY,
    HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, KEY_WRITE, REG_NONE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{
    ApplicationAssociationRegistration, AssocQueryStringW, IApplicationAssociationRegistration, SHChangeNotify, ShellExecuteW, AL_EFFECTIVE, ASSOCSTR_EXECUTABLE,
    ASSOCSTR_FRIENDLYAPPNAME, AT_FILEEXTENSION, SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, IsWindow, SW_SHOWNORMAL};

// --- 확장자 표 (main.rs 의 VIDEO_EXTS 와 같은 순서·같은 개수)
pub struct ExtInfo {
    pub ext: &'static str,
    pub desc: &'static str,
}

/// 앞쪽 17개는 동영상, 나머지 7개는 음악 (설정창 "탐색기 연동" 탭의 구역 나눔과 같다)
pub const EXTS: [ExtInfo; 24] = [
    ExtInfo { ext: "mp4", desc: "MP4 동영상" },
    ExtInfo { ext: "mkv", desc: "Matroska 동영상" },
    ExtInfo { ext: "avi", desc: "AVI 동영상" },
    ExtInfo { ext: "mov", desc: "QuickTime 동영상" },
    ExtInfo { ext: "wmv", desc: "Windows Media 동영상" },
    ExtInfo { ext: "flv", desc: "Flash 동영상" },
    ExtInfo { ext: "webm", desc: "WebM 동영상" },
    ExtInfo { ext: "ts", desc: "MPEG-TS 동영상" },
    ExtInfo { ext: "m2ts", desc: "Blu-ray 동영상 (M2TS)" },
    ExtInfo { ext: "mts", desc: "AVCHD 동영상" },
    ExtInfo { ext: "mpg", desc: "MPEG 동영상" },
    ExtInfo { ext: "mpeg", desc: "MPEG 동영상" },
    ExtInfo { ext: "m4v", desc: "MPEG-4 동영상" },
    ExtInfo { ext: "3gp", desc: "3GP 동영상" },
    ExtInfo { ext: "ogv", desc: "Ogg 동영상" },
    ExtInfo { ext: "vob", desc: "DVD 동영상" },
    ExtInfo { ext: "rmvb", desc: "RealMedia 동영상" },
    ExtInfo { ext: "mp3", desc: "MP3 음악" },
    ExtInfo { ext: "flac", desc: "FLAC 음악" },
    ExtInfo { ext: "wav", desc: "WAV 음악" },
    ExtInfo { ext: "m4a", desc: "M4A 음악" },
    ExtInfo { ext: "aac", desc: "AAC 음악" },
    ExtInfo { ext: "ogg", desc: "Ogg 음악" },
    ExtInfo { ext: "opus", desc: "Opus 음악" },
];
const N: usize = EXTS.len();
const _: () = assert!(N == crate::VIDEO_EXTS.len(), "VIDEO_EXTS 를 바꾸면 explorer.rs 의 EXTS 도 같이 바꿀 것");

const PROG_GENERIC: &str = "MD_Player.Video"; // 예전 버전이 쓰던 공용 ProgID (예전에 연결한 것을 위해 남겨 둔다)
const PREV_KEY: &str = "Software\\MD_Player\\FileAssocPrev"; // 연결하기 전의 확장자 기본값 기록
const SHELL_VERB: &str = "MD_Player";
const PROG_NAME: &str = "MD 플레이어 미디어 파일"; // 탐색기에 보이는 파일 종류 이름
const SHELL_TEXT: &str = "MD 플레이어로 재생";

fn prog_id(k: usize) -> String {
    format!("MD_Player.{}", EXTS[k].ext)
}

fn ext_dot(k: usize) -> String {
    format!(".{}", EXTS[k].ext)
}

// --- 상태 (설정창이 읽는다)
const OFF: AtomicBool = AtomicBool::new(false);
static ON: [AtomicBool; N] = [OFF; N]; // 지금 Windows 의 기본 앱이 MD_Player 인지 (예전 Rust 에서도 되도록 const 항목으로 채운다)
static SHELL_FOLDER_ON: AtomicBool = AtomicBool::new(false);
static SHELL_FILE_ON: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Default)]
struct Other {
    locked: bool, // 사용자가 Windows 설정에서 다른 앱을 직접 골라 둔 상태 (프로그램이 바꿀 수 없다)
    name: String, // MD_Player 가 아니라면 지금 기본 앱의 이름 (알 수 없으면 빈 글자)
    sig: String, // 기본 앱 이름을 조회했을 때의 설정 값 (같으면 이름을 다시 조회하지 않는다)
}

thread_local! {
    static OTHER: RefCell<Vec<Other>> = RefCell::new(vec![Other::default(); N]);
}

pub fn assoc_on(k: usize) -> bool {
    k < N && ON[k].load(Ordering::Relaxed)
}

/// 이 확장자의 기본 앱이 MD_Player 가 아닐 때 지금 기본 앱 이름 (알 수 없으면 빈 글자)
pub fn assoc_other(k: usize) -> String {
    if k >= N || assoc_on(k) {
        return String::new();
    }
    OTHER.with(|o| o.borrow()[k].name.clone())
}

pub fn shell_folder_on() -> bool {
    SHELL_FOLDER_ON.load(Ordering::Relaxed)
}

pub fn shell_file_on() -> bool {
    SHELL_FILE_ON.load(Ordering::Relaxed)
}

// --- 레지스트리 도우미
fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn exe_leaf() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| String::from("MD_Player.exe"))
}

fn open_command() -> String {
    format!("\"{}\" \"%1\"", exe_path())
}

fn icon_spec() -> String {
    format!("\"{}\",0", exe_path())
}

/// HKCU 에 문자열 값을 쓴다
unsafe fn rset(sub: &str, name: Option<&str>, value: &str) -> bool {
    rset_in(HKEY_CURRENT_USER, sub, name, value)
}

unsafe fn rset_in(root: HKEY, sub: &str, name: Option<&str>, value: &str) -> bool {
    let mut hk = HKEY::default();
    let sk = HSTRING::from(sub);
    if RegCreateKeyExW(root, &sk, 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut hk, None) != ERROR_SUCCESS {
        return false;
    }
    let v: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
    let nm = name.map(HSTRING::from);
    let namep = nm.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());
    let r = RegSetValueExW(hk, namep, 0, REG_SZ, Some(bytes));
    let _ = RegCloseKey(hk);
    r == ERROR_SUCCESS
}

/// 문자열 값을 읽는다
unsafe fn rget(root: HKEY, sub: &str, name: Option<&str>) -> String {
    let sk = HSTRING::from(sub);
    let nm = name.map(HSTRING::from);
    let namep = nm.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());
    let mut buf = [0u16; 1024];
    let mut cb = (buf.len() * 2) as u32;
    let r = RegGetValueW(root, &sk, namep, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut std::ffi::c_void), Some(&mut cb));
    if r != ERROR_SUCCESS {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn rget_cu(sub: &str, name: Option<&str>) -> String {
    rget(HKEY_CURRENT_USER, sub, name)
}

/// HKCU 아래 키를 통째로 지운다
unsafe fn rdel_tree(sub: &str) -> bool {
    let r = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(sub));
    r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
}

unsafe fn rdel_value(sub: &str, name: &str) {
    let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(sub), &HSTRING::from(name));
}

/// HKCU 아래 키를 지운다
unsafe fn rdel_tree_force(sub: &str) -> bool {
    let sk = HSTRING::from(sub);
    let r = RegDeleteTreeW(HKEY_CURRENT_USER, &sk);
    if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND {
        return true;
    }
    let mut hk = HKEY::default();
    if RegOpenKeyExW(HKEY_CURRENT_USER, &sk, 0, windows::Win32::System::Registry::REG_SAM_FLAGS(0x0006_0000), &mut hk) == ERROR_SUCCESS {
        let mut sd = SECURITY_DESCRIPTOR::default();
        let psd = PSECURITY_DESCRIPTOR(&mut sd as *mut SECURITY_DESCRIPTOR as *mut std::ffi::c_void);
        if InitializeSecurityDescriptor(psd, 1).is_ok() && SetSecurityDescriptorDacl(psd, true, None, false).is_ok() {
            let _ = RegSetKeySecurity(hk, DACL_SECURITY_INFORMATION, psd);
        }
        let _ = RegCloseKey(hk);
    }
    let r = RegDeleteTreeW(HKEY_CURRENT_USER, &sk);
    r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
}

fn notify() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None) };
}

fn com_init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    });
}

// --- 파일 연결
unsafe fn register_app() -> bool {
    let exe = exe_path();
    if exe.is_empty() {
        return false;
    }
    let cmd = open_command();
    let icon = icon_spec();
    let cls = "Software\\Classes\\";
    let mut ok = true;
    let prog = format!("{cls}{PROG_GENERIC}");
    ok = rset(&prog, None, PROG_NAME) && ok;
    ok = rset(&format!("{prog}\\DefaultIcon"), None, &icon) && ok;
    ok = rset(&format!("{prog}\\shell\\open\\command"), None, &cmd) && ok;
    let app = format!("{cls}Applications\\{}", exe_leaf());
    ok = rset(&app, Some("FriendlyAppName"), "MD 플레이어") && ok;
    ok = rset(&format!("{app}\\shell\\open\\command"), None, &cmd) && ok;
    for k in 0..N {
        rset(&format!("{app}\\SupportedTypes"), Some(&ext_dot(k)), "");
    }
    let cap = "Software\\MD_Player\\Capabilities"; // Windows 기본 앱 설정에 나타나게 한다
    ok = rset(cap, Some("ApplicationName"), "MD 플레이어") && ok;
    ok = rset(cap, Some("ApplicationDescription"), "동영상·음악 재생 프로그램") && ok;
    for k in 0..N {
        let id = prog_id(k);
        let key = format!("{cls}{id}");
        ok = rset(&key, None, PROG_NAME) && ok;
        ok = rset(&format!("{key}\\DefaultIcon"), None, &icon) && ok;
        ok = rset(&format!("{key}\\shell\\open\\command"), None, &cmd) && ok;
        rset(&format!("{cap}\\FileAssociations"), Some(&ext_dot(k)), &id);
    }
    ok = rset("Software\\RegisteredApplications", Some("MD_Player"), cap) && ok;
    ok
}

fn is_our_prog_id(id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let app_id = format!("Applications\\{}", exe_leaf());
    if id.eq_ignore_ascii_case(PROG_GENERIC) || id.eq_ignore_ascii_case(&app_id) {
        return true;
    }
    (0..N).any(|k| id.eq_ignore_ascii_case(&prog_id(k)))
}

/// UserChoiceLatest 에 기록된 ProgId. 최신 Windows 11 은 이 값을 UserChoiceLatest 바로 아래가 아니라 UserChoiceLatest\ProgId 라는 "하위 키" 안의 ProgId 값으로 넣는다
unsafe fn latest_prog_id(ext: &str) -> String {
    let fe = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoiceLatest");
    let v = rget_cu(&format!("{fe}\\ProgId"), Some("ProgId"));
    if v.is_empty() {
        rget_cu(&fe, Some("ProgId"))
    } else {
        v
    }
}

/// 사용자가 고른 기본 앱이 MD_Player 인지
unsafe fn user_choice_is_ours(ext: &str) -> (bool, bool) {
    let fe = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}");
    let a = rget_cu(&format!("{fe}\\UserChoice"), Some("ProgId"));
    let b = latest_prog_id(ext);
    let has = !a.is_empty() || !b.is_empty();
    if !has {
        return (false, false);
    }
    (is_our_prog_id(if b.is_empty() { &a } else { &b }), true)
}

fn full_path(p: &str) -> String {
    match std::fs::canonicalize(p) {
        Ok(c) => c.to_string_lossy().trim_start_matches("\\\\?\\").to_string(),
        Err(_) => p.to_string(),
    }
}

/// Windows 가 이 확장자를 실제로 여는 실행 파일 경로 (알 수 없으면 빈 글자)
unsafe fn effective_exe_path(ext: &str) -> String {
    let mut buf = [0u16; 520];
    let mut cch = buf.len() as u32;
    let flags = windows::Win32::UI::Shell::ASSOCF(0x0000_0020);
    if AssocQueryStringW(flags, ASSOCSTR_EXECUTABLE, &HSTRING::from(ext), w!("open"), PWSTR(buf.as_mut_ptr()), &mut cch).is_err() || buf[0] == 0 {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n]).trim_matches('"').to_string()
}

/// 1 = MD_Player 가 열린다, 0 = 다른 앱이 열린다, -1 = 알 수 없다
unsafe fn effective_exe_state(ext: &str) -> i32 {
    let exe = effective_exe_path(ext);
    if exe.is_empty() {
        return -1;
    }
    if full_path(&exe).eq_ignore_ascii_case(&full_path(&exe_path())) {
        1
    } else {
        0
    }
}

/// Windows 가 이 확장자의 "현재 기본 앱"으로 인정하는 ProgId
unsafe fn effective_prog_id(ext: &str) -> String {
    com_init();
    let reg: IApplicationAssociationRegistration = match CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER) {
        Ok(r) => r,
        Err(_) => return String::new(),
    };
    match reg.QueryCurrentDefault(&HSTRING::from(ext), AT_FILEEXTENSION, AL_EFFECTIVE) {
        Ok(p) if !p.is_null() => {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const std::ffi::c_void));
            s
        }
        _ => String::new(),
    }
}

/// 확장자 k 의 기본 앱이 MD_Player 인지 읽어 상태에 담는다
unsafe fn read_one(k: usize) {
    let ext = ext_dot(k);
    let (mut ours, has_choice) = user_choice_is_ours(&ext);
    let sig;
    if has_choice {
        let fe = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}");
        sig = format!("U:{}|{}", rget_cu(&format!("{fe}\\UserChoice"), Some("ProgId")), latest_prog_id(&ext));
    } else {
        let cls = rget(HKEY_CLASSES_ROOT, &ext, None);
        ours = is_our_prog_id(&cls);
        sig = format!("C:{cls}");
    }
    // 레지스트리 값(선택값 / 클래스 기본값)만으로 판단하지 않고, Windows 가 실제로 여는 실행 파일과도 맞춰 본다
    let eff = effective_exe_state(&ext);
    if eff == 0 {
        ours = false;
    } else if eff == 1 && !has_choice {
        ours = true;
    }
    // 위 판단으로 MD_Player 가 아니라고 나와도, Windows 가 지금 실제로 인정하는 기본 앱을 공식 API 로 한 번 더 확인한다
    if !ours {
        let pid = effective_prog_id(&ext);
        if is_our_prog_id(&pid) {
            ours = true;
        }
    }
    ON[k].store(ours, Ordering::Relaxed);
    OTHER.with(|o| {
        let mut o = o.borrow_mut();
        o[k].locked = has_choice && !ours;
        if ours {
            o[k].name.clear();
            o[k].sig.clear();
            return;
        }
        if sig == o[k].sig {
            return;
        }
        o[k].sig = sig;
        o[k].name.clear();
        let mut name = [0u16; 256];
        let mut cch = name.len() as u32;
        let flags = windows::Win32::UI::Shell::ASSOCF(0x0000_0020);
        if AssocQueryStringW(flags, ASSOCSTR_FRIENDLYAPPNAME, &HSTRING::from(ext.as_str()), w!("open"), PWSTR(name.as_mut_ptr()), &mut cch).is_ok() {
            let n = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            o[k].name = String::from_utf16_lossy(&name[..n]);
        }
    });
}

/// 지금 Windows 의 기본 앱 상태를 모든 확장자에 대해 다시 읽는다
pub unsafe fn assoc_refresh() {
    for k in 0..N {
        read_one(k);
    }
}

/// 확장자 k 를 MD_Player 에 연결한다 (응용 프로그램 등록은 먼저 되어 있어야 한다)
unsafe fn connect(k: usize) {
    let ext = ext_dot(k);
    let ext_key = format!("Software\\Classes\\{ext}");
    let mut hk = HKEY::default();
    if RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(format!("{ext_key}\\OpenWithProgids")), 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut hk, None) == ERROR_SUCCESS {
        let _ = RegSetValueExW(hk, &HSTRING::from(prog_id(k)), 0, REG_NONE, None);
        let _ = RegDeleteValueW(hk, &HSTRING::from(PROG_GENERIC));
        let _ = RegCloseKey(hk);
    }
    let cur = rget_cu(&ext_key, None);
    if !is_our_prog_id(&cur) {
        rset(PREV_KEY, Some(&ext), &cur);
    }
    rset(&ext_key, None, &prog_id(k));
}

/// 확장자 k 의 연결을 푼다: 우리가 넣은 것만 지우고, 원래 기본값이 있었으면 되돌린다
unsafe fn disconnect(k: usize) {
    let ext = ext_dot(k);
    let ext_key = format!("Software\\Classes\\{ext}");
    let mut hk = HKEY::default();
    if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(format!("{ext_key}\\OpenWithProgids")), 0, KEY_SET_VALUE, &mut hk) == ERROR_SUCCESS {
        let _ = RegDeleteValueW(hk, &HSTRING::from(PROG_GENERIC));
        let _ = RegDeleteValueW(hk, &HSTRING::from(prog_id(k)));
        let _ = RegCloseKey(hk);
    }
    if is_our_prog_id(&rget_cu(&ext_key, None)) {
        let prev = rget_cu(PREV_KEY, Some(&ext));
        if !prev.is_empty() {
            rset(&ext_key, None, &prev);
        } else if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(ext_key.as_str()), 0, KEY_SET_VALUE, &mut hk) == ERROR_SUCCESS {
            let _ = RegDeleteValueW(hk, PCWSTR::null());
            let _ = RegCloseKey(hk);
        }
    }
    rdel_value(PREV_KEY, &ext);
    let fe = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}");
    let id = rget_cu(&format!("{fe}\\UserChoice"), Some("ProgId"));
    if is_our_prog_id(&id) {
        rdel_tree_force(&format!("{fe}\\UserChoice"));
    }
    let id = latest_prog_id(&ext);
    if is_our_prog_id(&id) {
        rdel_tree_force(&format!("{fe}\\UserChoiceLatest\\ProgId")); // 값이 들어 있는 하위 키 (자체 권한 제한이 있을 수 있어 먼저 지운다)
        rdel_tree_force(&format!("{fe}\\UserChoiceLatest"));
    }
}

/// 모든 확장자의 연결을 조용히(창 없이) 푼다
pub unsafe fn disconnect_all_silent() {
    for k in 0..N {
        disconnect(k);
    }
    notify();
}

unsafe fn open_windows_settings() {
    let _ = ShellExecuteW(HWND::default(), w!("open"), w!("ms-settings:defaultapps?registeredAppUser=MD_Player"), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
}

// ".xxx 파일의 기본 앱 선택" 작은 창을 띄우는 Windows 의 문서화되지 않은 COM 인터페이스
const IID_OPEN_WITH_LAUNCHER: GUID = GUID::from_u128(0x6A283FE2_ECFA_4599_91C4_E80957137B26);

#[repr(C)]
struct OpenWithLauncherVtbl {
    base: IUnknown_Vtbl,
    launch: unsafe extern "system" fn(this: *mut std::ffi::c_void, hwnd: HWND, path: PCWSTR, flags: i32) -> HRESULT,
}

/// 확장자 k 의 기본 앱 선택 창을 띄우고, 닫힐 때까지 기다린다
unsafe fn pick_default(owner: HWND, k: usize) -> i32 {
    com_init();
    let clsid_text = rget(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OpenWith", Some("OpenWithLauncher"));
    if clsid_text.is_empty() {
        return -1;
    }
    let clsid = match CLSIDFromString(&HSTRING::from(clsid_text.as_str())) {
        Ok(c) => c,
        Err(_) => return -1,
    };
    let unk: IUnknown = match CoCreateInstance(&clsid, None, CLSCTX_LOCAL_SERVER) {
        Ok(u) => u,
        Err(_) => return -1,
    };
    let mut raw: *mut std::ffi::c_void = std::ptr::null_mut();
    if unk.query(&IID_OPEN_WITH_LAUNCHER, &mut raw).is_err() || raw.is_null() {
        return -1;
    }
    let launcher = IUnknown::from_raw(raw);
    // 창을 다른 프로세스가 띄우므로, 앞으로 나올 수 있게 전경 창 권한을 넘겨 준다
    let _ = CoAllowSetForegroundWindow(&launcher, None);
    let _ = AllowSetForegroundWindow(u32::MAX);
    let ext = HSTRING::from(ext_dot(k));
    let vtbl = *(raw as *mut *const OpenWithLauncherVtbl);
    let hr = ((*vtbl).launch)(raw, owner, PCWSTR(ext.as_ptr()), 0x2004);
    if hr.is_ok() {
        1
    } else if hr == HRESULT::from_win32(ERROR_CANCELLED.0) {
        0
    } else {
        -1
    }
}

unsafe fn reactivate(owner: HWND) {
    if !owner.is_invalid() && IsWindow(owner).as_bool() {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(owner, true);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow(owner);
    }
}

/// 바꾼 뒤: Explorer 에 알리고 상태를 다시 읽는다
unsafe fn finish(owner: HWND, connecting: bool, targets: &[usize]) {
    notify();
    assoc_refresh();
    if !connecting {
        return;
    }
    let mut picked = false;
    for &k in targets {
        if assoc_on(k) {
            continue;
        }
        let r = pick_default(owner, k);
        if r < 0 {
            open_windows_settings();
            break;
        }
        picked = true;
        // 창이 닫힌 직후에는 Windows 가 선택값을 아직 쓰는 중일 수 있다
        for _ in 0..5 {
            notify();
            read_one(k);
            if assoc_on(k) || r == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        if r == 0 || !assoc_on(k) {
            break; // 취소했거나 MD_Player 를 고르지 않았으면 여기서 멈춘다
        }
    }
    if picked {
        notify();
        assoc_refresh();
    }
    reactivate(owner);
}

/// 설정창 스위치: 확장자 k 의 연결을 켜거나 끈다
pub unsafe fn assoc_toggle(owner: HWND, k: usize) {
    if k >= N {
        return;
    }
    let want = !assoc_on(k);
    if want {
        register_app();
        connect(k);
    } else {
        disconnect(k);
    }
    finish(owner, want, &[k]);
    if !want && assoc_on(k) {
        // 권한 문제 등으로 Windows 가 MD_Player 선택을 놓지 않으면, 다른 앱을 직접 고르게 한다
        if pick_default(owner, k) < 0 {
            open_windows_settings();
        }
        read_one(k);
        notify();
        reactivate(owner);
    }
}

/// 지정한 확장자들을 한꺼번에 연결 / 해제한다
unsafe fn batch(owner: HWND, connect_all: bool, targets: &[usize], what: &str) {
    if connect_all {
        let q = format!("{what} 모두 MD 플레이어에 연결할까요?");
        if !crate::settings::confirm(owner, "파일 연결", &q, "연결", "취소") {
            return;
        }
        register_app();
        for &k in targets {
            connect(k);
        }
    } else {
        for &k in targets {
            disconnect(k);
        }
    }
    finish(owner, connect_all, targets);
    if !connect_all && targets.iter().any(|&k| assoc_on(k)) {
        open_windows_settings(); // 풀리지 않은 형식이 남으면 Windows 기본 앱 설정에서 직접 바꾸게 한다
    }
}

/// 모든 형식을 한꺼번에 연결 / 해제 (설정창의 [모두 연결] / [모두 해제])
pub unsafe fn assoc_all(owner: HWND, connect_all: bool) {
    let all: Vec<usize> = (0..N).collect();
    batch(owner, connect_all, &all, &format!("지원하는 형식 {N}개를"));
}

/// 프로그램을 시작할 때: 이미 등록되어 있는데 실행 파일 위치나 아이콘 위치가 다르면 조용히 고친다
unsafe fn assoc_fixup_at_start() {
    let cls = "Software\\Classes\\";
    let cur = rget_cu(&format!("{cls}{PROG_GENERIC}\\shell\\open\\command"), None);
    if cur.is_empty() {
        return;
    }
    let icon = rget_cu(&format!("{cls}{}\\DefaultIcon", prog_id(0)), None);
    if cur.eq_ignore_ascii_case(&open_command()) && icon.eq_ignore_ascii_case(&icon_spec()) {
        if rget_cu(&format!("{cls}{PROG_GENERIC}"), None) != PROG_NAME {
            register_app();
            notify();
        }
        return;
    }
    register_app();
    for k in 0..N {
        let ext_cls = rget_cu(&format!("{cls}{}", ext_dot(k)), None);
        if ext_cls.eq_ignore_ascii_case(PROG_GENERIC) || ext_cls.eq_ignore_ascii_case(&prog_id(k)) {
            connect(k);
        }
    }
    notify();
}

// --- 탐색기 우클릭 메뉴
fn shell_folder_key() -> String {
    format!("Software\\Classes\\Folder\\shell\\pintohome_{SHELL_VERB}")
}

/// 예전 폴더 메뉴 위치(지워서 새 위치로 옮긴다)
fn shell_folder_old_key() -> String {
    format!("Software\\Classes\\Directory\\shell\\{SHELL_VERB}")
}

/// 탐색기가 폴더처럼 여는 압축 파일: 폴더 메뉴를 보이지 않는다
const SHELL_ARCHIVE_EXTS: [&str; 14] = ["zip", "cbz", "7z", "cb7", "rar", "cbr", "cbt", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab"];

fn shell_folder_applies_to() -> String {
    SHELL_ARCHIVE_EXTS.map(|e| format!("NOT System.FileExtension:=\".{e}\"")).join(" AND ")
}

/// 폴더 메뉴를 새 위치에 쓰고 예전 위치를 지운다
unsafe fn shell_folder_write() -> bool {
    let key = shell_folder_key();
    let mut ok = shell_write(&key);
    ok = rset(&key, Some("AppliesTo"), &shell_folder_applies_to()) && ok;
    rdel_tree(&shell_folder_old_key()) && ok
}

/// 폴더 메뉴가 새 위치나 예전 위치에 등록되어 있는가
unsafe fn shell_folder_is_on() -> bool {
    [shell_folder_key(), shell_folder_old_key()].iter().any(|k| !rget_cu(&format!("{k}\\command"), None).is_empty())
}

fn shell_ext_key(k: usize) -> String {
    format!("Software\\Classes\\SystemFileAssociations\\{}\\shell\\{SHELL_VERB}", ext_dot(k))
}

/// 메뉴 항목 하나를 쓴다
unsafe fn shell_write(key: &str) -> bool {
    let mut ok = rset(key, None, SHELL_TEXT);
    ok = rset(key, Some("Icon"), &icon_spec()) && ok;
    ok = rset(key, Some("MultiSelectModel"), "Single") && ok; // 여러 개를 골랐을 때는 항목을 보이지 않는다 (MD_Player 가 여러 개 뜨는 것을 막는다)
    ok = rset(&format!("{key}\\command"), None, &open_command()) && ok;
    ok
}

unsafe fn shell_file_is_on() -> bool {
    (0..N).any(|k| !rget_cu(&format!("{}\\command", shell_ext_key(k)), None).is_empty())
}

/// 지금 레지스트리 상태를 다시 읽는다
pub unsafe fn shell_refresh() {
    if is_winpe() {
        // PE: /regmenu 로 HKLM 에 등록한 상태를 보여 준다
        let on = |k: String| !rget(HKEY_LOCAL_MACHINE, &format!("{k}\\command"), None).is_empty();
        SHELL_FOLDER_ON.store(on(pe_folder_key()), Ordering::Relaxed);
        SHELL_FILE_ON.store((0..N).any(|k| on(pe_file_key(k))), Ordering::Relaxed);
        return;
    }
    SHELL_FOLDER_ON.store(shell_folder_is_on(), Ordering::Relaxed);
    SHELL_FILE_ON.store(shell_file_is_on(), Ordering::Relaxed);
}

/// 폴더(folder = true) / 파일 메뉴를 켜거나 끈다
pub unsafe fn shell_set(folder: bool, on: bool) -> bool {
    let mut ok = true;
    if folder {
        if on {
            ok = shell_folder_write();
        } else {
            ok = rdel_tree(&shell_folder_key());
            ok = rdel_tree(&shell_folder_old_key()) && ok;
        }
    } else if on {
        for k in 0..N {
            ok = shell_write(&shell_ext_key(k)) && ok;
        }
    } else {
        for k in 0..N {
            ok = rdel_tree(&shell_ext_key(k)) && ok;
        }
    }
    notify();
    shell_refresh();
    ok
}

/// 설정창 스위치: 누르는 즉시 레지스트리에 반영한다(성공하면 창 없이 끝내고, 실패할 때만 안내)
pub unsafe fn shell_toggle(owner: HWND, folder: bool) {
    let on = if folder { !shell_folder_on() } else { !shell_file_on() };
    if !shell_set(folder, on) {
        crate::settings::notify(owner, "탐색기 메뉴", "탐색기 우클릭 메뉴를 바꾸지 못했습니다.\n레지스트리에 쓸 수 있는지 확인해 주세요.");
    }
}

/// 프로그램을 시작할 때: 메뉴를 켜 둔 상태에서 열기 명령(실행 파일 위치)이 다르면 조용히 고친다
unsafe fn shell_fixup_at_start() {
    let want = open_command();
    let old_text = |key: &str| rget_cu(key, None) != SHELL_TEXT;
    let key = shell_folder_key();
    if shell_folder_is_on()
        && (!rget_cu(&format!("{key}\\command"), None).eq_ignore_ascii_case(&want)
            || old_text(&key)
            || rget_cu(&key, Some("AppliesTo")) != shell_folder_applies_to()
            || !rget_cu(&format!("{}\\command", shell_folder_old_key()), None).is_empty())
    {
        shell_folder_write();
    }
    if shell_file_is_on() {
        let stale = (0..N).any(|k| !rget_cu(&format!("{}\\command", shell_ext_key(k)), None).eq_ignore_ascii_case(&want) || old_text(&shell_ext_key(k)));
        if stale {
            for k in 0..N {
                shell_write(&shell_ext_key(k));
            }
        }
    }
}

/// 프로그램을 시작할 때 한 번: 연결과 메뉴가 가리키는 실행 파일 위치를 고친다
pub unsafe fn fixup_at_start() {
    assoc_fixup_at_start();
    if !is_winpe() {
        shell_fixup_at_start(); // PE 의 메뉴는 /regmenu 가 매번 다시 등록한다
    }
}

/// 설정창 "탐색기 연동" 탭을 열 때: 지금 Windows 상태를 다시 읽는다
pub unsafe fn refresh_all() {
    assoc_refresh();
    shell_refresh();
}

// --- WinPE 전용: MD_Player.exe /regmenu, /regassoc
const PE_CLASSES: &str = "SOFTWARE\\Classes\\";

/// wpeinit.exe 가 있으면 WinPE
pub fn is_winpe() -> bool {
    static PE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PE.get_or_init(|| {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "X:\\Windows".into());
        std::path::Path::new(&root).join("System32").join("wpeinit.exe").is_file()
    })
}

/// 아이콘은 리소스 ID(1)로 지정한다(PE 의 축소된 셸은 순번을 못 찾는 경우가 있다)
fn pe_icon() -> String {
    format!("{},-1", exe_path())
}

fn pe_folder_key() -> String {
    format!("{PE_CLASSES}Directory\\shell\\04{SHELL_VERB}")
}

fn pe_file_key(k: usize) -> String {
    format!("{PE_CLASSES}SystemFileAssociations\\{}\\shell\\{SHELL_VERB}", ext_dot(k))
}

unsafe fn pe_set(sub: &str, name: Option<&str>, value: &str) -> bool {
    rset_in(HKEY_LOCAL_MACHINE, sub, name, value)
}

unsafe fn pe_menu_write(key: &str, position: Option<&str>) -> bool {
    let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(key));
    let mut ok = pe_set(key, None, SHELL_TEXT);
    ok = pe_set(key, Some("MUIVerb"), SHELL_TEXT) && ok;
    ok = pe_set(key, Some("Icon"), &pe_icon()) && ok;
    if let Some(p) = position {
        ok = pe_set(key, Some("Position"), p) && ok;
    }
    ok = pe_set(key, Some("MultiSelectModel"), "Single") && ok;
    pe_set(&format!("{key}\\command"), None, &open_command()) && ok
}

/// /regmenu: 폴더와 모든 지원 형식의 우클릭 메뉴
pub unsafe fn pe_register_menu() -> bool {
    let mut ok = pe_menu_write(&pe_folder_key(), Some("Top"));
    for k in 0..N {
        ok = pe_menu_write(&pe_file_key(k), None) && ok;
    }
    notify();
    ok
}

/// /regassoc: 모든 지원 형식을 MD 플레이어에 연결
pub unsafe fn pe_register_assoc() -> bool {
    let mut ok = true;
    for k in 0..N {
        let id = prog_id(k);
        let key = format!("{PE_CLASSES}{id}");
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(key.as_str()));
        ok = pe_set(&key, None, PROG_NAME) && ok;
        ok = pe_set(&format!("{key}\\DefaultIcon"), None, &pe_icon()) && ok;
        ok = pe_set(&format!("{key}\\shell\\open\\command"), None, &open_command()) && ok;
        ok = pe_set(&format!("{PE_CLASSES}{}", ext_dot(k)), None, &id) && ok;
    }
    notify();
    ok
}

/// 글자를 클립보드에 넣는다
pub unsafe fn copy_text(owner: HWND, text: &str) -> bool {
    let v: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    if OpenClipboard(owner).is_err() {
        return false;
    }
    let mut ok = false;
    if EmptyClipboard().is_ok() {
        if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                let _ = GlobalUnlock(mem);
                ok = SetClipboardData(13, HANDLE(mem.0)).is_ok();
            }
        }
    }
    let _ = CloseClipboard();
    ok
}
