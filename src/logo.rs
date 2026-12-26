// 빈 화면 가운데의 로고(원형 재생 버튼 + "MD 플레이어")

use image::imageops::{resize, FilterType};

static LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

// logo.png 는 782 x 171 이고, 그 안의 아이콘 지름은 168.7 이다
pub const WIDTH: f32 = 782.0 * 61.0 / 168.7;
pub const HEIGHT: f32 = 171.0 * 61.0 / 168.7;

/// 로고를 w x h 크기로 줄여 px(0xAARRGGBB, 위에서 아래 순서)에 채운다
pub fn draw(px: &mut [u32], w: usize, h: usize) {
    px.fill(0xFF00_0000);
    let Ok(img) = image::load_from_memory(LOGO_PNG) else { return };
    let mut img = img.to_rgba8();
    // 줄이기 전에 검은 바탕과 먼저 합쳐야 투명한 부분의 색이 가장자리에 번지지 않는다
    for p in img.pixels_mut() {
        let a = p[3] as u32;
        for i in 0..3 {
            p[i] = ((p[i] as u32 * a + 127) / 255) as u8;
        }
        p[3] = 255;
    }
    let small = resize(&img, w as u32, h as u32, FilterType::Lanczos3);
    for (dst, p) in px.iter_mut().zip(small.pixels()) {
        *dst = 0xFF00_0000 | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
    }
}
