//! 전체 장면 스냅샷: 영상 전체를 일정한 간격으로 뽑아 한 장의 이미지로 저장한다

use super::*;
use image::{imageops, RgbImage};
use std::sync::atomic::{AtomicBool, Ordering};

struct State {
    running: bool,
    done: usize,
    total: usize,
    msg: Option<String>, // 화면에 아직 알리지 않은 안내문
}

static STATE: Mutex<State> = Mutex::new(State { running: false, done: 0, total: 0, msg: None });
static CANCEL: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 만드는 중이면 (끝난 장 수, 전체 장 수)
pub(crate) fn progress() -> Option<(usize, usize)> {
    let s = state();
    s.running.then_some((s.done, s.total))
}

pub(crate) fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// 타이머에서 부른다: 새 안내문이 있으면 OSD 로 띄운다
pub(crate) fn tick() {
    let msg = state().msg.take();
    if let Some(m) = msg {
        osd(&m);
    }
}

struct Job {
    path: String,
    out_dir: PathBuf,
    cols: usize,
    rows: usize,
    width: i32,
    png: bool,
    quality: u8,
    info: bool,
    time: bool,
    header: Vec<String>,
    font: String,
}

fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.max(1) } else { gcd(b, a % b) }
}

/// 이미지 위쪽에 적을 파일 정보(재생 중인 플레이어에서 읽는다)
fn header_lines(path: &str) -> Vec<String> {
    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
    let mut v = vec![format!("파일 이름: {name}")];
    if let Ok(m) = std::fs::metadata(path) {
        let b = m.len();
        let size = if b >= 1 << 30 {
            format!("{:.1}GB", b as f64 / (1u64 << 30) as f64)
        } else {
            format!("{:.1}MB", b as f64 / (1u64 << 20) as f64)
        };
        v.push(format!("크기: {size} ({} bytes)", group_digits(b)));
    }
    with_mpv_r(|m| {
        let w = m.get_property::<i64>("video-params/w").unwrap_or(0);
        let h = m.get_property::<i64>("video-params/h").unwrap_or(0);
        let g = gcd(w, h);
        let mut res = format!("해상도: {w}×{h} ({}:{})", w / g, h / g);
        if let Ok(fps) = m.get_property::<f64>("container-fps") {
            if fps > 0.0 {
                let t = format!("{fps:.3}");
                res += &format!(", fps: {}", t.trim_end_matches('0').trim_end_matches('.'));
            }
        }
        v.push(res);
        let codec = |p: &str| m.get_property::<String>(p).ok().filter(|t| !t.is_empty()).map(|t| t.to_uppercase()).unwrap_or_else(|| "없음".to_string());
        v.push(format!("영상 코덱: {}, 오디오 코덱: {}", codec("video-format"), codec("audio-codec-name")));
        let dur = m.get_property::<f64>("duration").unwrap_or(0.0);
        v.push(format!("재생 시간: {}", clock(dur)));
    });
    v
}

fn clock(t: f64) -> String {
    let t = t.max(0.0) as i64;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// 지금 열려 있는 영상의 스냅샷 만들기를 시작한다
pub(crate) fn start() {
    if progress().is_some() {
        osd("전체 장면 스냅샷을 이미 만들고 있습니다");
        return;
    }
    let path = CUR_PATH.with(|c| c.borrow().clone());
    if get().idle || path.is_empty() {
        osd("재생 중인 파일이 없습니다");
        return;
    }
    if path.contains("://") {
        osd("전체 장면 스냅샷은 PC에 있는 파일만 만들 수 있습니다");
        return;
    }
    let c = cfg();
    let job = Job {
        header: header_lines(&path),
        path,
        out_dir: PathBuf::from(shot_dir_path()),
        cols: c.snap_cols.clamp(1, 10) as usize,
        rows: c.snap_rows.clamp(1, 20) as usize,
        width: c.snap_width.clamp(640, 3840),
        png: c.snap_png,
        quality: c.pic[Q_SHOT_JPGQ].clamp(10, 100) as u8,
        info: c.snap_info,
        time: c.snap_time,
        font: snap_font(),
    };
    CANCEL.store(false, Ordering::SeqCst);
    {
        let mut s = state();
        s.running = true;
        s.done = 0;
        s.total = job.cols * job.rows;
        s.msg = Some(format!("전체 장면 스냅샷 만드는 중 (0/{})", s.total));
    }
    std::thread::spawn(move || {
        let dir = std::env::temp_dir().join(format!("MD_Player_snap_{}", std::process::id()));
        let result = run(&job, &dir);
        clear_dir(&dir);
        let _ = std::fs::remove_dir(&dir);
        let mut s = state();
        s.running = false;
        s.msg = Some(match result {
            Ok(name) => format!("스냅샷을 저장했습니다: {name}"),
            Err(e) => format!("전체 장면 스냅샷: {e}"),
        });
    });
}

/// 새로 나온 장면 파일을 기다려 읽는다
fn wait_frame(mpv: &Mpv, dir: &Path) -> Result<Option<RgbImage>, String> {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("취소했습니다".to_string());
        }
        std::thread::sleep(Duration::from_millis(40));
        if mpv.get_property::<bool>("seeking").unwrap_or(false) {
            continue;
        }
        let newest = std::fs::read_dir(dir).ok().and_then(|rd| rd.flatten().map(|e| e.path()).max());
        if let Some(p) = newest {
            if let Ok(img) = image::open(&p) {
                return Ok(Some(img.to_rgb8()));
            }
        }
    }
    Ok(None)
}

/// 장면을 뽑아 합성하고 저장한다
fn run(job: &Job, dir: &Path) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|_| "임시 폴더를 만들 수 없습니다".to_string())?;
    clear_dir(dir);
    let dir_s = dir.to_string_lossy().into_owned();
    let mpv = Mpv::with_initializer(|init| {
        init.set_property("vo", "image")?;
        init.set_property("vo-image-format", "png")?;
        init.set_property("vo-image-outdir", dir_s.as_str())?;
        Ok(())
    })
    .map_err(|_| "장면 추출기를 시작할 수 없습니다".to_string())?;
    for (k, v) in [
        ("ao", "null"),
        ("aid", "no"),
        ("sid", "no"),
        ("idle", "yes"),
        ("keep-open", "yes"),
        ("hr-seek", "yes"),
        ("hwdec", "auto-copy"),
        ("ytdl", "no"),
        ("pause", "yes"),
        ("vo-image-png-compression", "1"),
    ] {
        let _ = mpv.set_property(k, v);
    }
    mpv.command("loadfile", &[job.path.as_str(), "replace"]).map_err(|_| "파일을 열 수 없습니다".to_string())?;

    let t0 = Instant::now();
    let (dur, dw, dh, rotate) = loop {
        let dur = mpv.get_property::<f64>("duration").unwrap_or(0.0);
        let dw = mpv.get_property::<i64>("video-params/dw").unwrap_or(0);
        let dh = mpv.get_property::<i64>("video-params/dh").unwrap_or(0);
        if dur > 0.0 && dw > 0 && dh > 0 {
            break (dur, dw, dh, mpv.get_property::<i64>("video-params/rotate").unwrap_or(0));
        }
        if CANCEL.load(Ordering::SeqCst) {
            return Err("취소했습니다".to_string());
        }
        if t0.elapsed() > Duration::from_secs(10) {
            return Err("영상 정보를 읽을 수 없습니다".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let turned = rotate % 180 != 0;
    let (vw, vh) = if turned { (dh, dw) } else { (dw, dh) };

    let k = job.width as f64 / 1280.0;
    let px = |v: f64| (v * k).round() as i32;
    let margin = px(10.0).max(4);
    let shadow = px(4.0).max(2);
    let cw = (job.width - margin * (job.cols as i32 + 1)) / job.cols as i32;
    let ch = ((cw as i64 * vh) / vw).max(2) as i32;
    let line_h = px(21.0);
    let head_h = if job.info { line_h * job.header.len() as i32 + margin * 2 } else { margin };
    let width = job.width;
    let height = head_h as i64 + (ch + margin) as i64 * job.rows as i64;
    if height > 30_000 || height * width as i64 > 80_000_000 {
        return Err("이미지가 너무 큽니다. 행 수나 가로 크기를 줄여 주세요".to_string());
    }
    let height = height as i32;

    let (sw, sh) = if turned { (ch, cw) } else { (cw, ch) };
    let _ = mpv.set_property("vf", format!("lavfi=[scale={}:{},setsar=1]", sw.max(2), sh.max(2)).as_str());
    let _ = wait_frame(&mpv, dir)?;
    std::thread::sleep(Duration::from_millis(400)); // 크기 변경 뒤 늦게 나오는 장면이 첫 칸에 섞이지 않게 한다

    let total = job.cols * job.rows;
    let mut frames: Vec<(f64, Option<RgbImage>)> = Vec::with_capacity(total);
    for i in 0..total {
        let t = dur * (i + 1) as f64 / (total + 1) as f64;
        clear_dir(dir);
        let _ = mpv.command("seek", &[&format!("{t:.3}"), "absolute+exact"]);
        let img = wait_frame(&mpv, dir)?.map(|f| {
            if f.dimensions() == (cw as u32, ch as u32) {
                f
            } else {
                imageops::resize(&f, cw as u32, ch as u32, imageops::FilterType::Triangle)
            }
        });
        frames.push((t, img));
        let mut s = state();
        s.done = i + 1;
        s.msg = Some(format!("전체 장면 스냅샷 만드는 중 ({}/{total})", i + 1));
    }
    if frames.iter().all(|f| f.1.is_none()) {
        return Err("장면을 가져오지 못했습니다".to_string());
    }

    let layout = Layout { width, height, margin, shadow, cw, ch, head_h, line_h, k };
    let canvas = unsafe { compose(job, &layout, &frames) }.ok_or("이미지를 만들 수 없습니다")?;
    save(job, canvas)
}

struct Layout {
    width: i32,
    height: i32,
    margin: i32,
    shadow: i32,
    cw: i32,
    ch: i32,
    head_h: i32,
    line_h: i32,
    k: f64,
}

/// face 가 비어 있으면 맑은 고딕
unsafe fn text_font(face: &str, size: i32) -> HFONT {
    let face = if face.is_empty() { "Malgun Gothic" } else { face };
    CreateFontW(
        -size, 0, 0, 0, 700, 0, 0, 0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        &HSTRING::from(face),
    )
}

/// 글자는 이 배율의 크기로 그린 뒤 줄인다
const TEXT_SS: i32 = 4;

/// 글자 한 줄의 모양(화소별 진하기 0~255)
struct Mask {
    w: i32,
    h: i32,
    a: Vec<u8>,
}

/// DC 에 선택된 글꼴이 실제로 굵은 글꼴 파일인지(OS/2 표의 usWeightClass)
unsafe fn has_bold_face(hdc: HDC) -> bool {
    let mut b = [0u8; 2];
    let n = GetFontData(hdc, u32::from_le_bytes(*b"OS/2"), 4, Some(b.as_mut_ptr() as *mut _), 2);
    n != 2 || u16::from_be_bytes(b) >= 600
}

/// w x h 영역에 굵은 글자 s 를 그린 모양을 만든다
unsafe fn text_mask(face: &str, size: i32, s: &str, w: i32, h: i32, flags: DRAW_TEXT_FORMAT) -> Option<Mask> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let (bw, bh) = (w * TEXT_SS, h * TEXT_SS);
    let hdc = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(hdc);
        return None;
    };
    let old = SelectObject(hdc, bmp);
    let font = text_font(face, size * TEXT_SS);
    let old_font = SelectObject(hdc, HGDIOBJ(font.0));
    // 굵은 글꼴이 따로 없으면 윈도우의 흉내는 1px 뿐이라 줄이면 티가 나지 않는다: 옆으로 겹쳐 그려 보강한다
    let extra = if has_bold_face(hdc) { 0 } else { (size * TEXT_SS / 24).max(1) };
    for dx in 0..=extra {
        draw_text(hdc, font, s, &rect(dx, 0, bw - extra + dx, bh), rgb(255, 255, 255), flags);
    }
    let _ = GdiFlush();
    let src = std::slice::from_raw_parts(bits as *const u8, bw as usize * bh as usize * 4);
    let n = TEXT_SS as usize;
    let mut a = vec![0u8; w as usize * h as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let mut sum = 0u32;
            for j in 0..n {
                let row = (y * n + j) * bw as usize + x * n;
                for i in 0..n {
                    sum += src[(row + i) * 4 + 1] as u32;
                }
            }
            let c = sum as f32 / (n * n) as f32 / 255.0;
            a[y * w as usize + x] = (((c - 0.5) * 1.3 + 0.55).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    SelectObject(hdc, old_font);
    SelectObject(hdc, old);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(hdc);
    Some(Mask { w, h, a })
}

/// 글자 모양을 BGRA 화면 버퍼의 (x, y) 위치에 color 로 섞는다
fn blend_mask(buf: &mut [u8], width: i32, height: i32, m: &Mask, x: i32, y: i32, color: (u8, u8, u8)) {
    let bgr = [color.2, color.1, color.0];
    for j in 0..m.h {
        let py = y + j;
        if py < 0 || py >= height {
            continue;
        }
        for i in 0..m.w {
            let px = x + i;
            let a = m.a[(j * m.w + i) as usize] as u32;
            if a == 0 || px < 0 || px >= width {
                continue;
            }
            let at = (py as usize * width as usize + px as usize) * 4;
            for (d, c) in buf[at..at + 3].iter_mut().zip(bgr) {
                *d = ((*d as u32 * (255 - a) + c as u32 * a + 127) / 255) as u8;
            }
        }
    }
}

/// 흰 바탕에 정보, 장면, 시간을 그린다
unsafe fn compose(job: &Job, l: &Layout, frames: &[(f64, Option<RgbImage>)]) -> Option<RgbImage> {
    let hdc = CreateCompatibleDC(None);
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: l.width,
            biHeight: -l.height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(hdc);
        return None;
    };
    let old = SelectObject(hdc, bmp);
    fill_rect(hdc, &rect(0, 0, l.width, l.height), rgb(255, 255, 255));

    let cell = |i: usize| {
        let x = l.margin + (l.cw + l.margin) * (i % job.cols) as i32;
        let y = l.head_h + (l.ch + l.margin) * (i / job.cols) as i32;
        (x, y)
    };
    for i in 0..frames.len() {
        let (x, y) = cell(i);
        fill_rect(hdc, &rect(x + l.shadow, y + l.shadow, x + l.cw + l.shadow, y + l.ch + l.shadow), rgb(190, 190, 190));
        fill_rect(hdc, &rect(x, y, x + l.cw, y + l.ch), rgb(0, 0, 0));
    }
    let _ = GdiFlush();
    let buf = std::slice::from_raw_parts_mut(bits as *mut u8, l.width as usize * l.height as usize * 4);
    if job.info {
        let size = ((15.0 * l.k).round() as i32).max(10);
        let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        for (i, line) in job.header.iter().enumerate() {
            let y = l.margin + l.line_h * i as i32;
            if let Some(m) = text_mask(&job.font, size, line, l.width - l.margin * 2, l.line_h, flags) {
                blend_mask(buf, l.width, l.height, &m, l.margin, y, (30, 30, 30));
            }
        }
    }
    for (i, (_, img)) in frames.iter().enumerate() {
        let Some(img) = img else { continue };
        let (x, y) = cell(i);
        for (ix, iy, p) in img.enumerate_pixels() {
            let at = ((y + iy as i32) as usize * l.width as usize + (x + ix as i32) as usize) * 4;
            buf[at] = p[2];
            buf[at + 1] = p[1];
            buf[at + 2] = p[0];
        }
    }

    if job.time {
        let size = (l.ch / 7).min((17.0 * l.k).round() as i32).max(9);
        let b = (size / 12).max(1);
        let flags = DT_CENTER | DT_BOTTOM | DT_SINGLELINE | DT_NOPREFIX;
        for (i, (t, _)) in frames.iter().enumerate() {
            let (x, y) = cell(i);
            let Some(m) = text_mask(&job.font, size, &clock(*t), l.cw, l.ch - b * 2, flags) else { continue };
            for dx in [-b, 0, b] {
                for dy in [-b, 0, b] {
                    if dx != 0 || dy != 0 {
                        blend_mask(buf, l.width, l.height, &m, x + dx, y + dy, (0, 0, 0));
                    }
                }
            }
            blend_mask(buf, l.width, l.height, &m, x, y, (255, 255, 255));
        }
    }
    let _ = GdiFlush();

    let mut out = RgbImage::new(l.width as u32, l.height as u32);
    for (p, s) in out.pixels_mut().zip(buf.chunks_exact(4)) {
        p.0 = [s[2], s[1], s[0]];
    }
    SelectObject(hdc, old);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(hdc);
    Some(out)
}

/// "영상이름.jpg" 로 저장한다
fn save(job: &Job, img: RgbImage) -> Result<String, String> {
    let stem = Path::new(&job.path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "snapshot".to_string());
    let ext = if job.png { "png" } else { "jpg" };
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while job.out_dir.join(&name).exists() {
        name = format!("{stem} ({n}).{ext}");
        n += 1;
    }
    let out = job.out_dir.join(&name);
    let fail = || "저장하지 못했습니다. 저장 폴더를 확인해 주세요".to_string();
    if job.png {
        img.save(&out).map_err(|_| fail())?;
    } else {
        let file = std::fs::File::create(&out).map_err(|_| fail())?;
        let mut w = std::io::BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, job.quality).encode_image(&img).map_err(|_| fail())?;
        std::io::Write::flush(&mut w).map_err(|_| fail())?;
    }
    Ok(name)
}
