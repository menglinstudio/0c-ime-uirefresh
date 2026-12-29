//! 用同一張預乘 Alpha 點陣圖合成選字窗、外圈和陰影，讓桌面透過圓角與外圈顯示。
use crate::palette::Palette;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, FillRect, SetPixelV, HBRUSH,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HDC,
    HGDIOBJ, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

/// 預留 1px 陰影位移及 3 倍標準差，讓陰影在視窗邊緣前消失。
pub fn margin(dpi: u32) -> i32 {
    ((4 * dpi + 95) / 96) as i32
}

// 圓角矩形的有號距離，負值代表在內部。只有邊緣需要計算。
fn distance(x: f32, y: f32, radius: f32) -> f32 {
    let dx = radius - x;
    let dy = radius - y;
    if dx > 0.0 && dy > 0.0 {
        (dx * dx + dy * dy).sqrt() - radius
    } else {
        dx.max(dy) - radius
    }
}

fn composite(pixels: &mut [u32], width: usize, height: usize, dpi: u32, frame_radius: i32, colors: Palette) {
    let scale = dpi as f32 / 96.0;
    let pad = margin(dpi) as usize;
    let radius = (frame_radius as f32).min((width.min(height) - 2 * pad) as f32 / 2.0);
    let ring = colors.ring_alpha as f32 / 255.0;
    // COLORREF 是 BGR，32 位元 DIB 的整數表示是 ARGB。
    let rgb = colors.ring.swap_bytes() >> 8;
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        let dy = y.min(height - 1 - y) as f32 + 0.5 - pad as f32;
        let shadow_y = (y as f32 + 0.5 - scale).min(height as f32 - y as f32 - 0.5 + scale) - pad as f32;
        for (x, pixel) in row.iter_mut().enumerate() {
            let dx = x.min(width - 1 - x) as f32 + 0.5 - pad as f32;
            if dx.min(dy) >= radius {
                *pixel |= 0xff00_0000;
                continue;
            }
            let d = distance(dx, dy, radius);
            if d <= -0.5 {
                *pixel |= 0xff00_0000;
                continue;
            }
            let body = (0.5 - d).clamp(0.0, 1.0);
            let edge = ((scale + 0.5 - d).clamp(0.0, 1.0) - body) * ring;
            // shadow-sm：兩層黑色 10% 陰影，皆下移 1px，模糊 3px 與 2px，第二層內縮 1px。
            let sd = distance(dx, shadow_y, radius);
            let blur = |distance: f32, sigma: f32| {
                let z = (0.5 - distance / (5.0 * sigma)).clamp(0.0, 1.0);
                0.10 * z * z * (3.0 - 2.0 * z)
            };
            let soft = blur(sd, 1.5 * scale);
            let shadow = soft + (1.0 - soft) * blur(sd + scale, scale);
            let alpha = body + edge + (1.0 - body - edge) * shadow;
            let channel = |shift: u32| {
                let fill = ((*pixel >> shift) & 255) as f32;
                let line = ((rgb >> shift) & 255) as f32;
                ((fill * body + line * edge).round() as u32) << shift
            };
            *pixel = ((alpha * 255.0).round() as u32) << 24 | channel(16) | channel(8) | channel(0);
        }
    }
}
/// 鍵帽的直邊整段填色。圓角只在建立主題時計算一次內外弧的像素覆蓋率。
pub struct KeycapBorder {
    radius: i32,
    stroke: i32,
    brush: HBRUSH,
    corner: Vec<(i32, i32, COLORREF)>,
}

impl KeycapBorder {
    pub fn new(radius: i32, stroke: i32, colors: Palette) -> Self {
        let foreground = colors.key_color(false);
        let mut corner = Vec::new();
        for y in 0..radius {
            for x in 0..radius {
                let d = distance(x as f32 + 0.5, y as f32 + 0.5, radius as f32);
                let outer = (0.5 - d).clamp(0.0, 1.0);
                let inner = (0.5 - d - stroke as f32).clamp(0.0, 1.0);
                let coverage = outer - inner;
                if coverage > 0.0 {
                    let channel = |shift: u32| {
                        let bg = ((colors.background >> shift) & 255) as f32;
                        let fg = ((foreground >> shift) & 255) as f32;
                        (bg + (fg - bg) * coverage).round() as u32
                    };
                    corner.push((x, y, COLORREF(channel(0) | channel(8) << 8 | channel(16) << 16)));
                }
            }
        }
        let brush = unsafe { windows::Win32::Graphics::Gdi::CreateSolidBrush(COLORREF(foreground)) };
        Self { radius, stroke, brush, corner }
    }

    pub unsafe fn draw(&self, dc: HDC, rect: RECT) {
        let RECT { left, top, right, bottom } = rect;
        let r = self.radius;
        let w = self.stroke;
        for edge in [
            RECT { left: left + r, top, right: right - r, bottom: top + w },
            RECT { left: left + r, top: bottom - w, right: right - r, bottom },
            RECT { left, top: top + r, right: left + w, bottom: bottom - r },
            RECT { left: right - w, top: top + r, right, bottom: bottom - r },
        ] {
            FillRect(dc, &edge, self.brush);
        }
        for &(x, y, color) in &self.corner {
            for px in [left + x, right - 1 - x] {
                for py in [top + y, bottom - 1 - y] {
                    let _ = SetPixelV(dc, px, py, color);
                }
            }
        }
    }
}

impl Drop for KeycapBorder {
    fn drop(&mut self) {
        unsafe { let _ = DeleteObject(HGDIOBJ(self.brush.0)); }
    }
}


/// 每份主題只計算一次左上角的混色，其他三角用鏡射，略過完全反白的像素。
pub struct SelectionCorners(Vec<(usize, usize, u32)>);

impl SelectionCorners {
    pub fn new(radius: i32, colors: Palette) -> Self {
        let mut corner = Vec::new();
        let r = radius as f32;
        for y in 0..radius {
            for x in 0..radius {
                let d = distance(x as f32 + 0.5, y as f32 + 0.5, r);
                let coverage = (0.5 - d).clamp(0.0, 1.0);
                if coverage == 1.0 {
                    continue;
                }
                // COLORREF 按低位元到高位元依序為 R、G、B；DIB 用 B、G、R。
                let channel = |shift: u32| {
                    let bg = ((colors.background >> shift) & 255) as f32;
                    let fg = ((colors.selection >> shift) & 255) as f32;
                    (bg + (fg - bg) * coverage).round() as u32
                };
                let rgb = (channel(0) << 16) | (channel(8) << 8) | channel(16);
                corner.push((x as usize, y as usize, rgb));
            }
        }
        Self(corner)
    }

    /// 座標相對於加陰影之前的內容區。同步 GDI 後直接修改原本的 DIB。
    pub fn apply(&self, pixels: &mut [u32], stride: usize, rect: RECT) {
        if rect.left < 0 || rect.top < 0 || rect.right <= rect.left || rect.bottom <= rect.top
            || rect.right as usize > stride || rect.bottom as usize > pixels.len() / stride
        {
            return;
        }
        let (left, right) = (rect.left as usize, rect.right as usize - 1);
        let (top, bottom) = (rect.top as usize, rect.bottom as usize - 1);
        for &(x, y, rgb) in &self.0 {
            if 2 * x > right - left || 2 * y > bottom - top {
                continue;
            }
            for line in [top + y, bottom - y] {
                pixels[line * stride + left + x] = rgb;
                pixels[line * stride + right - x] = rgb;
            }
        }
    }
}

/// 先用原本的 GDI / DirectWrite 座標畫內容，再移到留有陰影空間的位置。
pub unsafe fn render(
    hwnd: HWND,
    print: Option<HDC>,
    rc: RECT,
    dpi: u32,
    frame_radius: i32,
    colors: Palette,
    corners: &SelectionCorners,

    paint: impl FnOnce(HDC, RECT) -> Option<RECT>,
) {
    let (width, height) = (rc.right, rc.bottom);
    let pad = margin(dpi);
    if width <= 2 * pad || height <= 2 * pad {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() {
        return;
    }
    let mut bits = std::ptr::null_mut();
    let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(dc);
        return;
    };
    let len = width as usize * height as usize;
    // GDI 不會初始化透明區的像素；建立 Rust 切片前先清空整張 DIB。
    bits.cast::<u32>().write_bytes(0, len);
    let old = SelectObject(dc, HGDIOBJ(bitmap.0));
    let body = RECT { right: width - 2 * pad, bottom: height - 2 * pad, ..Default::default() };
    let selection = paint(dc, body);
    let _ = GdiFlush();
    let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), len);
    if let Some(rect) = selection {
        corners.apply(pixels, width as usize, rect);
    }
    for y in (0..body.bottom as usize).rev() {
        let start = y * width as usize;
        pixels.copy_within(start..start + body.right as usize, start + pad as usize * (width as usize + 1));
    }
    composite(pixels, width as usize, height as usize, dpi, frame_radius, colors);
    if let Some(dest) = print {
        let _ = BitBlt(dest, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY);
    } else {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE { cx: width, cy: height };
        let _ = UpdateLayeredWindow(
            hwnd, None, None, Some(&size), Some(dc), Some(&POINT::default()),
            COLORREF(0), Some(&blend), ULW_ALPHA,
        );
    }
    SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let _ = DeleteDC(dc);
}
