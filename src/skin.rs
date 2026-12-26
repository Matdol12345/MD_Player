//! 컨트롤 바 테마(디자인) 선택
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Skin {
    /// 플로팅 바: 떠 있는 둥근 카드
    Basic,
    /// 플랫 바: 창 아래에 꽉 붙는 납작한 바(버튼 한 줄)
    Slim,
    /// 버튼 바: 플랫 바와 버튼 순서는 같고, 구분선이 있는 사각 버튼 모양
    Button,
}

pub fn current() -> Skin {
    match cfg().pic[Q_SKIN] {
        1 => Skin::Slim,
        2 => Skin::Button,
        _ => Skin::Basic,
    }
}

/// 컨트롤 바 창의 위치(화면 좌표)
pub fn ctl_bar_rect(video: RECT, cd: u32) -> RECT {
    match current() {
        Skin::Basic => ctl_bar_rect_basic(video, cd),
        Skin::Slim | Skin::Button => bar_slim::bar_rect(video, cd),
    }
}

/// 진행 바의 (왼쪽, 오른쪽, 세로 중심)
pub fn seek_track(w: i32, dpi: u32) -> (i32, i32, i32) {
    match current() {
        Skin::Basic => seek_track_basic(w, dpi),
        Skin::Slim | Skin::Button => bar_slim::seek_track(w, dpi),
    }
}

/// 재생 시간 글자 영역
pub fn time_rect(w: i32, dpi: u32) -> RECT {
    match current() {
        Skin::Basic => time_rect_basic(w, dpi),
        Skin::Slim | Skin::Button => bar_slim::time_rect(w, dpi),
    }
}

/// 버튼 배치(그리기와 클릭 판정이 함께 쓴다)
pub fn ctl_items(w: i32, dpi: u32) -> Vec<(Item, RECT)> {
    match current() {
        Skin::Basic => ctl_items_basic(w, dpi),
        Skin::Slim | Skin::Button => bar_slim::ctl_items(w, dpi),
    }
}

/// 컨트롤 바 그리기
pub unsafe fn paint_ctl_pass(hdc: HDC, rc: RECT, s: &St, ss: i32) {
    match current() {
        Skin::Basic => paint_ctl_pass_basic(hdc, rc, s, ss),
        Skin::Slim | Skin::Button => bar_slim::paint(hdc, rc, s, ss),
    }
}

/// 컨트롤 바의 주요 버튼이 모두 보이는 최소 폭(픽셀)
pub fn ctl_min_w(dpi: u32) -> i32 {
    match current() {
        Skin::Basic => ctl_min_w_basic(dpi),
        Skin::Slim | Skin::Button => bar_slim::min_w(dpi),
    }
}

/// 볼륨 슬라이더의 왼쪽 여백(그리기와 클릭 계산이 함께 쓴다)
pub fn vol_inset_left(dpi: u32) -> i32 {
    sc(3, dpi)
}

/// 볼륨 슬라이더의 오른쪽 여백(그리기와 클릭 계산이 함께 쓴다)
pub fn vol_inset(dpi: u32) -> i32 {
    sc(8, dpi)
}
