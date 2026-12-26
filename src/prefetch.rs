//! YouTube 주소 미리 알아내기

use std::collections::{HashMap, VecDeque};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use libmpv2::Mpv;
use serde_json::Value;

use crate::ytdl;

const SCRIPT: &str = include_str!("md_prefetch.lua");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
/// 만료가 이 시간(초) 안으로 남은 것은 다시 알아낸다
const MARGIN: u64 = 600;

#[derive(Clone)]
struct Job {
    url: String,
    exe: PathBuf,
    args: Vec<String>,
    key: String,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    busy: String,
    /// 주소 -> (만료 시각, 설정 키, prefetch.txt 한 줄)
    done: HashMap<String, (u64, String, String)>,
}

fn state() -> &'static (Mutex<State>, Condvar) {
    static S: OnceLock<(Mutex<State>, Condvar)> = OnceLock::new();
    S.get_or_init(|| {
        let mut st = State::default();
        for line in std::fs::read_to_string(cache_file()).unwrap_or_default().lines() {
            let mut f = line.split('\t');
            if let (Some(url), Some(exp), Some(key)) = (f.next(), f.next(), f.next()) {
                if let Ok(exp) = exp.parse() {
                    st.done.insert(url.to_string(), (exp, key.to_string(), line.to_string()));
                }
            }
        }
        std::thread::spawn(worker);
        (Mutex::new(st), Condvar::new())
    })
}

fn cache_file() -> PathBuf {
    ytdl::dir().join("prefetch.txt")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// mpv 를 만든 뒤 한 번 부른다: 재생 때 저장해 둔 주소를 쓰는 스크립트를 올린다
pub fn install(m: &Mpv) {
    if !ytdl::supported(m) {
        return;
    }
    let script = ytdl::dir().join("md_prefetch.lua");
    if std::fs::create_dir_all(ytdl::dir()).is_err() || std::fs::write(&script, SCRIPT).is_err() {
        return;
    }
    let opt = format!("md_prefetch-file={}", cache_file().to_string_lossy());
    let _ = m.command("change-list", &["script-opts", "append", opt.as_str()]);
    let _ = m.command("load-script", &[script.to_string_lossy().as_ref()]);
    set_key(m);
}

/// 지금 설정(최대 화질, 추가 yt-dlp 옵션)
fn settings_of(m: &Mpv) -> (String, Vec<(String, String)>, String) {
    let format = m.get_property::<String>("options/ytdl-format").unwrap_or_default();
    let raw = m.get_property::<String>("options/ytdl-raw-options").unwrap_or_default();
    let mut opts: Vec<(String, String)> = raw
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.split_once('=').unwrap_or((s, "")))
        .filter(|(k, _)| *k != "js-runtimes")
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    opts.sort();
    let joined: Vec<String> = opts.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let key = format!("{format}|{}", joined.join(",")).replace(['\t', '\r', '\n'], " ");
    (format, opts, key)
}

/// 재생 스크립트에 지금 설정 키를 알려 준다
pub fn set_key(m: &Mpv) {
    let key = settings_of(m).2;
    let _ = m.set_property("user-data/md_prefetch_key", key.as_str());
}

/// 목록의 주소 가운데 저장해 둔 것이 없거나 만료된 YouTube 주소를 뒤에서 알아낸다
pub fn request(m: &Mpv, urls: &[String], first: bool) {
    if !ytdl::supported(m) {
        return;
    }
    let (Some(exe), Some(deno)) = (ytdl::tool("yt-dlp.exe"), ytdl::tool("deno.exe")) else { return };
    let (format, opts, key) = settings_of(m);
    let mut args: Vec<String> = ["-J", "--no-playlist", "--flat-playlist", "--no-warnings", "--encoding", "utf-8", "--socket-timeout", "20"]
        .map(String::from)
        .to_vec();
    args.push("--js-runtimes".into());
    args.push(format!("deno:{}", deno.to_string_lossy()));
    args.push("--format".into());
    args.push(if format.is_empty() { "bestvideo+bestaudio/best".into() } else { format });
    for (k, v) in opts {
        args.push(if v.is_empty() { format!("--{k}") } else { format!("--{k}={v}") });
    }
    let (lock, cv) = state();
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    let limit = now() + MARGIN;
    for url in urls.iter().filter(|u| ytdl::is_youtube(u)) {
        let fresh = st.done.get(url).is_some_and(|(exp, k, _)| *exp > limit && *k == key);
        if fresh || st.busy == *url {
            continue;
        }
        let queued = st.queue.iter().position(|j| j.url == *url);
        if queued.is_some() && !first {
            continue;
        }
        if let Some(i) = queued {
            st.queue.remove(i);
        }
        let job = Job { url: url.clone(), exe: exe.clone(), args: args.clone(), key: key.clone() };
        if first {
            st.queue.push_front(job);
        } else {
            st.queue.push_back(job);
        }
    }
    cv.notify_one();
}

fn worker() {
    let (lock, cv) = state();
    loop {
        let job = {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = st.queue.pop_front() {
                    st.busy = j.url.clone();
                    break j;
                }
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let result = resolve(&job);
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.busy.clear();
        if let Some((exp, line)) = result {
            st.done.insert(job.url.clone(), (exp, job.key.clone(), line));
            let limit = now();
            st.done.retain(|_, v| v.0 > limit);
            let text: String = st.done.values().map(|v| format!("{}\n", v.2)).collect();
            // 쓰는 도중의 파일을 재생 스크립트가 읽지 않도록 바꿔치기한다
            let tmp = cache_file().with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, cache_file());
            }
        }
    }
}

fn resolve(job: &Job) -> Option<(u64, String)> {
    let out = Command::new(&job.exe)
        .args(&job.args)
        .arg("--")
        .arg(&job.url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    entry(&job.url, &job.key, &v, now())
}

/// yt-dlp 의 JSON 에서 저장할 한 줄을 만든다
fn entry(url: &str, key: &str, v: &Value, now: u64) -> Option<(u64, String)> {
    if v["is_live"].as_bool() == Some(true) || matches!(v["live_status"].as_str(), Some("is_live" | "is_upcoming" | "post_live")) {
        return None;
    }
    let formats: Vec<&Value> = match v["requested_formats"].as_array() {
        Some(a) => a.iter().collect(),
        None => vec![v],
    };
    let usable = |f: &&Value| f["fragments"].is_null() && f["url"].as_str().is_some_and(|u| u.starts_with("http"));
    if formats.is_empty() || formats.len() > 2 || !formats.iter().all(usable) {
        return None;
    }
    let video = formats[0]["url"].as_str()?;
    let audio = formats.get(1).and_then(|f| f["url"].as_str()).unwrap_or("");
    let expire = formats
        .iter()
        .filter_map(|f| f["url"].as_str())
        .map(|u| expire_of(u).unwrap_or(now + 3600))
        .min()?;
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let header = |name: &str| clean(formats[0]["http_headers"][name].as_str().unwrap_or(""));
    let chapters: Vec<String> = v["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some(format!("{}\u{1f}{}", c["start_time"].as_f64()?, clean(c["title"].as_str().unwrap_or("")))))
        .collect();
    let mut f = vec![
        url.to_string(),
        expire.to_string(),
        key.to_string(),
        video.to_string(),
        audio.to_string(),
        header("User-Agent"),
        header("Referer"),
        clean(v["title"].as_str().unwrap_or("")),
        chapters.join("\u{1e}"),
    ];
    for (lang, list) in v["subtitles"].as_object().into_iter().flatten() {
        if lang == "live_chat" {
            continue;
        }
        let list = list.as_array();
        let pick = ["ass", "srt", "vtt"]
            .iter()
            .find_map(|ext| list?.iter().find(|s| s["ext"].as_str() == Some(*ext)));
        if let Some(u) = pick.and_then(|s| s["url"].as_str()) {
            f.push(format!("{}\u{1f}{u}", clean(lang)));
        }
    }
    Some((expire, f.join("\t")))
}

/// 영상 주소에 적힌 만료 시각(expire=... 또는 /expire/...)
fn expire_of(u: &str) -> Option<u64> {
    let rest = ["?expire=", "&expire=", "/expire/"].iter().find_map(|k| u.split_once(k).map(|p| p.1))?;
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_from_json() {
        let v: Value = serde_json::from_str(r#"{"title":"a\tb","requested_formats":[
            {"url":"https://h/v?expire=5000&x=1","http_headers":{"User-Agent":"UA"}},
            {"url":"https://h/a/expire/4000/x"}]}"#).unwrap();
        let (exp, line) = entry("https://youtu.be/a", "k", &v, 100).unwrap();
        assert_eq!(exp, 4000);
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!((f[5], f[7], f.len()), ("UA", "a b", 9));
    }

    #[test]
    fn live_is_not_saved() {
        let v: Value = serde_json::from_str(r#"{"is_live":true,"url":"https://h/v"}"#).unwrap();
        assert!(entry("u", "k", &v, 0).is_none());
    }
}
