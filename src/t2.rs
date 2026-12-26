//! Transcribe(CrispASR)용 처리: 소리를 조각으로 나누고, 결과(JSON)의 단어 시간으로 자막 줄을 만든다

/// (시작 ms, 끝 ms, 글)
pub type Cue = (u64, u64, String);

/// 모델이 지원하는 언어(14개)
const LANGS: [&str; 14] = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];

pub fn supports(lang: &str) -> bool {
    lang == "auto" || LANGS.contains(&lang)
}

pub const RATE: usize = 16_000;
/// 조각 하나의 최대 길이(모델의 한도 35초보다 짧게)와, 끊을 곳을 찾는 뒤쪽 범위
const PIECE_MAX: usize = 30 * RATE;
const PIECE_SEARCH: usize = 5 * RATE;
/// 이보다 작은 소리만 있는 조각은 인식하지 않는다(무음에서 없는 말을 만드는 것을 막는다)
const SILENT_PEAK: u16 = 200;

/// ffmpeg 가 만든 16kHz 모노 16비트 WAV 의 표본
pub fn wav_samples(b: &[u8]) -> Option<Vec<i16>> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes(b[at + 4..at + 8].try_into().ok()?) as usize;
        let body = at + 8;
        if &b[at..at + 4] == b"data" {
            let end = body.saturating_add(size).min(b.len());
            return Some(b[body..end].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect());
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    None
}

pub fn wav_bytes(s: &[i16]) -> Vec<u8> {
    let data = (s.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + s.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in s {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// 30초 이하 조각으로 나눈다
pub fn pieces(s: &[i16]) -> Vec<(usize, usize)> {
    let win = RATE / 10;
    let mut out = Vec::new();
    let mut at = 0;
    while at < s.len() {
        let mut end = s.len();
        if end - at > PIECE_MAX {
            let lo = at + PIECE_MAX - PIECE_SEARCH;
            let mut best = u64::MAX;
            end = at + PIECE_MAX;
            for (i, w) in s[lo..at + PIECE_MAX].chunks_exact(win).enumerate() {
                let e: u64 = w.iter().map(|&v| (i64::from(v) * i64::from(v)) as u64).sum();
                if e < best {
                    best = e;
                    end = lo + i * win + win / 2;
                }
            }
        }
        if end - at >= win && s[at..end].iter().any(|v| v.unsigned_abs() >= SILENT_PEAK) {
            out.push((at, end));
        }
        at = end;
    }
    out
}

/// 자동 감지 때 인식 결과의 글자로 언어를 정한다
pub fn guess_lang(cues: &[Cue]) -> Option<&'static str> {
    let (mut all, mut ko, mut kana, mut han, mut ar, mut el, mut vi) = (0usize, 0, 0, 0, 0, 0, 0);
    for c in cues.iter().flat_map(|c| c.2.chars()).filter(|c| c.is_alphabetic()) {
        all += 1;
        match u32::from(c) {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => ko += 1,
            0x3040..=0x30FF => kana += 1,
            0x3400..=0x9FFF | 0xF900..=0xFAFF => han += 1,
            0x0600..=0x06FF => ar += 1,
            0x0370..=0x03FF => el += 1,
            0x1EA0..=0x1EF9 | 0x0110 | 0x0111 | 0x01A0 | 0x01A1 | 0x01AF | 0x01B0 => vi += 1,
            _ => {}
        }
    }
    if all < 20 {
        return None;
    }
    let most = |n: usize| n * 5 >= all * 4;
    if most(ko) {
        Some("ko")
    } else if most(kana + han) && kana * 10 >= all {
        Some("ja")
    } else if most(han) && kana == 0 {
        Some("zh")
    } else if most(ar) {
        Some("ar")
    } else if most(el) {
        Some("el")
    } else if vi * 10 >= all {
        Some("vi")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    /// 앞 단어와 띄어 쓰는가
    pub space: bool,
    pub t0: u64,
    pub t1: u64,
}

/// 한글·한자·가나처럼 화면에서 두 칸을 차지하는 글자
fn wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// 띄어쓰기 없이 이어 쓰는 글자(일본어·중국어)
fn unspaced(c: char) -> bool {
    matches!(u32::from(c), 0x3000..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

fn width(s: &str) -> usize {
    s.chars().map(|c| if wide(c) { 2 } else { 1 }).sum()
}

/// 조각 하나의 결과에서 단어를 꺼낸다
pub fn words_of(json: &str, offset: u64, len: u64) -> Result<Vec<Word>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let segs = v["transcription"].as_array().ok_or("transcription 항목이 없습니다")?;
    let mut out: Vec<Word> = Vec::new();
    for seg in segs {
        let text = seg["text"].as_str().unwrap_or("").trim();
        let mut at = 0;
        let before = out.len();
        for w in seg["words"].as_array().into_iter().flatten() {
            let t = w["text"].as_str().unwrap_or("").trim();
            if t.is_empty() {
                continue;
            }
            let space = match text[at..].find(t) {
                Some(i) => {
                    let gap = text[at..at + i].contains(char::is_whitespace);
                    at += i + t.len();
                    gap
                }
                None => !t.starts_with(unspaced),
            };
            let t0 = w["offsets"]["from"].as_u64().unwrap_or(0).min(len);
            let t1 = w["offsets"]["to"].as_u64().unwrap_or(t0).clamp(t0, len);
            out.push(Word { text: t.to_string(), space, t0: offset + t0, t1: offset + t1 });
        }
        if out.len() == before && !text.is_empty() {
            spread(text, offset, len, &mut out);
        }
    }
    Ok(out)
}

fn spread(text: &str, offset: u64, len: u64, out: &mut Vec<Word>) {
    let mut parts: Vec<(String, bool)> = Vec::new();
    for chunk in text.split_whitespace() {
        let mut cur = String::new();
        let mut space = true;
        for c in chunk.chars() {
            cur.push(c);
            if unspaced(c) {
                parts.push((std::mem::take(&mut cur), space));
                space = false;
            }
        }
        if !cur.is_empty() {
            parts.push((cur, space));
        }
    }
    let total: usize = parts.iter().map(|p| p.0.chars().count()).sum();
    let mut done = 0;
    for (t, space) in parts {
        let n = t.chars().count();
        let t0 = offset + len * done as u64 / total as u64;
        done += n;
        out.push(Word { text: t, space, t0, t1: offset + len * done as u64 / total as u64 });
    }
}

const LINE_W: usize = 42;
const CUE_W: usize = LINE_W * 2;
const CUE_MS: u64 = 6000;
const PAUSE_MS: u64 = 700;
const MIN_MS: u64 = 1000;

fn punct_only(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_punctuation() || matches!(c, '。' | '、' | '，' | '？' | '！' | '…' | '」' | '』' | '”' | '’'))
}

fn ends_with_any(s: &str, marks: &[char]) -> bool {
    s.trim_end_matches(['"', '\'', ')', ']', '”', '’', '」', '』']).ends_with(marks)
}

/// 긴 자막은 가운데에 가까운 곳에서 두 줄로 나눈다
fn wrap(s: &str) -> String {
    let total = width(s);
    if total <= LINE_W {
        return s.to_string();
    }
    let mut best: Option<(usize, usize)> = None;
    let mut seen = 0usize;
    let mut prev = ' ';
    for (i, c) in s.char_indices() {
        if c == ' ' || (i > 0 && unspaced(prev) && !punct_only(c.encode_utf8(&mut [0; 4]))) {
            let d = seen.abs_diff(total / 2);
            if best.map_or(true, |b| d < b.0) {
                best = Some((d, i));
            }
        }
        seen += if wide(c) { 2 } else { 1 };
        prev = c;
    }
    match best {
        Some((_, i)) => format!("{}\n{}", s[..i].trim_end(), s[i..].trim_start()),
        None => s.to_string(),
    }
}

/// 문장 끝, 쉬는 곳, 길이(두 줄, 6초)를 기준으로 자막을 나눈다
pub fn cues(words: &[Word]) -> Vec<Cue> {
    let mut out: Vec<Cue> = Vec::new();
    let mut text = String::new();
    let (mut start, mut end) = (0, 0);
    let flush = |out: &mut Vec<Cue>, text: &mut String, a: u64, b: u64| {
        if !text.is_empty() {
            out.push((a, b, std::mem::take(text)));
        }
    };
    for w in words {
        let full = width(&text) + width(&w.text) + usize::from(w.space) > CUE_W;
        if !text.is_empty() && !punct_only(&w.text) && (full || w.t0.saturating_sub(end) >= PAUSE_MS || w.t1.saturating_sub(start) > CUE_MS) {
            flush(&mut out, &mut text, start, end);
        }
        if text.is_empty() {
            start = w.t0;
        } else if w.space {
            text.push(' ');
        }
        text.push_str(&w.text);
        end = w.t1;
        let sentence = ends_with_any(&w.text, &['.', '?', '!', '。', '？', '！', '…']);
        let comma = ends_with_any(&w.text, &[',', '、', '，']) && width(&text) * 5 >= CUE_W * 3;
        if sentence || comma {
            flush(&mut out, &mut text, start, end);
        }
    }
    flush(&mut out, &mut text, start, end);
    // 너무 짧게 지나가지 않게 늘리되, 다음 자막과 겹치지 않게 한다
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(u64::MAX, |c| c.0);
        let c = &mut out[i];
        c.1 = c.1.max(c.0 + MIN_MS).min(next).max(c.0 + 1);
        c.2 = wrap(&c.2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip_and_pieces() {
        let mut s = vec![1000i16; RATE * 70];
        s[RATE * 28..RATE * 28 + RATE / 2].fill(0);
        assert_eq!(wav_samples(&wav_bytes(&s)).unwrap(), s);
        let p = pieces(&s);
        assert!(p[0].1 >= RATE * 28 && p[0].1 <= RATE * 29);
        assert!(p.iter().all(|x| x.1 - x.0 <= PIECE_MAX));
        assert_eq!(p.last().unwrap().1, s.len());
        assert!(pieces(&vec![0; RATE * 40]).is_empty());
    }

    #[test]
    fn words_keep_spacing() {
        let j = r#"{"transcription":[{"text":"안녕하세요. 반갑습니다","words":[
            {"text":"안녕하세요","offsets":{"from":100,"to":900}},{"text":".","offsets":{"from":900,"to":950}},
            {"text":"반갑습니다","offsets":{"from":2000,"to":2800}}]}]}"#;
        let c = cues(&words_of(j, 10_000, 5000).unwrap());
        assert_eq!(c, vec![(10_100, 11_100, "안녕하세요.".into()), (12_000, 13_000, "반갑습니다".into())]);
    }

    #[test]
    fn no_word_times_and_long_text() {
        let text = "가나다라 ".repeat(40);
        let j = format!(r#"{{"transcription":[{{"text":"{}"}}]}}"#, text.trim());
        let c = cues(&words_of(&j, 0, 30_000).unwrap());
        assert!(c.len() > 1);
        assert!(c.iter().all(|x| x.2.lines().count() <= 2 && x.2.lines().all(|l| width(l) <= LINE_W + 10)));
        assert!(c.windows(2).all(|w| w[0].1 <= w[1].0));
        let ja = cues(&words_of(r#"{"transcription":[{"text":"こんにちは。元気ですか。"}]}"#, 0, 4000).unwrap());
        assert_eq!(ja.len(), 2);
        assert_eq!(ja[0].2, "こんにちは。");
    }

    #[test]
    fn language_guess() {
        let g = |s: &str| guess_lang(&[(0, 1, s.to_string())]);
        assert_eq!(g("오늘은 날씨가 정말 좋아서 산책을 다녀왔습니다 다음에도 또 가요"), Some("ko"));
        assert_eq!(g("今日はとてもいい天気ですね。散歩に行きましょうか。"), Some("ja"));
        assert_eq!(g("今天天气很好，我们一起去公园散步吧，明天也可以去看看"), Some("zh"));
        assert_eq!(g("The weather is really nice today, let's go for a walk"), None);
        assert_eq!(g("네"), None);
    }

    #[test]
    fn languages() {
        assert!(supports("auto") && supports("ko") && !supports("th"));
    }
}
