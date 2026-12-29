//! 在 platforms/windows 執行 cargo run -p zuin-ui --example preview。
//! 直接呼叫候選窗繪製函式，避免占用已安裝輸入法的互斥鎖與管道。
use std::cell::Cell;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateCompatibleDC, DeleteDC, DeleteObject, GetObjectW, GetSysColorBrush,
    SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAP, COLOR_WINDOW, HALFTONE,
    HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{w, HSTRING, Result};
use zuin_ui::candidate;
use zuin_win_common::{UiCandidate, UiMessage};

thread_local! {
    static POPUP: Cell<HWND> = Cell::new(HWND::default());
    static MODE: Cell<usize> = const { Cell::new(3) };
    static SIZE: Cell<u32> = const { Cell::new(18) };
    static SELECTED: Cell<i64> = const { Cell::new(1) };
    static WALLPAPER: Cell<Option<Wallpaper>> = const { Cell::new(None) };
}

const WORDS: [&str; 6] = ["你", "你好", "你今天好嗎", "好", "你好嗎", "y4h6"];

fn words(mode: usize) -> &'static [&'static str] {
    match mode {
        4 | 5 => &[],
        6 => &WORDS[..2],
        _ => &WORDS,
    }
}

// 預覽直接使用 Windows 內建桌布，讓選字窗跨過不同顏色，方便比對毛玻璃效果。
#[derive(Clone, Copy)]
struct Wallpaper {
    bitmap: HBITMAP,
    width: i32,
    height: i32,
}

impl Wallpaper {
    unsafe fn load() -> Option<Self> {
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR")?).join(r"Web\Wallpaper");
        for name in [r"ThemeB\img27.jpg", r"Windows\img0.jpg"] {
            let path = HSTRING::from(dir.join(name).as_os_str());
            let image: Result<IShellItemImageFactory> = SHCreateItemFromParsingName(&path, None);
            let bitmap = match image.and_then(|source| source.GetImage(SIZE { cx: 1600, cy: 900 }, SIIGBF_THUMBNAILONLY)) {
                Ok(bitmap) => bitmap,
                Err(err) => {
                    eprintln!("無法讀取預覽桌布 {name}：{err}");
                    continue;
                }
            };
            let mut info = BITMAP::default();
            GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast()));
            if info.bmWidth > 0 && info.bmHeight > 0 {
                return Some(Self { bitmap, width: info.bmWidth, height: info.bmHeight });
            }
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        None
    }

    unsafe fn draw(self, host: HWND, dc: HDC) -> bool {
        let mut rc = RECT::default();
        if GetClientRect(host, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
            return false;
        }
        // 以中心裁切填滿整個預覽區，縮放視窗時不拉伸圖片。
        let w = self.width.min(self.height * rc.right / rc.bottom).max(1);
        let h = self.height.min(self.width * rc.bottom / rc.right).max(1);
        let src = CreateCompatibleDC(Some(dc));
        if src.is_invalid() {
            return false;
        }
        let old = SelectObject(src, HGDIOBJ(self.bitmap.0));
        let _ = SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        let painted = StretchBlt(
            dc, 0, 0, rc.right, rc.bottom, Some(src),
            (self.width - w) / 2, (self.height - h) / 2, w, h, SRCCOPY,
        );
        SelectObject(src, old);
        let _ = DeleteDC(src);
        painted.as_bool()
    }
}

unsafe fn refresh(host: HWND) {
    let popup = POPUP.get();
    if popup.is_invalid() {
        return;
    }
    if GetForegroundWindow() != host || IsIconic(host).as_bool() {
        let _ = ShowWindow(popup, SW_HIDE);
        return;
    }
    let mut point = POINT { x: 24, y: 16 };
    if !ClientToScreen(host, &mut point).as_bool() {
        return;
    }
    let mode = MODE.get();
    let candidates = words(mode)
        .iter()
        .enumerate()
        .map(|(index, word)| UiCandidate {
            id: index as i64 + 1,
            text: word.to_string(),
            note: match index {
                1 => "近音 ㄋㄧˇ ㄏㄠˇ".into(),
                3 => "讀音".into(),
                5 => "原始按鍵".into(),
                _ => String::new(),
            },
            ..Default::default()
        })
        .collect();
    candidate::present(
        popup,
        UiMessage {
            show: true,
            owner: std::process::id(),
            x: point.x,
            y: point.y,
            h: 20,
            candidates,
            columns: match mode { 1 => 1, 2 => 2, _ => 10 },
            title: match mode {
                1 => "修改「測試」 · Tab 切換詞長",
                2 => "修改「測試」 · Tab 展開多排",
                3 => "修改「測試」",
                _ => "",
            }.into(),
            suggestion: match mode { 4 => "tab → table", 5 => "以", _ => "" }.into(),
            highlight: SELECTED.get(),
            font_size: SIZE.get(),
            page: 1,
            pages: if mode <= 3 { 2 } else { 1 },
            ..Default::default()
        },
    );
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            if WALLPAPER.get().is_some_and(|image| image.draw(hwnd, HDC(wp.0 as *mut _))) {
                return LRESULT(1);
            }
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_KEYDOWN => {
            let count = words(MODE.get()).len().max(1) as i64;
            match wp.0 {
                0x31..=0x36 => {
                    MODE.set(wp.0 - 0x30);
                    SELECTED.set(1);
                }
                0x20 => SIZE.set(match SIZE.get() {
                    18 => 24,
                    24 => 32,
                    _ => 18,
                }),
                0x25 | 0x26 => SELECTED.set((SELECTED.get() + count - 1) % count),
                0x27 | 0x28 => SELECTED.set((SELECTED.get() + 1) % count),
                0x1b => return DefWindowProcW(hwnd, WM_CLOSE, wp, lp),
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
            refresh(hwnd);
        }
        WM_MOVE | WM_SIZE | WM_SETFOCUS => refresh(hwnd),
        WM_KILLFOCUS => {
            let _ = ShowWindow(POPUP.get(), SW_HIDE);
        }
        WM_DESTROY => {
            if let Some(image) = WALLPAPER.take() {
                let _ = DeleteObject(HGDIOBJ(image.bitmap.0));
            }
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

unsafe extern "system" fn popup_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    candidate::handle(hwnd, msg, wp, lp).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("ZuinPreviewHost");
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() {
            WALLPAPER.set(Wallpaper::load());
            CoUninitialize();
        }
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            hInstance: instance,
            lpszClassName: class,
            lpfnWndProc: Some(host_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            ..Default::default()
        });
        let host = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            w!("選字窗預覽   1 直排   2 兩欄   3 橫排   4 英文 Tab   5 中文 Tab   6 短橫排   空白鍵 字級   方向鍵 選字   Esc 關閉"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, 1000, 470,
            None, None, Some(instance), None,
        )?;
        let popup_class = w!("ZuinPreviewCandidate");
        candidate::register_class(instance, popup_class, Some(popup_proc));
        POPUP.set(candidate::create(instance, popup_class, Some(host))?);
        let _ = ShowWindow(host, SW_SHOWNORMAL);
        refresh(host);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        candidate::release_theme();
    }
    Ok(())
}
