//! 인터넷 주소와 YouTube 재생

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use libmpv2::Mpv;

use crate::exe_dir;

thread_local! {
    /// 주소를 열고 결과를 기다리는 중이면 시작한 시각
    static WAIT: Cell<Option<Instant>> = const { Cell::new(None) };
    /// 주소 -> 영상 제목(재생 목록과 제목 줄에 쓴다)
    static TITLES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    /// mpv 에 마지막으로 알려 준 (yt-dlp 위치, deno 위치)
    static APPLIED: RefCell<(Option<String>, Option<String>)> = const { RefCell::new((None, None)) };
}

// --- 주소 판별

/// 파일 경로가 아니라 주소인가
pub fn is_url(s: &str) -> bool {
    s.contains("://")
}

const SCHEMES: [&str; 9] = ["http", "https", "rtsp", "rtmp", "rtmps", "rtp", "udp", "srt", "mms"];

/// 입력하거나 붙여 넣은 글자를 열 수 있는 주소로 다듬는다
pub fn clean_input(text: &str) -> Option<String> {
    let t = text.trim().trim_matches(|c| c == '"' || c == '<' || c == '>').trim();
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    if let Some((scheme, rest)) = t.split_once("://") {
        let ok = SCHEMES.iter().any(|s| scheme.eq_ignore_ascii_case(s)) && !rest.is_empty();
        return ok.then(|| t.to_string());
    }
    let low = t.to_ascii_lowercase();
    let bare = ["www.", "youtube.com/", "m.youtube.com/", "youtu.be/"].iter().any(|p| low.starts_with(p));
    bare.then(|| format!("https://{t}"))
}

pub fn is_youtube(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    ["youtube.com", "youtu.be", "youtube-nocookie.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// 제목을 아직 모를 때 보여 줄 이름
pub fn display_name(url: &str) -> String {
    if let Some(t) = TITLES.with(|m| m.borrow().get(url).cloned()) {
        return t;
    }
    url.split_once("://").map_or(url, |(_, r)| r).to_string()
}

pub fn known_title(url: &str) -> Option<String> {
    TITLES.with(|m| m.borrow().get(url).cloned())
}

pub fn remember_title(url: &str, title: &str) {
    TITLES.with(|m| {
        m.borrow_mut().insert(url.to_string(), title.to_string());
    });
}

// --- 구성 요소

/// 구성 요소를 받아 두는 폴더
pub fn dir() -> PathBuf {
    exe_dir().join("ytdl")
}

/// 프로그램 폴더 안에 둔 것(ytdl 폴더 또는 exe 옆)
fn local_tool(name: &str) -> Option<PathBuf> {
    [dir().join(name), exe_dir().join(name)].into_iter().find(|p| p.is_file())
}

/// 프로그램 폴더에 있는 것, 없으면 PATH 에 있는 것
pub fn tool(name: &str) -> Option<PathBuf> {
    local_tool(name).or_else(|| std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file()))
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|v| std::env::split_paths(&v).any(|d| d.join(name).is_file()))
}

pub fn has_ytdlp() -> bool {
    local_tool("yt-dlp.exe").is_some() || on_path("yt-dlp.exe")
}

pub fn has_deno() -> bool {
    local_tool("deno.exe").is_some() || on_path("deno.exe")
}

/// "최대 화질" 번호에 해당하는 yt-dlp 형식 선택식
pub fn quality_format(n: i32) -> Option<String> {
    let h = match n {
        1 => 2160,
        2 => 1440,
        3 => 1080,
        4 => 720,
        5 => 480,
        6 => 360,
        _ => return None,
    };
    Some(format!("bestvideo[height<=?{h}]+bestaudio/best[height<=?{h}]/best"))
}

/// 이 libmpv 가 ytdl 연동(Lua)을 지원하는가
pub fn supported(m: &Mpv) -> bool {
    m.get_property::<String>("options/ytdl").is_ok()
}

/// 프로그램 폴더의 yt-dlp / deno 위치를 mpv 에 알려 준다
pub fn apply(m: &Mpv, force: bool) {
    if !supported(m) {
        return;
    }
    let text = |p: Option<PathBuf>| p.map(|p| p.to_string_lossy().into_owned());
    let now = (text(local_tool("yt-dlp.exe")), text(local_tool("deno.exe")));
    let old = APPLIED.with(|a| a.borrow().clone());
    if !force && now == old {
        return;
    }
    if let Some(p) = &now.0 {
        let v = format!("ytdl_hook-ytdl_path={p}");
        let _ = m.command("change-list", &["script-opts", "append", v.as_str()]);
    } else if old.0.is_some() {
        let _ = m.command("change-list", &["script-opts", "remove", "ytdl_hook-ytdl_path"]);
    }
    if let Some(p) = &now.1 {
        let v = format!("js-runtimes=deno:{p}");
        let _ = m.command("change-list", &["ytdl-raw-options", "append", v.as_str()]);
    } else if old.1.is_some() {
        let _ = m.command("change-list", &["ytdl-raw-options", "remove", "js-runtimes"]);
    }
    APPLIED.with(|a| *a.borrow_mut() = now);
}

// --- 여는 중 상태

pub fn begin_wait() {
    WAIT.with(|w| w.set(Some(Instant::now())));
}

/// 사용자가 정지했거나 다른 것을 연 경우: 실패로 알리지 않는다
pub fn cancel_wait() {
    WAIT.with(|w| w.set(None));
}

/// 주소를 연 결과를 확인한다
pub fn poll_failed(m: &Mpv) -> bool {
    let Some(t0) = WAIT.with(|w| w.get()) else { return false };
    let waited = t0.elapsed();
    if waited < Duration::from_millis(1500) {
        return false;
    }
    if m.get_property::<i64>("track-list/count").unwrap_or(0) > 0 {
        cancel_wait();
    } else if m.get_property::<bool>("idle-active").unwrap_or(false) {
        cancel_wait();
        return true;
    } else if waited > Duration::from_secs(180) {
        cancel_wait();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_input_accepts_addresses() {
        assert_eq!(clean_input("  https://youtu.be/abc  "), Some("https://youtu.be/abc".into()));
        assert_eq!(clean_input("\"rtsp://cam/1\""), Some("rtsp://cam/1".into()));
        assert_eq!(clean_input("www.youtube.com/watch?v=a"), Some("https://www.youtube.com/watch?v=a".into()));
        assert_eq!(clean_input("youtu.be/a"), Some("https://youtu.be/a".into()));
    }

    #[test]
    fn clean_input_rejects_other_text() {
        for t in ["", "hello", "C:\\a.mp4", "https://", "file:///c:/a", "http://a b", "안녕 https://x"] {
            assert_eq!(clean_input(t), None, "{t}");
        }
    }

    #[test]
    fn quality_formats() {
        assert_eq!(quality_format(0), None);
        assert_eq!(quality_format(3).as_deref(), Some("bestvideo[height<=?1080]+bestaudio/best[height<=?1080]/best"));
        assert!(quality_format(4).unwrap().contains("720"));
        assert!(quality_format(6).unwrap().contains("360"));
        assert_eq!(quality_format(7), None);
    }

    #[test]
    fn youtube_hosts() {
        assert!(is_youtube("https://www.youtube.com/watch?v=a"));
        assert!(is_youtube("https://youtu.be/a"));
        assert!(is_youtube("https://music.youtube.com:443/x"));
        assert!(!is_youtube("https://notyoutube.com/x"));
        assert!(!is_youtube("https://example.com/youtube.com"));
    }
}
