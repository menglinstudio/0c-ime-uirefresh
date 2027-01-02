//! 候選窗的繪製與視窗行為。`0c-ui.exe` 用它畫一般桌面上的候選窗；TSF DLL 在沙箱或系統沉浸式
//! 介面（例如 Windows 搜尋框）裡，用同一份程式在宿主行程內畫候選窗——另一個行程的視窗
//! 在一般桌面層，會被這些介面蓋住，宿主行程擁有的視窗才和它們同層。
//! 畫面狀態跟著視窗（GWLP_USERDATA），同一行程可以有多個候選窗（每個 TSF 執行緒一個）。
use crate::color_text;
use crate::frame;

use crate::palette::{self, Palette};
use crate::placement;

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{AddFontMemResourceEx, RemoveFontMemResourceEx};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW,
    EndPaint, FillRect, GetDC, GetGlyphOutlineW, FIXED, GGO_METRICS, GLYPHMETRICS, MAT2,
    GetMonitorInfoW, GetTextExtentPoint32W, GetTextFaceW, GetTextMetricsW, InvalidateRect, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    SelectObject, SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_NOPREFIX,
    DT_SINGLELINE, DT_END_ELLIPSIS, DT_VCENTER, DT_RIGHT,
    DT_WORDBREAK, FW_MEDIUM,
    HBRUSH, HDC, HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetAncestor, GetClientRect, GetForegroundWindow, GetGUIThreadInfo, GetWindow,
    GetWindowLongPtrW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, GUITHREADINFO, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    GA_ROOT, GWLP_USERDATA, GWL_EXSTYLE, GW_OWNER, HWND_TOPMOST, IDC_ARROW,
    MA_NOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_APP, WM_DPICHANGED, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_NCDESTROY, WM_PAINT, WM_PRINTCLIENT, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
    WS_EX_LAYERED, WM_THEMECHANGED, WM_TIMER, WNDCLASSW, WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows_core::{w, PCWSTR};
use zuin_win_common::{
    heading_height,
    candidate_cells, candidate_key, font_size, has_content, header_height, header_lines, hit_candidate, large_heading,
    menu_heading, notice_expires, notice_row, product, CandidateCell, UiCandidate, UiMessage, NOTICE_MS, STANDARD_FONT_SIZE, WM_SELECT_CANDIDATE,
};

const WM_ZUIN_REFLOW: u32 = WM_APP + 2;
/// 一次性提示（notice）顯示 NOTICE_MS 後收起；下一鍵的訊息沒有提示時也會收起。
/// 標示加詞範圍時的說明（marking）不計時，留到標示結束。
const NOTICE_TIMER: usize = 0x0c01;

/// 候選窗的畫面狀態（#396 把「要求的字級」與「實際畫的字級」分開存）。
#[derive(Default)]
struct View {
    /// 最近一次呈現的訊息。font_size 保持 DLL 要求的字級：提示收起、DPI 改變後用它重畫時從要求的字級重新量，
    /// 放得下就長回來（以前把縮過的字級寫回訊息，之後就再也長不回來）。
    message: Option<UiMessage>,
    /// 實際畫的字級（候選窗比工作區大時比要求的小，見 fit）；繪製與滑鼠命中用它。
    size: u32,
    /// 上一次縮到哪一級，下一次 present 從那裡開始量（見 FitMemo）。隱藏候選窗時保留。
    memo: Option<FitMemo>,

}

type State = RefCell<View>;

/// 上一次 present 縮到的字級（#396）。要求的字級、DPI 與工作區都相同時，下一次從這一級開始量，
/// 不必每個按鍵都從要求的字級一級一級縮下來（每級都要量一次整個候選窗）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct FitMemo {
    requested: u32,
    dpi: u32,
    work: (i32, i32),
    size: u32,
}

/// 註冊候選窗的視窗類別；wndproc 由呼叫端提供（DLL 要在裡面攔 panic），內容交給 [`handle`]。
pub fn register_class(instance: HINSTANCE, class: PCWSTR, wndproc: WNDPROC) {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: wndproc,
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        });
    }
}

/// 建立不搶焦點的 topmost 候選窗。owner 決定視窗所在的層級：沉浸式介面要用宿主的視窗當 owner。
pub fn create(instance: HINSTANCE, class: PCWSTR, owner: Option<HWND>) -> windows_core::Result<HWND> {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
            class,
            product::WINDOW_TITLE,
            WS_POPUP,
            0,
            0,
            10,
            10,
            owner,
            None,
            Some(instance),
            None,
        )?;
        let state: Box<State> = Box::new(RefCell::new(View::default()));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as _); // `as _`：32 位元版是 SetWindowLongW（i32）
        Ok(hwnd)
    }
}

fn with_state<R>(hwnd: HWND, f: impl FnOnce(&State) -> R) -> Option<R> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    unsafe { ptr.as_ref() }.map(f)
}

fn current(hwnd: HWND) -> Option<UiMessage> {
    with_state(hwnd, |s| s.borrow().message.clone()).flatten()
}

/// 最近一次呈現的訊息與實際畫的字級。
fn shown(hwnd: HWND) -> Option<(UiMessage, u32)> {
    with_state(hwnd, |s| {
        let view = s.borrow();
        view.message.clone().map(|m| (m, view.size))
    })
    .flatten()
}

struct Theme {
    // 主題釋放字型後才能移除行程私有的字型資源。
    _fonts: Arc<PrivateFonts>,
    font: HFONT,
    cjk: HFONT,
    small_cjk: HFONT,
    emoji: HFONT,
    color_emoji: Option<color_text::ColorText>,
    small: HFONT,
    number: HFONT,
    number_cjk: HFONT,
    number_centers: [i32; 2],
    bg: HBRUSH,
    highlight: HBRUSH,
    window_pad: i32,
    selection_margin: i32,
    selection_pad_x: i32,
    selection_pad_y: i32,
    selection_corners: frame::SelectionCorners,
    frame_radius: i32,
    line_height: i32,
    column_gap: i32,
    suggestion_gap: i32,
    keycap_pad_x: i32,
    note_gap: i32,
    note_min_label: i32,
    key_pad_x: i32,
    candidate_pad_x: i32,
    grid_limit: i32,
    footer_gap: i32,
    ink_centers: [i32; 4],
    tab_center: i32,
    keycap_border: frame::KeycapBorder,
    min_width: i32,
    row: i32,
    small_row: i32,
    colors: Palette,
}

/// 每個執行緒最多留幾份主題（#396）。候選窗放不下要縮字級時會量相鄰的幾級，只留一份的話量一級就換掉一份，
/// 每個按鍵都要重建字型、筆刷、讀色盤與 D2D 物件；字級的鍵很少，留幾份就夠。
const THEME_CACHE: usize = 4;

thread_local! {
    /// 快取的鍵是 (DPI, 候選字字級)，最近用的在前面。
    static THEME: RefCell<Vec<((u32, u32), Rc<Theme>)>> = const { RefCell::new(Vec::new()) };
}

/// 釋放本執行緒快取的字型、筆刷與彩色 Emoji 的 Direct2D render target（連同它的 D2D factory 與 DXGI 物件，#371）。
/// 不能留給執行緒結束時的 thread_local 解構：0c-ui 結束時那是在 ExitProcess 裡，其他執行緒已被終止、
/// 載入器鎖握著，DXGI 釋放 factory 時丟出例外（WER 紀錄）；DLL 裡則是在宿主執行緒的 DLL_THREAD_DETACH。
/// 候選窗銷毀（WM_NCDESTROY）與 0c-ui 的訊息迴圈結束時呼叫；之後還要畫時 [`theme`] 照常重建。
/// 可重複呼叫；thread_local 已在解構、或正被借用中（不會發生）時什麼都不做，不 panic。
pub fn release_theme() {
    let released = THEME
        .try_with(|cell| cell.try_borrow_mut().ok().map(|mut cached| std::mem::take(&mut *cached)))
        .ok()
        .flatten();
    // 借用結束後才釋放：Theme 的 Drop 先刪 GDI 物件，接著 ColorText 先放 render target（最後一個參照放掉 D2D
    // factory，factory 再放 DXGI），DirectWrite 的文字格式最後。
    drop(released);
}

/// 本執行緒現在有沒有快取的主題（測試用）。
#[cfg(test)]
fn theme_cached() -> bool {
    THEME.with(|cell| !cell.borrow().is_empty())
}

/// 字型與筆刷依 DPI、候選字大小（#396，`size` 是 96 DPI 時的候選字像素，見 common::font_size）與系統主題快取；
/// 系統變更訊息會清除快取。
fn theme(dpi: u32, size: u32) -> Rc<Theme> {
    let (t, evicted) = THEME.with(|cell| {
        let mut cached = cell.borrow_mut();
        if let Some(at) = cached.iter().position(|(key, _)| *key == (dpi, size)) {
            let entry = cached.remove(at);
            let t = entry.1.clone();
            cached.insert(0, entry);
            return (t, Vec::new());
        }
        let t = Rc::new(build_theme(dpi, size));
        cached.insert(0, ((dpi, size), t.clone()));
        let evicted = if cached.len() > THEME_CACHE { cached.split_off(THEME_CACHE) } else { Vec::new() };
        (t, evicted)
    });
    drop(evicted); // 借用結束後才釋放（同 release_theme）
    t
}

/// 96 DPI、標準字級時的像素換成實際像素：先照 DPI（系統的顯示縮放），再照候選字大小對標準 18 的比例（#396），
/// 字型、列高、留白一起放大，量測、繪製與滑鼠命中都用同一份。
fn scaled(px: i32, dpi: u32, size: u32) -> i32 {
    let den = 96 * STANDARD_FONT_SIZE as i64;
    ((px as i64 * dpi as i64 * size as i64 + den / 2) / den) as i32
}

/// GDI 找不到指定字型時會自行代換。比對實際名稱，才能依序選用下一個字型。
unsafe fn find_face(px: i32, families: &[PCWSTR]) -> Option<HFONT> {
    let dc = GetDC(None);
    for &family in families {
        let font = CreateFontW(
            -px, 0, 0, 0, FW_MEDIUM.0 as i32, 0, 0, 0, DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32, family,
        );
        if font.is_invalid() {
            continue;
        }
        let old = SelectObject(dc, HGDIOBJ(font.0));
        let mut name = [0u16; 32];
        let len = GetTextFaceW(dc, Some(&mut name)).max(0) as usize;
        SelectObject(dc, old);
        if name[..len].strip_suffix(&[0]).unwrap_or(&name[..len]) == family.as_wide() {
            ReleaseDC(None, dc);
            return Some(font);
        }
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
    ReleaseDC(None, dc);
    None
}

unsafe fn ui_font(px: i32, families: &[PCWSTR]) -> HFONT {
    if let Some(font) = find_face(px, families) {
        return font;
    }
    CreateFontW(
        -px, 0, 0, 0, FW_MEDIUM.0 as i32, 0, 0, 0, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32, w!("Microsoft JhengHei UI"),
    )
}

/// 記錄代表字形的可見中心（單位為半像素），避免不同字型的上下留白造成錯位。
/// 同一字型沿用相同基準，句點、箭頭和英文字母才不會各自浮動。
unsafe fn ink_center(dc: HDC, font: HFONT, sample: &str) -> i32 {
    let old = SelectObject(dc, HGDIOBJ(font.0));
    let mut metrics = TEXTMETRICW::default();
    let _ = GetTextMetricsW(dc, &mut metrics);
    let one = FIXED { value: 1, fract: 0 };
    let matrix = MAT2 { eM11: one, eM22: one, ..Default::default() };
    let mut top = i32::MAX;
    let mut bottom = i32::MIN;
    for ch in sample.chars() {
        let mut glyph = GLYPHMETRICS::default();
        let result = GetGlyphOutlineW(dc, ch as u32, GGO_METRICS, &mut glyph, 0, None, &matrix);
        if result != u32::MAX && glyph.gmBlackBoxY > 0 {
            let y = metrics.tmAscent - glyph.gmptGlyphOrigin.y;
            top = top.min(y);
            bottom = bottom.max(y + glyph.gmBlackBoxY as i32);
        }
    }
    SelectObject(dc, old);
    if top <= bottom { top + bottom } else { metrics.tmHeight }
}

// 選字窗與 TSF 宿主都能離線使用。GDI 會複製字型，已有相同字型時省下這份記憶體。
// 保留原始字型檔，隨 Windows 套件在 THIRD_PARTY_NOTICES.txt 附上兩份 OFL。
struct PrivateFonts(Vec<usize>);

impl PrivateFonts {
    fn acquire() -> Arc<Self> {
        static CACHE: Mutex<Weak<PrivateFonts>> = Mutex::new(Weak::new());
        let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(fonts) = cache.upgrade() {
            return fonts;
        }
        let mut handles = Vec::new();
        let faces: [(PCWSTR, &[u8]); 2] = [
            (w!("Google Sans Medium"), include_bytes!("../fonts/GoogleSans-Medium.ttf")),
            (w!("Noto Sans CJK TC Medium"), include_bytes!("../fonts/NotoSansCJKtc-Medium.otf")),
        ];
        for (family, bytes) in faces {
            unsafe {
                if let Some(font) = find_face(16, &[family]) {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                    continue;
                }
                let mut count = 0u32;
                let handle = AddFontMemResourceEx(bytes.as_ptr().cast(), bytes.len() as u32, None, &mut count);
                if !handle.is_invalid() {
                    handles.push(handle.0 as usize);
                }
            }
        }
        let fonts = Arc::new(Self(handles));
        *cache = Arc::downgrade(&fonts);
        fonts
    }
}

impl Drop for PrivateFonts {
    fn drop(&mut self) {
        for &handle in &self.0 {
            unsafe {
                let _ = RemoveFontMemResourceEx(HANDLE(handle as *mut c_void));
            }
        }
    }
}

fn build_theme(dpi: u32, size: u32) -> Theme {
    let fonts = PrivateFonts::acquire();
    let scale = |px: i32| scaled(px, dpi, size);
    let colors = palette::system_palette();
    let line_height = scale(24);
    let selection_pad_y = scale(2);
    let latin = [w!("Google Sans Medium"), w!("Google Sans"), w!("Noto Sans CJK TC Medium"), w!("Noto Sans CJK TC")];
    let cjk_faces = [w!("Noto Sans CJK TC Medium"), w!("Noto Sans CJK TC"), w!("Noto Sans TC Medium"), w!("Noto Sans TC")];
    unsafe {
        let font = ui_font(scale(16), &latin);
        let cjk = ui_font(scale(16), &cjk_faces);
        let small = ui_font(scale(12), &latin);
        let small_cjk = ui_font(scale(12), &cjk_faces);
        // 與 macOS 相同，數字與頁尾字級為候選字的 2/3，最後才取整數。
        let number_px = (scale(16) * 2 + 1) / 3;
        let number = ui_font(number_px, &latin);
        let number_cjk = ui_font(number_px, &cjk_faces);
        let dc = GetDC(None);
        let number_centers = [ink_center(dc, number, "8"), ink_center(dc, number_cjk, "頁")];
        let ink_centers = [
            ink_center(dc, font, "8"),
            ink_center(dc, cjk, "國"),
            ink_center(dc, small, "8"),
            ink_center(dc, small_cjk, "國"),
        ];
        let tab_center = ink_center(dc, small, "Tab");
        ReleaseDC(None, dc);
        Theme {
            _fonts: fonts,
            font,
            cjk,
            small,
            small_cjk,
            number,
            number_cjk,
            number_centers,
            ink_centers,
            tab_center,
            keycap_border: frame::KeycapBorder::new(scale(4), scale(1).max(1), colors),
            min_width: scaled(160, dpi, STANDARD_FONT_SIZE),
            color_emoji: if colors.color_fonts {
                color_text::ColorText::new(scale(24) as f32).ok()
            } else {
                None
            },
            emoji: ui_font(scale(24), &[w!("Segoe UI Emoji")]),
            bg: CreateSolidBrush(windows::Win32::Foundation::COLORREF(colors.background)),
            highlight: CreateSolidBrush(windows::Win32::Foundation::COLORREF(colors.selection)),
            colors,
            window_pad: scale(4),       // 視窗四邊內距
            selection_margin: scale(4), // 所有排列的反白區左右留白
            selection_pad_x: scale(4),  // 所有候選共用，切換反白時文字不移動
            selection_pad_y,
            selection_corners: frame::SelectionCorners::new(scale(8), colors),
            frame_radius: scale(12),
            line_height,
            column_gap: scale(4),       // 格狀欄距
            suggestion_gap: scaled(8, dpi, STANDARD_FONT_SIZE),
            keycap_pad_x: scale(4),
            note_gap: scale(8),
            note_min_label: scale(20),
            key_pad_x: scale(4),
            candidate_pad_x: scale(4),  // 候選字本身的左右內距，與鍵標分開
            grid_limit: scale(160),
            footer_gap: scaled(4, dpi, STANDARD_FONT_SIZE),
            row: line_height + 2 * selection_pad_y,
            small_row: scale(20),
        }
    }

}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            let _ = DeleteObject(HGDIOBJ(self.cjk.0));
            let _ = DeleteObject(HGDIOBJ(self.small_cjk.0));
            let _ = DeleteObject(HGDIOBJ(self.emoji.0));
            let _ = DeleteObject(HGDIOBJ(self.small.0));
            let _ = DeleteObject(HGDIOBJ(self.number.0));
            let _ = DeleteObject(HGDIOBJ(self.number_cjk.0));
            let _ = DeleteObject(HGDIOBJ(self.bg.0));
            let _ = DeleteObject(HGDIOBJ(self.highlight.0));
        }
    }
}
// 中英混排依字元分段。量寬和繪製採相同的字型與切點，避免 GDI 自行挑選中文字型。
fn latin(ch: u16) -> bool {
    ch < 0x0250 || (0x0300..=0x036f).contains(&ch)
}

impl Theme {
    fn face(&self, small: bool, is_latin: bool) -> HFONT {
        match (small, is_latin) {
            (false, true) => self.font,
            (false, false) => self.cjk,
            (true, true) => self.small,
            (true, false) => self.small_cjk,
        }
    }

}

/// 同一列的字依各字型的實際行框置中。沒有傳入位置時只量寬。
fn inline_text(hdc: HDC, t: &Theme, small: bool, text: &[u16], at: Option<(i32, i32, i32)>) -> i32 {
    text_runs(hdc, text, at, |is_latin| {
        let index = 2 * small as usize + (!is_latin) as usize;
        (t.face(small, is_latin), t.ink_centers[index])
    })
}

fn footer_text(hdc: HDC, t: &Theme, text: &[u16], at: Option<(i32, i32, i32)>) -> i32 {
    text_runs(hdc, text, at, |is_latin| {
        let font = if is_latin { t.number } else { t.number_cjk };
        (font, t.number_centers[(!is_latin) as usize])
    })
}

fn text_runs(hdc: HDC, text: &[u16], at: Option<(i32, i32, i32)>, face: impl Fn(bool) -> (HFONT, i32)) -> i32 {
    let mut width = 0;
    for run in text.chunk_by(|a, b| latin(*a) == latin(*b)) {
        let (font, center) = face(latin(run[0]));
        unsafe {
            let old = SelectObject(hdc, HGDIOBJ(font.0));
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(hdc, run, &mut extent);
            if let Some((x, y, height)) = at {
                let top = y + (height - center).div_euclid(2);
                let _ = TextOutW(hdc, x + width, top, run);
            }
            SelectObject(hdc, old);
            width += extent.cx;
        }
    }
    width
}

fn measure(hdc: HDC, font: HFONT, text: &[u16]) -> i32 {
    unsafe {
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let mut size = SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, text, &mut size);
        SelectObject(hdc, old);
        size.cx
    }
}

/// 編號縮小為候選字的 2/3，字母與符號鍵標維持正常字級。
fn candidate_prefix(i: usize, c: &UiCandidate) -> String {
    candidate_key(i, c)
}

/// 大易的空白鍵「␣」。正黑體沒有這個字，讓系統找替代字型不一定畫得出來，所以寬度與筆畫都自己來。
const SPACE_KEY: u16 = 0x2423;

/// 「␣」跟數字一樣寬。
fn space_key_width(hdc: HDC, font: HFONT) -> i32 {
    measure(hdc, font, &[b'0' as u16])
}

fn numeric_prefix(prefix: &[u16]) -> bool {
    !prefix.is_empty() && prefix.iter().all(|&ch| (b'0' as u16..=b'9' as u16).contains(&ch))
}

fn prefix_width(hdc: HDC, t: &Theme, prefix: &[u16]) -> i32 {
    if prefix.is_empty() {
        return 0;
    }
    let font = if numeric_prefix(prefix) { t.number } else { t.font };
    2 * t.key_pad_x + match prefix.strip_prefix(&[SPACE_KEY]) {
        Some(rest) => space_key_width(hdc, t.number) + measure(hdc, t.number, rest),
        None => measure(hdc, font, prefix),
    }
}

/// 鍵標和候選共用 24px 列高與置中方式；深色、反白及高對比模式保留對比度。
unsafe fn draw_prefix(hdc: HDC, x: i32, top: i32, t: &Theme, selected: bool, prefix: &[u16]) {
    let color = t.colors.key_color(selected);
    let previous = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
    let numeric = numeric_prefix(prefix);
    let font = if numeric { t.number } else { t.font };
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let x = x + t.key_pad_x;
    let y = if numeric {
        top + (t.line_height - t.number_centers[0]).div_euclid(2)
    } else {
        top + (t.line_height - t.ink_centers[0]).div_euclid(2)
    };
    let Some(rest) = prefix.strip_prefix(&[SPACE_KEY]) else {
        let _ = TextOutW(hdc, x, y, prefix);
        SetTextColor(hdc, previous);
        SelectObject(hdc, old);
        return;
    };
    let mut metrics = TEXTMETRICW::default();
    let _ = GetTextMetricsW(hdc, &mut metrics);
    let width = space_key_width(hdc, t.number);
    let stroke = (width / 8).max(1);
    let (left, right, bottom) = (x + stroke, x + width - stroke, y + metrics.tmAscent + stroke);
    let top = bottom - (width / 2).max(stroke * 3);
    let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(color));
    for bar in [
        RECT { left, top, right: left + stroke, bottom },
        RECT { left, top: bottom - stroke, right, bottom },
        RECT { left: right - stroke, top, right, bottom },
    ] {
        FillRect(hdc, &bar, brush);
    }
    let _ = DeleteObject(HGDIOBJ(brush.0));
    let _ = TextOutW(hdc, x + width, y, rest);
    SetTextColor(hdc, previous);
    SelectObject(hdc, old);
}

/// Windows 收到的頁碼已從 1 起算。頁尾依序顯示頁碼、翻頁鍵與下一個分頁。
fn page_line(m: &UiMessage) -> Vec<u16> {
    let pages = m.pages.max(1);
    let mut line = format!("{}/{} 頁", m.page.clamp(1, pages), pages);
    let hint = if m.preview {
        if pages > 1 { "PgUp/PgDn 翻頁" } else { "" }
    } else if m.auto_listed {
        if pages > 1 { "空白鍵翻頁" } else { "" }
    } else if m.columns > 1 {
        "↑ ↓ 翻頁"
    } else {
        "← → 翻頁"
    };
    if !hint.is_empty() {
        line.push_str("　　");
        line.push_str(hint);
    }
    if let Some(next) = menu_heading(m).1 {
        line.push_str("　　Tab 切換");
        line.push_str(next);
    }
    line.encode_utf16().collect()
}

fn visible_note(c: &UiCandidate) -> Option<&str> {
    match c.note.as_str() {
        "" | "原始按鍵" => None,
        "近音" => Some("相近音"),
        note if note.starts_with("近音 ") => Some("相近音"),
        note => Some(note),
    }
}

/// 鍵標和候選分開繪製，彩色 Emoji 也沿用一般鍵標的字型及顏色。
fn grid_texts(i: usize, c: &UiCandidate) -> (Vec<u16>, Vec<u16>, Option<&str>) {
    let note = visible_note(c);
    (candidate_prefix(i, c).encode_utf16().collect(), c.text.encode_utf16().collect(), note)
}

/// 多排的鍵標欄寬：字母鍵標寬度不同，跟直排（vertical_lines）一樣取這一頁最寬的，上下排的候選才對齊（#458）。
fn grid_key_width(m: &UiMessage, t: &Theme, hdc: HDC) -> i32 {
    m.candidates
        .iter()
        .enumerate()
        .map(|(i, c)| prefix_width(hdc, t, &candidate_prefix(i, c).encode_utf16().collect::<Vec<_>>()))
        .max()
        .unwrap_or(0)
}

/// 附註靠右，空間不足時至少保留一個候選字的位置，附註尾端以省略號收尾。
fn note_width(hdc: HDC, t: &Theme, note: Option<&str>) -> i32 {
    note.map_or(0, |s| measure(hdc, t.face(true, s.is_ascii()), &s.encode_utf16().collect::<Vec<_>>()))
}

fn note_space(t: &Theme, width: i32, available: i32) -> i32 {
    if width == 0 || available <= t.note_min_label + t.note_gap {
        return 0;
    }
    (width + t.note_gap).min(available - t.note_min_label)
}

unsafe fn draw_note(hdc: HDC, t: &Theme, rect: &mut RECT, note: &str, width: i32, selected: bool) {
    let space = note_space(t, width, rect.right - rect.left);
    if space == 0 {
        return;
    }
    let mut area = *rect;
    rect.right -= space;
    area.left = rect.right + t.note_gap;
    let font = t.face(true, note.is_ascii());
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let color = if selected { t.colors.selected_text } else { t.colors.hint };
    let previous = SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
    let mut text: Vec<u16> = note.encode_utf16().collect();
    DrawTextW(hdc, &mut text, &mut area, DT_SINGLELINE | DT_RIGHT | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
    SetTextColor(hdc, previous);
    SelectObject(hdc, old);
}

/// 補全提示列開頭畫成鍵帽的按鍵名稱。以前用 ⇥，看不出是哪個鍵。
fn accept_key(m: &UiMessage) -> &'static str {
    if m.suggestion_right { "→" } else { "Tab" }
}

/// 鍵帽內的按鍵文字左右各留 4px。
fn keycap_width(t: &Theme, hdc: HDC, key: &str) -> i32 {
    measure(hdc, t.small, &key.encode_utf16().collect::<Vec<_>>()) + 2 * t.keycap_pad_x
}

/// 在一列裡垂直置中畫鍵帽：圓角外框加小字。
unsafe fn draw_keycap(hdc: HDC, x: i32, y: i32, row: i32, t: &Theme, key: &str) {
    let top = y + (row - t.small_row) / 2;
    let rect = RECT { left: x, top, right: x + keycap_width(t, hdc, key), bottom: top + t.small_row };
    t.keycap_border.draw(hdc, rect);
    let old_font = SelectObject(hdc, HGDIOBJ(t.small.0));
    SetTextColor(hdc, windows::Win32::Foundation::COLORREF(t.colors.key_color(false)));
    let text: Vec<u16> = key.encode_utf16().collect();
    let center = if key == "Tab" { t.tab_center } else { t.ink_centers[2] };
    let _ = TextOutW(hdc, x + t.keycap_pad_x, top + (t.small_row - center).div_euclid(2), &text);
    SelectObject(hdc, old_font);
}

/// 直排候選窗的一列是什麼：提示（一般字級、強調色）、讀音提示（一般字級、一般文字色，#162）、
/// 補全提示（前面畫 Tab 鍵帽，內容一般字級、一般文字色，#118）、小字（標題、頁碼）、候選。
#[derive(Debug, PartialEq)]
enum Row {
    Notice,
    Reading,
    Suggestion,
    Small,
    Footer,
    Candidate { highlighted: bool, index: usize, prefix: Vec<u16> },
}

impl Row {
    /// 列高；提示列與 common::header_height 用同一個值，命中測試才對得上。
    fn height(&self, t: &Theme) -> i32 {
        match self {
            Row::Notice | Row::Reading | Row::Suggestion => notice_row(t.small_row),
            Row::Small | Row::Footer => t.small_row,
            Row::Candidate { .. } => t.row,
        }
    }

    fn inset(&self, t: &Theme) -> i32 {
        match self {
            Row::Suggestion => t.suggestion_gap,
            _ => 0,
        }
    }
}

/// 一列列的內容。候選之前的列由 header_lines 決定（提示優先：有提示時不畫標題）。
fn lines(m: &UiMessage) -> Vec<(Vec<u16>, Row)> {
    let mut out = Vec::new();
    for heading in header_lines(m) {
        if !m.notice.is_empty() && heading == m.notice {
            out.push((heading.encode_utf16().collect(), Row::Notice));
        } else if !m.reading.is_empty() && heading == m.reading {
            out.push((heading.encode_utf16().collect(), Row::Reading));
        } else if heading == m.suggestion {
            out.push((heading.encode_utf16().collect(), Row::Suggestion));
        } else {
            out.push((heading.encode_utf16().collect(), Row::Small));
        }
    }
    for (i, c) in m.candidates.iter().enumerate() {
        out.push((
            c.text.encode_utf16().collect(),
            Row::Candidate {
                index: i,
                highlighted: i as i64 == m.highlight,
                prefix: candidate_prefix(i, c).encode_utf16().collect(),
            },
        ));
    }
    if !m.candidates.is_empty() {
        out.push((page_line(m), Row::Footer));
    }
    out
}

/// 用本頁最寬的鍵標決定候選起點；沒有鍵標的也對齊。補全提示接在 Tab 鍵帽之後。
fn vertical_lines(m: &UiMessage, t: &Theme, hdc: HDC) -> impl Iterator<Item = (Vec<u16>, Row, i32)> {
    let rows = lines(m);
    let column = grid_key_width(m, t, hdc);
    let keycap = suggestion_offset(m, t, hdc);
    let candidate_start = column + t.candidate_pad_x;
    rows.into_iter().map(move |(text, row)| {
        let offset = match row {
            Row::Suggestion => keycap,
            Row::Candidate { .. } => candidate_start,
            _ => 0,
        };
        (text, row, offset)
    })
}

// 折行時交由 GDI 用同一個字型量測與換行，避免跨段的斷行位置不同。
fn wrap_font(m: &UiMessage, t: &Theme, text: &[u16]) -> HFONT {
    if m.kind == "emoji" {
        t.emoji
    } else {
        t.face(false, text.iter().all(|&ch| latin(ch)))
    }
}

unsafe fn label_height(m: &UiMessage, t: &Theme, hdc: HDC, text: &[u16], width: i32) -> i32 {
    if m.kind != "emoji" && inline_text(hdc, t, false, text, None) <= width {
        return t.line_height;
    }
    text_height(hdc, wrap_font(m, t, text), text, width).max(t.line_height)
}

// 單欄 Emoji 仍用彩色格子；量測、繪製與滑鼠命中必須採同一份幾何。
fn uses_grid(m: &UiMessage) -> bool {
    m.columns > 1 || m.kind == "emoji"
}

/// 格子文字的折行方式；DT_EDITCONTROL 讓放不下的長詞（沒有空白的附註）在字元間折行，不被裁掉。
const GRID_TEXT: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_EDITCONTROL.0 | DT_NOPREFIX.0);

/// 格子裡文字折行後的高度（DT_CALCRECT）；量測、繪製與命中都用這個值。
unsafe fn text_height(hdc: HDC, font: HFONT, text: &[u16], width: i32) -> i32 {
    let old = SelectObject(hdc, HGDIOBJ(font.0));
    let mut text = text.to_vec();
    let mut rect = RECT {
        right: width.max(1),
        ..Default::default()
    };
    DrawTextW(hdc, &mut text, &mut rect, DT_CALCRECT | GRID_TEXT);
    SelectObject(hdc, old);
    rect.bottom - rect.top
}

/// 所有排列共用反白到內容的縮排。格狀只在相鄰反白框之間加欄距。
fn item_inset(t: &Theme) -> i32 {
    (t.window_pad - t.selection_margin).max(0)
}

// Windows 單列橫排使用每頁的選字鍵數，多排固定 4 或 5 欄，末頁也維持等寬。
fn horizontal(m: &UiMessage) -> bool {
    m.columns > 5 && m.kind != "emoji" && !m.candidates.is_empty() && m.candidates.len() <= m.columns
}

fn heading_inset(m: &UiMessage, t: &Theme, h: &str) -> i32 {
    if h == m.suggestion {
        t.suggestion_gap
    } else {
        0
    }
}

fn suggestion_offset(m: &UiMessage, t: &Theme, hdc: HDC) -> i32 {
    keycap_width(t, hdc, accept_key(m)) + t.suggestion_gap
}

// 均分剩餘空間。工作區太窄時先保留短詞寬度，較長的詞折行。
fn distribute(widths: &mut [i32], available: i32) {
    let mut spare = available - widths.iter().sum::<i32>();
    let mut remaining = widths.len() as i32;
    if spare < 0 {
        let mut order: Vec<_> = (0..widths.len()).collect();
        order.sort_unstable_by_key(|&i| widths[i]);
        let mut space = available;
        for i in order {
            widths[i] = widths[i].min((space / remaining).max(1));
            space -= widths[i];
            remaining -= 1;
        }
    } else {
        for width in widths {
            let extra = spare / remaining;
            *width += extra;
            spare -= extra;
            remaining -= 1;
        }
    }
}

struct Grid {
    width: i32,
    height: i32,
    cells: Vec<CandidateCell>,
    keys: Vec<i32>,
    notes: Vec<i32>,
}

/// 量測、繪製和點選共用格子座標。
fn grid_layout(m: &UiMessage, max_width: i32, t: &Theme, hdc: HDC) -> Grid {
    let single = horizontal(m);
    let columns = if single { m.candidates.len() } else { m.columns.clamp(1, 10) } as i32;
    let mut keys = Vec::with_capacity(m.candidates.len());
    let mut widths = Vec::with_capacity(m.candidates.len());
    let mut notes = Vec::with_capacity(m.candidates.len());
    let common_key = if single { 0 } else { grid_key_width(m, t, hdc) };
    let padding = 2 * (item_inset(t) + t.selection_pad_x);
    for (i, candidate) in m.candidates.iter().enumerate() {
        let (prefix, label, note) = grid_texts(i, candidate);
        let width = if m.kind == "emoji" {
            measure(hdc, t.emoji, &label)
        } else {
            inline_text(hdc, t, false, &label, None)
        };
        let key = if single { prefix_width(hdc, t, &prefix) } else { common_key };
        keys.push(key);
        let label_width = key + width + 2 * t.candidate_pad_x;
        let note = note_width(hdc, t, note);
        notes.push(note);
        let gap = if note > 0 { t.note_gap } else { 0 };
        let natural = label_width + gap + note + padding;
        // 多排單格限制在 160px，顏文字 240px。短詞維持原本的最小格寬。
        let cap = if m.kind == "kaomoji" { t.grid_limit * 3 / 2 } else { t.grid_limit };
        let cell = if single { natural } else { natural.clamp(t.line_height * 3, cap) };
        widths.push(cell);
    }
    let content = if single {
        widths.iter().sum::<i32>()
    } else {
        widths.iter().copied().max().unwrap_or(0) * columns
    };
    let headings = header_lines(m)
        .iter()
        .map(|h| {
            let offset = if *h == m.suggestion { suggestion_offset(m, t, hdc) } else { 0 };
            inline_text(hdc, t, !large_heading(m, h), &h.encode_utf16().collect::<Vec<_>>(), None)
                + 2 * (t.window_pad + heading_inset(m, t, h)) + offset
        })
        .max()
        .unwrap_or(0);
    let footer_width = if m.candidates.is_empty() { 0 } else { footer_width(hdc, t, &page_line(m)) };
    let gaps = 2 * t.selection_margin + (columns - 1) * t.column_gap;
    let minimum = if m.candidates.is_empty() { 0 } else { t.min_width };
    let width = (content + gaps).max(minimum)
        .max(headings)
        .max(footer_width)
        .min(max_width)
        .max(1);
    let inset = item_inset(t);
    let mut cells = candidate_cells(m, width + 2 * inset, t.window_pad, t.column_gap, t.row, t.small_row);
    if single {
        distribute(&mut widths, width - gaps);
    }
    let mut left = t.selection_margin;
    let mut row = t.row;
    for (i, cell) in cells.iter_mut().enumerate() {
        if single {
            cell.left = left;
            cell.width = widths[i];
            left += cell.width + t.column_gap;
        } else {
            cell.left -= inset;
        }
        let inner = cell.width - padding;
        let label: Vec<u16> = m.candidates[i].text.encode_utf16().collect();
        let available = inner - keys[i] - 2 * t.candidate_pad_x;
        let width = (available - note_space(t, notes[i], available)).max(1);
        unsafe {
            let text = label_height(m, t, hdc, &label, width);
            row = row.max(text + 2 * t.selection_pad_y);
        }
    }
    for (i, cell) in cells.iter_mut().enumerate() {
        cell.top += (i as i32 / columns) * (row - t.row);
        cell.height = row;
    }
    let rows = (m.candidates.len() as i32 + columns - 1) / columns;
    let footer_height = if m.candidates.is_empty() { 0 } else { t.footer_gap + t.small_row };
    let height = 2 * t.window_pad + row * rows + header_height(m, t.small_row) + footer_height;
    Grid { width, height, cells, keys, notes }
}

fn footer_width(hdc: HDC, t: &Theme, text: &[u16]) -> i32 {
    footer_text(hdc, t, text, None) + 2 * (t.window_pad + t.selection_pad_x + t.key_pad_x)
}

fn draw_footer(hdc: HDC, t: &Theme, text: &[u16], width: i32, y: i32) {
    let x = t.window_pad + t.selection_pad_x + t.key_pad_x;
    let at = Some((x, y, t.small_row));
    if footer_text(hdc, t, text, None) <= width - 2 * x {
        footer_text(hdc, t, text, at);
        return;
    }
    // 工作區太窄時，頁尾只顯示一行。
    let mut clipped = text.to_vec();
    while let Some(last) = clipped.last_mut() {
        *last = '…' as u16;
        if footer_text(hdc, t, &clipped, None) <= width - 2 * x {
            footer_text(hdc, t, &clipped, at);
            break;
        }
        clipped.pop();
    }
}

/// 所有排列共用反白、編號與文字內距。傳回候選字可繪製的區域。
unsafe fn begin_candidate(hdc: HDC, t: &Theme, mut rect: RECT, selected: bool, prefix: &[u16], offset: i32) -> RECT {
    if selected {
        // 先填滿底色，GDI 完成後由 frame 補上快取的反鋸齒圓角。
        FillRect(hdc, &rect, t.highlight);
    }
    let color = if selected { t.colors.selected_text } else { t.colors.text };
    SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
    rect.top += t.selection_pad_y;
    rect.bottom -= t.selection_pad_y;
    let padding = item_inset(t) + t.selection_pad_x;
    rect.left += padding;
    rect.right -= padding;
    if !prefix.is_empty() {
        draw_prefix(hdc, rect.left, rect.top, t, selected, prefix);
    }
    rect.left += offset;
    rect.right -= t.key_pad_x;
    rect
}

unsafe fn draw_grid(m: &UiMessage, hdc: HDC, width: i32, t: &Theme) -> Option<RECT> {
    let mut selection = None;
    let Grid { cells, keys, notes, .. } = grid_layout(m, width, t, hdc);
    let mut heading_y = t.window_pad;
    for heading in header_lines(m) {
        let notice = !m.notice.is_empty() && heading == m.notice;
        let small = !large_heading(m, heading);
        let color = if notice { t.colors.notice } else if small { t.colors.hint } else { t.colors.text };
        let height = heading_height(m, heading, t.small_row);
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
        let text: Vec<u16> = heading.encode_utf16().collect();
        let mut x = t.window_pad + heading_inset(m, t, heading);
        if heading == m.suggestion {
            draw_keycap(hdc, x, heading_y, height, t, accept_key(m));
            x += suggestion_offset(m, t, hdc);
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
        }
        inline_text(hdc, t, small, &text, Some((x, heading_y, height)));
        heading_y += height;
    }
    for (i, cell) in cells.iter().enumerate() {
        let selected = i as i64 == m.highlight;
        let bounds = RECT {
            left: cell.left,
            top: cell.top,
            right: cell.left + cell.width,
            bottom: cell.top + cell.height,
        };
        if selected {
            selection = Some(bounds);
        }
        let foreground = if selected {
            t.colors.selected_text
        } else {
            t.colors.text
        };
        let background = if selected {
            t.colors.selection
        } else {
            t.colors.background
        };
        let (prefix, mut text, note) = grid_texts(i, &m.candidates[i]);
        let mut rect = begin_candidate(hdc, t, bounds, selected, &prefix, keys[i] + t.candidate_pad_x);
        if let Some(note) = note {
            draw_note(hdc, t, &mut rect, note, notes[i], selected);
        }
        let available = (rect.right - rect.left).max(1);
        if m.kind == "emoji"
            && t.color_emoji.as_ref().is_some_and(|renderer| {
                renderer.draw(hdc, rect, &text, foreground, background).is_ok()
            })
        {
            continue;
        }

        if m.kind != "emoji" && inline_text(hdc, t, false, &text, None) <= available {
            inline_text(hdc, t, false, &text, Some((rect.left, rect.top, rect.bottom - rect.top)));
        } else {
            let mut label_rect = rect;
            let old = SelectObject(hdc, HGDIOBJ(wrap_font(m, t, &text).0));
            let flags = if m.kind == "emoji" { GRID_TEXT | DT_CENTER } else { GRID_TEXT };
            DrawTextW(hdc, &mut text, &mut label_rect, flags);
            SelectObject(hdc, old);
        }

    }
    let bottom = cells.last().map(|cell| cell.top + cell.height).unwrap_or(heading_y);
    if !m.candidates.is_empty() {
        SetTextColor(hdc, windows::Win32::Foundation::COLORREF(t.colors.key_color(false)));
        draw_footer(hdc, t, &page_line(m), width, bottom + t.footer_gap);
    }
    selection
}


/// 宿主行程內的候選窗：宿主的文字框可能是嵌在別的行程視窗裡的子視窗（檔案總管的搜尋框是 FESearchHost
/// 沙箱的 CoreWindow，嵌在 explorer.exe 的視窗裡，#105），前景視窗屬於外層行程。候選窗的 owner
/// 由系統換成該子視窗的頂層視窗；它就是前景視窗時照常顯示。0c-ui 的候選窗沒有 owner，只比對行程。
fn owned_by_foreground(hwnd: HWND, foreground: HWND) -> bool {
    if foreground.is_invalid() {
        return false;
    }
    unsafe { GetWindow(hwnd, GW_OWNER) }
        .ok()
        .filter(|owner| !owner.is_invalid())
        .is_some_and(|owner| unsafe { GetAncestor(owner, GA_ROOT) } == foreground)
}

/// 送出訊息的宿主是不是使用者眼前的程式：前景視窗屬於它，或前景執行緒的鍵盤焦點在它的視窗。
/// 焦點這一條給 WebView2（新版 Teams、Outlook 等）：最上層視窗屬於宿主程式（ms-teams.exe），
/// 有焦點的子視窗與 TSF 屬於 msedgewebview2.exe。跨行程的父子視窗共用輸入狀態，前景執行緒的
/// 焦點視窗就是 WebView2 的視窗；只比前景視窗的行程，候選窗永遠不會出現、也點不了（#144）。
fn in_front(owner: u32, foreground_pid: u32, focus_pid: impl FnOnce() -> Option<u32>) -> bool {
    foreground_pid == owner || focus_pid() == Some(owner)
}

/// 前景執行緒的鍵盤焦點視窗所屬的行程。
fn focus_pid(foreground_thread: u32) -> Option<u32> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(foreground_thread, &mut info) }.ok()?;
    if info.hwndFocus.is_invalid() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(info.hwndFocus, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// `foreground` 視窗（GetForegroundWindow）是不是 `pid` 行程在用的：見 in_front。
/// TSF DLL 核對滑鼠選字時也用它。
pub fn foreground_belongs_to(pid: u32, foreground: HWND) -> bool {
    if foreground.is_invalid() {
        return false;
    }
    let mut foreground_pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(foreground, Some(&mut foreground_pid)) };
    in_front(pid, foreground_pid, || focus_pid(thread))
}

/// 候選窗要不要讓開前景的全螢幕程式。QUNS_RUNNING_D3D_FULL_SCREEN 是 D3D 獨佔全螢幕，一律讓開（#159）。
/// QUNS_BUSY 是「有全螢幕程式」：無邊框遊戲、Edge F11、影片都是它，由 DWM 合成、疊上候選窗沒事，照常顯示；
/// 但 DXGI 全螢幕的遊戲（SetFullscreenState）在系統沒回報獨佔時也可能是 BUSY（全螢幕最佳化，#210 的疑點），
/// 這時看前景視窗本身：DXGI 進全螢幕會把視窗設成 TOPMOST 並蓋滿螢幕，離開全螢幕就拿掉（.14 量到獨佔時
/// ex=0x8、被踢出後變 0）；無邊框遊戲、Edge F11、一般最大化視窗都不是 TOPMOST。簡報模式與其他狀態照常顯示。
fn yields_to(state: QUERY_USER_NOTIFICATION_STATE, dxgi_fullscreen: impl FnOnce() -> bool) -> bool {
    state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_BUSY && dxgi_fullscreen()
}

/// 視窗是 TOPMOST 而且蓋滿它所在的螢幕（DXGI 全螢幕的樣子）。
fn topmost_covering(ex_style: u32, window: RECT, monitor: RECT) -> bool {
    ex_style & WS_EX_TOPMOST.0 != 0
        && window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

fn dxgi_fullscreen(foreground: HWND) -> bool {
    if foreground.is_invalid() {
        return false;
    }
    unsafe {
        let ex = GetWindowLongW(foreground, GWL_EXSTYLE) as u32;
        let mut window = RECT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetWindowRect(foreground, &mut window).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
            && topmost_covering(ex, window, info.rcMonitor)
    }
}

/// 前景程式在全螢幕、候選窗要讓開（SHQueryUserNotificationState；系統不通知變化，每次顯示前查，約 0.1–0.3 ms）。
/// 查不到時當作不是。
fn exclusive_fullscreen(foreground: HWND) -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| yields_to(state, || dxgi_fullscreen(foreground)))
}

/// 候選窗的寬高：直排逐列量，多排（含單欄 Emoji）照格子量；max_width 是工作區寬，多排的格子在裡面折行。
fn window_size(m: &UiMessage, t: &Theme, hdc: HDC, max_width: i32) -> (i32, i32) {
    // Emoji 的單欄退回也使用同一個彩色字型路徑。
    if uses_grid(m) {
        let grid = grid_layout(m, max_width, t, hdc);
        return (grid.width, grid.height);
    }
    let mut width = 0;
    let mut height = t.window_pad;
    for (text, row, offset) in vertical_lines(m, t, hdc) {
        if row == Row::Footer {
            height += t.footer_gap;
            width = width.max(footer_width(hdc, t, &text) - 2 * t.window_pad);
        } else {
            let extra = if let Row::Candidate { index, .. } = row {
                let note = note_width(hdc, t, visible_note(&m.candidates[index]));
                let gap = if note > 0 { t.note_gap } else { 0 };
                2 * t.selection_pad_x + t.candidate_pad_x + t.key_pad_x + gap + note
            } else {
                2 * row.inset(t)
            };
            width = width.max(offset + inline_text(hdc, t, row == Row::Small, &text, None) + extra);
        }
        height += row.height(t);
    }
    let minimum = if m.candidates.is_empty() { 0 } else { t.min_width };
    ((width + 2 * t.window_pad).max(minimum).min(max_width), height + t.window_pad)
}

/// 候選窗可以用的字級（#396）：從要求的字級每次小 2，最小到標準；要求的字級不大於標準時只有它自己。
fn ladder(requested: u32) -> Vec<u32> {
    let mut sizes = vec![requested];
    let mut size = requested;
    while size > STANDARD_FONT_SIZE {
        size = (size - 2).max(STANDARD_FONT_SIZE);
        sizes.push(size);
    }
    sizes
}

/// 一頁超過這個數只有四排以上的多排（#474）。它在小螢幕、高縮放比例時可能連標準字級都比工作區高，
/// 再往下縮到 TALL_GRID_FONT_SIZE，不讓最後一排和頁尾被裁掉。
const SHORT_PAGE: usize = 10;
const TALL_GRID_FONT_SIZE: u32 = 12;

/// 照比例估寬高時多給的餘裕（百分比）：文字寬度、字型高度逐字四捨五入，實際寬高跟等比估計會差一點；
/// 估計只用來決定先量哪一級、哪一級不必量，差一點時寧可多量一次，不要漏掉放得下的字級。
const ESTIMATE_SLACK_PERCENT: i64 = 3;

/// 在字級表（由大到小）裡找放得進 work 的最大字級，回傳它的位置與量到的寬高；最小的一級放不下也用它。
/// measure 量某個字級的候選窗（多排是不折行的自然寬度）。從 start（上一次縮到的那一級）開始量：
/// 字型、列高與留白都照字級等比放大，候選窗的寬高也大約照比例變，所以照量到的寬高估其他字級，
/// 放得下就往大的估、放不下就往小的估，直接量估出來放得下的最大一級；估不下的字級不量。
/// 量過放得下與放不下的字級夾出範圍，結果跟從最大一級一級一級往下量相同，通常量一兩次就好。
fn search(sizes: &[u32], start: usize, work: (i32, i32), mut measure: impl FnMut(u32) -> (i32, i32)) -> (usize, (i32, i32)) {
    let fits = |e: (i32, i32)| e.0 <= work.0 && e.1 <= work.1;
    let roughly_fits = |e: (i32, i32), from: u32, to: u32| {
        let scaled = |v: i32| v as i64 * to as i64 * 100 / from.max(1) as i64;
        scaled(e.0) <= work.0 as i64 * (100 + ESTIMATE_SLACK_PERCENT) && scaled(e.1) <= work.1 as i64 * (100 + ESTIMATE_SLACK_PERCENT)
    };
    let last = sizes.len() - 1;
    let mut good: Option<(usize, (i32, i32))> = None; // 量過放得下的最大字級
    let mut bad: Option<usize> = None; // 量過放不下的最小字級
    let mut i = start.min(last);
    loop {
        let extent = measure(sizes[i]);
        if fits(extent) {
            good = Some((i, extent));
            let lower = bad.map_or(0, |b| b + 1);
            match (lower..i).find(|&j| roughly_fits(extent, sizes[i], sizes[j])) {
                Some(j) => i = j,
                None => return (i, extent),
            }
        } else {
            bad = Some(i);
            let upper = good.map_or(last, |(g, _)| g - 1);
            if i >= upper {
                return good.unwrap_or((i, extent));
            }
            i = (i + 1..=upper).find(|&j| roughly_fits(extent, sizes[i], sizes[j])).unwrap_or(upper);
        }
    }
}

/// #396：候選字大小。放大後整個候選窗比工作區還大（小螢幕、高縮放比例、特大字級的直排加上提示）時一次縮小
/// 2 像素重新量，最小到標準，不讓最後幾個候選或頁碼被裁掉。回傳實際用的字級與候選窗寬高。
/// 多排的寬度在 window_size 裡限制在工作區內、放不下就在格子裡折行（標準字級照舊）；放大的字級要先縮小，
/// 不能把「7. ㄏㄠˇ」這種候選折成兩行、整排跟著變高，所以多排用不限寬度量出的寬度判斷放不放得下。
/// 四排以上比工作區高時再縮到標準以下（SHORT_PAGE）。
/// start 是上一次縮到的字級（FitMemo），從那裡開始量；結果跟從要求的字級一級一級縮下來相同。
fn fit(m: &UiMessage, dpi: u32, hdc: HDC, work: (i32, i32), start: Option<u32>) -> (u32, i32, i32) {
    let sizes = ladder(font_size(m));
    let from = start.and_then(|s| sizes.iter().position(|&size| size == s)).unwrap_or(0);
    let (at, natural) = search(&sizes, from, work, |size| window_size(m, &theme(dpi, size), hdc, i32::MAX));
    let size = sizes[at];
    // 縮到最小還是比工作區寬（標準字級的橫排在窄螢幕上）：多排照舊限制在工作區寬、在格子裡折行。
    // 放得下時不限寬度量出的就是實際的寬高（工作區寬的上限沒有作用），不必再量。
    let (mut size, mut width, mut height) = (size, natural.0, natural.1);
    if width > work.0 && uses_grid(m) {
        (width, height) = window_size(m, &theme(dpi, size), hdc, work.0);
    }
    while m.candidates.len() > SHORT_PAGE && height > work.1 && size > TALL_GRID_FONT_SIZE {
        size -= 2;
        (width, height) = window_size(m, &theme(dpi, size), hdc, work.0);
    }
    (size, width, height)
}

/// present 的量測：上一次的 memo 跟這次的要求字級、DPI、工作區都相同時，從上一次縮到的字級開始找（fit）。
/// 回傳實際的字級、候選窗寬高與這次的 memo。
fn layout(m: &UiMessage, dpi: u32, hdc: HDC, work: (i32, i32), memo: Option<FitMemo>) -> (u32, i32, i32, FitMemo) {
    let requested = font_size(m);
    let start = memo.filter(|f| (f.requested, f.dpi, f.work) == (requested, dpi, work)).map(|f| f.size);
    let (size, width, height) = fit(m, dpi, hdc, work, start);
    (size, width, height, FitMemo { requested, dpi, work, size })
}

/// 依呈現訊息顯示、移動或隱藏候選窗。
pub fn present(hwnd: HWND, m: UiMessage) {
    unsafe {
        if !m.show || !has_content(&m) {
            let other = with_state(hwnd, |s| {
                let mut state = s.borrow_mut();
                if state.message.as_ref().map(|current| current.owner != m.owner).unwrap_or(false) {
                    return true;
                }
                state.message = None;
                false
            });
            if other != Some(true) {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            return;
        }
        let foreground = GetForegroundWindow();
        if !foreground_belongs_to(m.owner, foreground) && !owned_by_foreground(hwnd, foreground) {
            return;
        }
        // 送出者是獨佔全螢幕的遊戲（D3D exclusive）：疊上任何最上層視窗都會讓它失去前景與全螢幕、
        // 跳回桌面（#159），Present 回 DXGI_ERROR_INVALID_CALL，有的遊戲會直接結束（#210 疑點）。寧可看不到候選
        // （照常組字、可用數字鍵選字），不出視窗；無邊框視窗由 DWM 合成，照常顯示（見 yields_to）。
        if exclusive_fullscreen(foreground) {
            let _ = KillTimer(Some(hwnd), NOTICE_TIMER);
            with_state(hwnd, |s| s.borrow_mut().message = None);
            let _ = ShowWindow(hwnd, SW_HIDE);
            return;
        }
        let dpi = GetDpiForWindow(hwnd);
        // 位置：游標下方；放不下就放上方；不超出該螢幕的工作區。
        let monitor = MonitorFromPoint(POINT { x: m.x, y: m.y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        if info.rcWork.right <= info.rcWork.left || info.rcWork.bottom <= info.rcWork.top {
            return;
        }
        let work = (info.rcWork.right - info.rcWork.left, info.rcWork.bottom - info.rcWork.top);
        let memo = with_state(hwnd, |s| s.borrow().memo).flatten();
        let hdc = GetDC(Some(hwnd));
        let margin = frame::margin(dpi);
        let available = ((work.0 - 2 * margin).max(1), (work.1 - 2 * margin).max(1));
        let (size, width, height, memo) = layout(&m, dpi, hdc, available, memo);
        ReleaseDC(Some(hwnd), hdc);
        let bounds = placement::place(
            m.x.saturating_sub(margin), m.y, m.h, width + 2 * margin, height + 2 * margin, info.rcWork,
        );
        // 提示幾秒後自動收起（WM_TIMER）；每次新的提示重新計時，沒有提示或標示中的說明就不計時。
        if notice_expires(&m) {
            SetTimer(Some(hwnd), NOTICE_TIMER, NOTICE_MS, None);
        } else {
            let _ = KillTimer(Some(hwnd), NOTICE_TIMER);
        }
        // 訊息照原樣存（要求的字級不變），實際畫的字級另外存，繪製與滑鼠命中用它。
        with_state(hwnd, |s| {
            let mut view = s.borrow_mut();
            view.message = Some(m);
            view.size = size;
            view.memo = Some(memo);
        });
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}


fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let _ = BeginPaint(hwnd, &mut ps);
        draw(hwnd, None);
        let _ = EndPaint(hwnd, &ps);
    }
}

/// WM_PAINT 與 WM_PRINTCLIENT 共用繪製，截圖不必讀取整個桌面。
unsafe fn draw(hwnd: HWND, print: Option<HDC>) {
    let dpi = GetDpiForWindow(hwnd);
    let shown = shown(hwnd);
    let t = theme(dpi, shown.as_ref().map_or(STANDARD_FONT_SIZE, |(_, size)| *size));
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    frame::render(hwnd, print, rc, dpi, t.frame_radius, t.colors, &t.selection_corners, |hdc, body| {
        paint_message(hdc, body, shown.as_ref().map(|(m, _)| m), &t)
    });
}

unsafe fn paint_message(hdc: HDC, rc: RECT, message: Option<&UiMessage>, t: &Theme) -> Option<RECT> {
    let mut selection = None;
    FillRect(hdc, &rc, t.bg);
    SetBkMode(hdc, TRANSPARENT);
    if let Some(m) = message {
        if uses_grid(m) {
            return draw_grid(m, hdc, rc.right - rc.left, t);
        }
        let mut y = t.window_pad;
        for (text, kind, offset) in vertical_lines(m, t, hdc) {
            if kind == Row::Footer {
                y += t.footer_gap;
            }
            let row = kind.height(t);
            if let Row::Candidate { highlighted, index, ref prefix } = kind {
                let bounds = RECT {
                    left: rc.left + t.selection_margin,
                    top: y,
                    right: rc.right - t.selection_margin,
                    bottom: y + row,
                };
                if highlighted {
                    selection = Some(bounds);
                }
                let mut label = begin_candidate(hdc, t, bounds, highlighted, prefix, offset);
                if let Some(note) = visible_note(&m.candidates[index]) {
                    draw_note(hdc, t, &mut label, note, note_width(hdc, t, Some(note)), highlighted);
                }
                if inline_text(hdc, t, false, &text, None) <= label.right - label.left {
                    inline_text(hdc, t, false, &text, Some((label.left, label.top, t.line_height)));
                } else {
                    let mut clipped = text;
                    let old = SelectObject(hdc, HGDIOBJ(wrap_font(m, t, &clipped).0));
                    DrawTextW(hdc, &mut clipped, &mut label, DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER | DT_NOPREFIX);
                    SelectObject(hdc, old);
                }
                y += row;
                continue;
            }
            let color = if kind == Row::Notice {
                t.colors.notice
            } else if kind == Row::Footer {
                t.colors.key_color(false)
            } else if kind == Row::Small {
                t.colors.hint
            } else {
                t.colors.text
            };
            let x = rc.left + t.window_pad + kind.inset(t);
            if kind == Row::Suggestion {
                draw_keycap(hdc, x, y, row, t, accept_key(m));
            }
            SetTextColor(hdc, windows::Win32::Foundation::COLORREF(color));
            if kind == Row::Footer {
                draw_footer(hdc, t, &text, rc.right - rc.left, y);
            } else {
                inline_text(hdc, t, kind == Row::Small, &text, Some((x + offset, y, row)));
            }
            y += row;
        }
    }
    selection
}

/// 候選窗的視窗訊息；不是候選窗負責的訊息回傳 None，由呼叫端交給 DefWindowProc。
pub fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    unsafe {
        match msg {
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                release_theme();
                let _ = InvalidateRect(Some(hwnd), None, true);
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                // SetWindowPos 可同步觸發此訊息；排程重新量測，避免遞迴。
                release_theme();
                let _ = PostMessageW(Some(hwnd), WM_ZUIN_REFLOW, WPARAM(0), LPARAM(0));
                Some(LRESULT(0))
            }
            WM_ZUIN_REFLOW => {
                // 此時才取最新畫面，避免 DPI 事件把較舊的候選重新蓋回來。
                if let Some(m) = current(hwnd) {
                    present(hwnd, m);
                }
                Some(LRESULT(0))
            }
            WM_TIMER if wparam.0 == NOTICE_TIMER => {
                let _ = KillTimer(Some(hwnd), NOTICE_TIMER);
                if let Some(m) = current(hwnd).filter(notice_expires) {
                    present(hwnd, without_notice(m));
                }
                Some(LRESULT(0))
            }
            WM_PRINTCLIENT => {
                draw(hwnd, Some(HDC(wparam.0 as *mut c_void)));
                Some(LRESULT(0))
            }
            WM_PAINT => {
                paint(hwnd);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                if let Some((m, size)) = shown(hwnd) {
                    click(hwnd, &m, size, lparam);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_NCDESTROY => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                if !ptr.is_null() {
                    drop(Box::from_raw(ptr));
                }
                // 每個執行緒只有一個候選窗：視窗沒了就趁執行緒與 DXGI 都還正常時釋放 D2D 物件（#371）。
                // 同一執行緒還有別的候選窗時，它下一次繪製會重建。
                release_theme();
                None
            }
            _ => None,
        }
    }
}

/// 提示到時收起：拿掉提示後只剩候選或補全提示就照常重畫，什麼都沒有就隱藏（present 處理）。
fn without_notice(mut m: UiMessage) -> UiMessage {
    m.notice.clear();
    if !has_content(&m) {
        m.show = false;
    }
    m
}

/// size 是實際畫的字級（View.size），命中範圍跟繪製用同一份。
unsafe fn click(hwnd: HWND, m: &UiMessage, size: u32, lparam: LPARAM) {
    let dpi = GetDpiForWindow(hwnd);
    let t = theme(dpi, size);
    let margin = frame::margin(dpi);
    let y = ((lparam.0 >> 16) as u16) as i16 as i32 - margin;
    let target = HWND(m.target as usize as *mut c_void);
    let mut target_pid = 0;
    GetWindowThreadProcessId(target, Some(&mut target_pid));
    // 前景要是送出者在用的視窗（WebView2 的焦點在另一個行程的子視窗，#144）。
    if !(m.show && m.target != 0 && target_pid == m.owner && foreground_belongs_to(m.owner, GetForegroundWindow())) {
        return;
    }
    let x = (lparam.0 as u16) as i16 as i32 - margin;
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let width = rc.right - rc.left - 2 * margin;
    let height = rc.bottom - rc.top - 2 * margin;
    if x < 0 || y < 0 || x >= width || y >= height {
        return;
    }
    let selected = if uses_grid(m) {
        let hdc = GetDC(Some(hwnd));
        let grid = grid_layout(m, width, &t, hdc);
        ReleaseDC(Some(hwnd), hdc);
        grid.cells
            .iter()
            .find(|cell| cell.contains(x, y))
            .map(|cell| cell.id)
    } else {
        hit_candidate(m, y, t.window_pad, t.row, t.small_row)
    };
    if let Some(id) = selected {
        let _ = PostMessageW(
            Some(target),
            WM_SELECT_CANDIDATE,
            WPARAM(m.revision as usize),
            LPARAM(id as isize),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview2_host_counts_as_foreground_through_its_focus_window() {
        // 新版 Teams：前景視窗屬於 ms-teams.exe（100），焦點與 TSF 在 msedgewebview2.exe（200）。
        assert!(in_front(200, 100, || Some(200)));
        // 一般程式：前景視窗就是送出者，不必再查焦點。
        assert!(in_front(100, 100, || unreachable!()));
        // 背景程式晚到的訊息：前景與焦點都不是它，不顯示。
        assert!(!in_front(300, 100, || Some(100)));
        assert!(!in_front(300, 100, || None));
        assert!(!foreground_belongs_to(std::process::id(), HWND::default()));
    }

    #[test]
    fn only_exclusive_fullscreen_hides_the_window() {
        use windows::Win32::UI::Shell::{
            QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME,
        };
        // #159：獨佔全螢幕的遊戲被疊上視窗就跳回桌面，不看視窗樣式。
        assert!(yields_to(QUNS_RUNNING_D3D_FULL_SCREEN, || unreachable!()));
        // 無邊框（BUSY）照常顯示；BUSY 時只有前景視窗是 DXGI 全螢幕的樣子才讓開（#210）。
        assert!(!yields_to(QUNS_BUSY, || false));
        assert!(yields_to(QUNS_BUSY, || true));
        // 簡報與一般桌面照常顯示，也不必查前景視窗。
        for state in [
            QUNS_NOT_PRESENT,
            QUNS_PRESENTATION_MODE,
            QUNS_ACCEPTS_NOTIFICATIONS,
            QUNS_QUIET_TIME,
            QUNS_APP,
        ] {
            assert!(!yields_to(state, || unreachable!()), "{state:?}");
        }
    }

    #[test]
    fn dxgi_fullscreen_is_a_topmost_window_covering_its_monitor() {
        let monitor = RECT { left: 0, top: 0, right: 1024, bottom: 768 };
        let topmost = WS_EX_TOPMOST.0;
        // .14 量到的值：DXGI 獨佔時遊戲視窗 ex=0x8、蓋滿螢幕。
        assert!(topmost_covering(topmost, monitor, monitor));
        // 無邊框遊戲、Edge F11（ex=0x00200000）：蓋滿但不是 TOPMOST。
        assert!(!topmost_covering(0x0020_0000, monitor, monitor));
        // 一般 TOPMOST 小視窗（工具列、置頂的便利貼）沒蓋滿螢幕。
        assert!(!topmost_covering(topmost, RECT { left: 100, top: 100, right: 500, bottom: 400 }, monitor));
        // 第二個螢幕上的全螢幕視窗對照它自己的螢幕。
        let second = RECT { left: 1024, top: 0, right: 2944, bottom: 1080 };
        assert!(topmost_covering(topmost, second, second));
        assert!(!topmost_covering(topmost, monitor, second));
    }

    #[test]
    fn vertical_candidates_start_at_first_row() {
        let m = UiMessage {
            title: "修改「機場」 · Tab 切換詞長".into(),
            candidates: vec![UiCandidate {
                id: 42,
                text: "機場".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let rows = lines(&m);
        assert_eq!(rows.len(), 2);
        assert_eq!(String::from_utf16(&rows[0].0).unwrap(), "機場");
        assert_eq!(rows[0].1, Row::Candidate { highlighted: true, index: 0, prefix: "1".encode_utf16().collect() });
    }

    #[test]
    fn auto_listed_candidates_turn_pages_with_space_and_may_have_no_highlight() {
        let item = |id, text: &str| UiCandidate { id, text: text.into(), ..Default::default() };
        let mut m = UiMessage {
            candidates: vec![item(1, "照"), item(2, "景")],
            highlight: 1,
            page: 1,
            pages: 3,
            auto_listed: true,
            ..Default::default()
        };
        let selected = |m: &UiMessage| {
            lines(m).iter().filter(|(_, row)| matches!(row, Row::Candidate { highlighted: true, .. })).count()
        };
        assert_eq!(selected(&m), 1);
        assert_eq!(String::from_utf16(&lines(&m).last().unwrap().0).unwrap(), "1/3 頁　　空白鍵翻頁");
        let single = UiMessage { pages: 1, ..m.clone() };
        assert_eq!(String::from_utf16(&page_line(&single)).unwrap(), "1/1 頁");
        m.highlight = -1; // 組字區的字不在這一頁
        assert_eq!(selected(&m), 0);
        m.auto_listed = false;
        assert_eq!(String::from_utf16(&lines(&m).last().unwrap().0).unwrap(), "1/3 頁　　← → 翻頁");
    }

    #[test]
    fn preview_candidates_do_not_offer_arrow_navigation() {
        let mut m = UiMessage { preview: true, page: 1, pages: 3, ..Default::default() };
        assert_eq!(String::from_utf16(&page_line(&m)).unwrap(), "1/3 頁　　PgUp/PgDn 翻頁");
        m.pages = 1;
        assert_eq!(String::from_utf16(&page_line(&m)).unwrap(), "1/1 頁");
    }

    #[test]
    fn revising_candidates_hide_j_and_k() {
        let text = |m: &UiMessage| lines(m).last().map(|(line, _)| String::from_utf16(line).unwrap());
        let mut m = UiMessage {
            candidates: vec![UiCandidate { id: 1, text: "是".into(), ..Default::default() }],
            step_keys: true,
            page: 1,
            pages: 3,
            ..Default::default()
        };
        assert_eq!(text(&m).unwrap(), "1/3 頁　　← → 翻頁");
        m.pages = 1;
        assert_eq!(text(&m).unwrap(), "1/1 頁");
    }

    #[test]
    fn notice_is_the_first_row_and_expires_on_its_own() {
        let m = UiMessage {
            show: true,
            notice: "已從詞庫刪除：世傑（可在設定程式復原）".into(),
            suggestion: "補全".into(),
            title: "修改「世傑」 · Tab 切換詞長".into(),
            candidates: vec![UiCandidate {
                id: 1,
                text: "世界".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        // 提示優先：提示一列（一般字級），標題這次不畫，補全提示照常。
        let rows = lines(&m);
        assert_eq!(rows.len(), 4);
        assert_eq!(String::from_utf16(&rows[0].0).unwrap(), m.notice);
        assert_eq!(rows[0].1, Row::Notice);
        assert_eq!(String::from_utf16(&rows[1].0).unwrap(), "補全");
        assert_eq!(rows[1].1, Row::Suggestion, "補全提示跟候選同字級（#118）");
        assert_eq!(accept_key(&m), "Tab");
        assert_eq!(accept_key(&UiMessage { suggestion_right: true, ..m.clone() }), "→");
        assert_eq!(rows[2].1, Row::Candidate { highlighted: true, index: 0, prefix: "1".encode_utf16().collect() });
        // 收起提示後補全提示直接接候選。
        let rows = lines(&without_notice(m.clone()));
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[1].1, Row::Candidate { .. }));
        // 到時收起：還有候選就照常顯示，只有提示就隱藏。
        let after = without_notice(m.clone());
        assert!(after.show && after.notice.is_empty() && after.candidates.len() == 1);
        let alone = without_notice(UiMessage {
            show: true,
            notice: "已加入詞庫：世傑".into(),
            ..Default::default()
        });
        assert!(!alone.show);
    }

    #[test]
    fn reading_hint_is_a_single_regular_row() {
        // #162：中英混打打 20 時只有一列讀音 ㄉㄢ（一般字級、一般文字色），不是補全那種小字。
        let m = UiMessage {
            show: true,
            reading: "ㄉㄢ".into(),
            ..Default::default()
        };
        let rows = lines(&m);
        assert_eq!(rows.len(), 1);
        assert_eq!(String::from_utf16(&rows[0].0).unwrap(), "ㄉㄢ");
        assert_eq!(rows[0].1, Row::Reading);
        assert!(without_notice(m).show, "提示收起不影響讀音提示");
    }

    #[test]
    fn near_reading_note_is_separate_from_the_candidate() {
        let plain = UiCandidate {
            id: 0,
            text: "吃".into(),
            ..Default::default()
        };
        let near = UiCandidate {
            id: 1,
            text: "痴".into(),
            note: "近音 ㄔ".into(),
            ..Default::default()
        };
        assert_eq!(visible_note(&plain), None);
        // 舊 DLL 沒送鍵標時第 10 項畫 0（按 0 選），不是「10」（#112）。
        assert_eq!(candidate_prefix(9, &near), "0");
        assert_eq!(visible_note(&near), Some("相近音"));
    }

    #[test]
    fn grid_note_is_separate_from_the_candidate() {
        let near = UiCandidate { id: 3, text: "拼".into(), note: "近音 ㄆㄧㄣˊ".into(), ..Default::default() };
        let (prefix, label, note) = grid_texts(2, &near);
        assert_eq!(String::from_utf16(&prefix).unwrap(), "3", "鍵標另佔一欄（#458）");
        assert_eq!(String::from_utf16(&label).unwrap(), "拼", "格子第一行只有候選，不含附註");
        assert_eq!(note, Some("相近音"));
        let plain = UiCandidate { id: 0, text: "品".into(), ..Default::default() };
        assert_eq!(grid_texts(0, &plain).2, None);
    }

    #[test]
    fn candidate_prefix_uses_the_engine_key() {
        let keyed = UiCandidate { id: 4, text: "式".into(), key: Some("q".into()), ..Default::default() };
        assert_eq!(candidate_prefix(4, &keyed), "q");
        let semicolon = UiCandidate { id: 9, text: "示".into(), key: Some(";".into()), ..Default::default() };
        assert_eq!(candidate_prefix(9, &semicolon), ";");
        let completion = UiCandidate { id: 0, text: "hello".into(), key: Some(String::new()), ..Default::default() };
        assert_eq!(candidate_prefix(0, &completion), "", "英文補字、大易按空白之前不畫鍵標，也不補位置數字");
        let space = UiCandidate { id: 0, text: "日".into(), key: Some("␣".into()), ..Default::default() };
        assert_eq!(candidate_prefix(0, &space).encode_utf16().next(), Some(SPACE_KEY));
    }

    #[test]
    fn vertical_candidate_width_is_independent_of_key_order() {
        // #421：最長的詞排在窄鍵 l 或寬鍵 w 都要保留一樣寬的鍵標欄。
        let message = |long: &str, short: &str| UiMessage {
            candidates: vec![
                UiCandidate { key: Some(long.into()), text: "候選字顯示位置".into(), ..Default::default() },
                UiCandidate { key: Some(short.into()), text: "選".into(), ..Default::default() },
                UiCandidate { key: Some(String::new()), text: "字".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let narrow = message("l", "w");
        let wide = message("w", "l");
        unsafe {
            let hdc = GetDC(None);
            for (dpi, size) in [(96, 18), (120, 24), (144, 32)] {
                let t = theme(dpi, size);
                let column = prefix_width(hdc, &t, &"w".encode_utf16().collect::<Vec<_>>());
                let offsets = |m: &UiMessage| vertical_lines(m, &t, hdc).filter(|(_, row, _)| matches!(row, Row::Candidate { .. })).map(|(_, _, x)| x).collect::<Vec<_>>();
                assert_eq!(offsets(&narrow), [column + t.candidate_pad_x; 3], "同一頁有鍵標時，沒有鍵標的也對齊");
                assert_eq!(offsets(&message("", "")), [t.candidate_pad_x; 3], "沒有鍵標時只保留候選字內距");
                assert_eq!(window_size(&narrow, &t, hdc, 4000), window_size(&wide, &t, hdc, 4000), "{dpi} DPI, {size}px");
            }
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    #[test]
    fn grid_candidates_start_after_the_widest_key() {
        // #458：多排也用一樣寬的鍵標欄；換鍵標順序不改變格寬，數字鍵標照舊，Emoji 不分欄。
        let message = |keys: &str, kind: &str| UiMessage {
            columns: 4,
            kind: kind.into(),
            candidates: keys
                .chars()
                .enumerate()
                .map(|(i, k)| UiCandidate { id: i as i64, key: Some(k.into()), text: "候選字顯示".into(), ..Default::default() })
                .collect(),
            ..Default::default()
        };
        unsafe {
            let hdc = GetDC(None);
            for (dpi, size) in [(96, 18), (120, 24), (144, 32)] {
                let t = theme(dpi, size);
                let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
                let letters = message("qwerasdf", "");
                assert_eq!(grid_key_width(&letters, &t, hdc), prefix_width(hdc, &t, &wide("w")));
                assert_eq!(window_size(&letters, &t, hdc, 4000), window_size(&message("fdsarewq", ""), &t, hdc, 4000));
                let digits = message("12345678", "");
                assert_eq!(grid_key_width(&digits, &t, hdc), prefix_width(hdc, &t, &wide("1")));
                assert_eq!(grid_key_width(&message("qw", "emoji"), &t, hdc), grid_key_width(&message("qw", ""), &t, hdc));
            }
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    /// 直排與多排實際畫出來的樣子：把 `m` 畫進記憶體點陣圖，回傳寬與每個像素的 RGB。
    unsafe fn rendered(m: &UiMessage, dpi: u32, size: u32) -> (i32, Vec<u32>) {
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, CreateDIBSection, DeleteDC, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
        };
        let hdc = CreateCompatibleDC(None);
        let t = theme(dpi, size);
        let (width, height) = window_size(m, &t, hdc, 4000);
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
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(hdc, HGDIOBJ(bitmap.0));
        let selection = paint_message(hdc, RECT { left: 0, top: 0, right: width, bottom: height }, Some(m), &t);
        let _ = windows::Win32::Graphics::Gdi::GdiFlush();
        let buf = std::slice::from_raw_parts_mut(bits as *mut u32, (width * height) as usize);
        if let Some(rect) = selection {
            t.selection_corners.apply(buf, width as usize, rect);
        }
        let pixels = buf.iter().map(|p| p & 0xff_ffff).collect();
        SelectObject(hdc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(hdc);
        (width, pixels)
    }

    #[test]
    fn dayi_labels_are_drawn_without_font_support_and_highlight_is_optional() {
        // 大易按空白之後第一個字的鍵標是「␣」：直排與多排都要看得到，選字色跟候選字相同，沒有反白就不塗底色。
        let message = |keys: [&str; 2], columns: usize, highlight: i64| UiMessage {
            candidates: keys
                .iter()
                .zip(["日", "曰"])
                .enumerate()
                .map(|(i, (key, text))| UiCandidate { id: i as i64, key: Some((*key).into()), text: text.into(), ..Default::default() })
                .collect(),
            highlight,
            columns,
            page: 1,
            pages: 1,
            ..Default::default()
        };
        let rgb = |color: u32| (color & 0xff) << 16 | color & 0xff00 | color >> 16 & 0xff; // COLORREF 是 BGR
        unsafe {
            for (dpi, size) in [(96, 18), (120, 24), (144, 32)] {
                let (pad, first, colors, space, digit) = {
                    let (t, hdc) = (theme(dpi, size), GetDC(None));
                    let widths = [vec![SPACE_KEY], vec![b'0' as u16]].map(|p| prefix_width(hdc, &t, &p));
                    ReleaseDC(None, hdc);
                    (t.window_pad, t.row, t.colors, widths[0], widths[1])
                };
                assert_eq!(space, digit, "「␣」跟數字一樣寬");
                for columns in [0, 2] {
                    for highlight in [-1, 0] {
                        let (width, pixels) = rendered(&message(["␣", "'"], columns, highlight), dpi, size);
                        let (background, ink) = match highlight {
                            0 => (rgb(colors.selection), rgb(colors.key_color(true))),
                            _ => (rgb(colors.background), rgb(colors.key_color(false))),
                        };
                        // 第一個候選的鍵標欄裡，整筆都是文字色的橫線就是「␣」的底。
                        let t = theme(dpi, size);
                        let left = pad + t.selection_pad_x + t.key_pad_x;
                        let run = (pad..pad + first)
                            .map(|y| (left..left + space).filter(|x| pixels[(y * width + x) as usize] == ink).count())
                            .max();
                        assert!(run.unwrap() as i32 >= space / 3, "{dpi} DPI {size}px 欄數 {columns} 反白 {highlight}：{run:?}");
                        assert_eq!(pixels[((pad + 2) * width + left) as usize], background, "反白 {highlight}");
                        assert_eq!(highlight == 0, pixels.contains(&rgb(colors.selection)), "沒有反白就沒有選取色");
                    }
                }
            }
        }
        release_theme();
    }

    // #396：候選字大小。標準（18）在各種 DPI 跟以前逐像素相同；放大時字型、列高、留白照比例放大，
    // 候選窗跟著變大，直排的滑鼠命中與繪製的列一致。
    #[test]
    fn candidate_size_scales_every_metric_and_keeps_standard_unchanged() {
        for dpi in [96u32, 120, 144, 168, 192, 288] {
            let before = |px: i32| (px * dpi as i32 + 48) / 96;
            for px in [4, 6, 8, 13, 18, 20, 26, 28] {
                assert_eq!(scaled(px, dpi, STANDARD_FONT_SIZE), before(px), "{px}px @ {dpi}");
            }
        }
        assert_eq!((scaled(18, 96, 24), scaled(18, 96, 32), scaled(18, 144, 32)), (24, 32, 48));
        let t = theme(96, 32);
        assert_eq!((t.window_pad, t.row, t.small_row), (7, 51, 36));
        drop(t);
        let standard = theme(144, STANDARD_FONT_SIZE);
        assert_eq!(standard.row, 42);
        drop(standard);
        let m = UiMessage {
            show: true,
            title: "修改「世界」 · Tab 切換詞長".into(),
            suggestion: "和平".into(),
            page: 1,
            pages: 3,
            candidates: (0..10)
                .map(|i| UiCandidate {
                    id: i,
                    text: "世界".into(),
                    note: if i == 2 { "近音 ㄕˋ ㄐㄧㄝˋ".into() } else { String::new() },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        unsafe {
            let hdc = GetDC(None);
            let mut last = (0, 0);
            for size in [18, 24, 32] {
                let t = theme(96, size);
                let (w, h) = window_size(&m, &t, hdc, 4000);
                assert!(w > last.0 && h > last.1, "{size}: {w}x{h} 要比 {last:?} 大");
                last = (w, h);
                // 直排：每一列的命中範圍就是畫的那一列。
                let first = t.window_pad + header_height(&m, t.small_row);
                for i in 0..10 {
                    let middle = first + t.row * i + t.row / 2;
                    assert_eq!(hit_candidate(&m, middle, t.window_pad, t.row, t.small_row), Some(i as i64));
                }
                // 多排：格子高度容得下候選與折行的附註，格子之間不重疊。
                let grid = UiMessage { columns: 5, ..m.clone() };
                let (gw, gh) = window_size(&grid, &t, hdc, 4000);
                let cells = grid_layout(&grid, gw, &t, hdc).cells;
                let row = cells[0].height;
                assert!(row >= t.row && gh >= 2 * row + 2 * t.window_pad, "{size}: 多排 {gw}x{gh}，列高 {row}");
                for (i, a) in cells.iter().enumerate() {
                    assert!(a.left + a.width <= gw && a.top + a.height <= gh, "{size}: 格子在視窗內");
                    for b in &cells[i + 1..] {
                        let apart = a.left + a.width <= b.left || b.left + b.width <= a.left || a.top + a.height <= b.top || b.top + b.height <= a.top;
                        assert!(apart, "{size}: 格子重疊 {a:?} {b:?}");
                    }
                }
                // 橫排（每排十個）在 1366 寬的螢幕上縮到放得下，格子在裡面折行。
                let wide = UiMessage { columns: 10, ..m.clone() };
                assert!(window_size(&wide, &t, hdc, 1366).0 <= 1366);
            }
            // 放不下時先縮字級：1024 寬、125% 的特大多排（.14 真機重現過格子折行），縮到格子不必折行為止；
            // 標準字級放不下照舊在格子裡折行，不會縮到比標準小。
            let grid = UiMessage { columns: 5, font_size: 32, ..m.clone() };
            let work = (1024, 708);
            let (size, w, h) = fit(&grid, 120, hdc, work, None);
            assert!(size < 32 && size >= STANDARD_FONT_SIZE, "特大多排縮到 {size}");
            let t = theme(120, size);
            assert_eq!(window_size(&grid, &t, hdc, i32::MAX), (w, h), "縮完的寬度是自然寬度，格子不折行");
            assert!(w <= work.0 && h <= work.1);
            assert_eq!(fit(&UiMessage { font_size: 32, ..m.clone() }, 96, hdc, work, None).0, 32, "放得下就不縮");
            let wide = UiMessage { columns: 10, ..m.clone() };
            assert_eq!(fit(&wide, 288, hdc, work, None).0, STANDARD_FONT_SIZE, "標準字級不再縮小");
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    #[test]
    fn tall_grids_shrink_below_the_standard_size_to_fit_small_screens() {
        // #474：六排、每格附註折成兩行，在 1366×768、150% 的工作區（扣掉工作列）裡也要看得到最後一排和頁尾。
        let tall = |rows: usize| UiMessage {
            candidates: (0..rows * 5)
                .map(|i| UiCandidate { id: i as i64, text: "主事".into(), note: "近音 ㄓㄨˇ ㄕˋ".into(), key: Some(String::new()) })
                .collect(),
            columns: 5,
            page: 1,
            pages: 3,
            title: "修改「主事」 · Tab 切換詞長".into(),
            step_keys: true,
            ..Default::default()
        };
        unsafe {
            let hdc = GetDC(None);
            for (dpi, work) in [(144, (1366, 696)), (192, (1366, 672)), (96, (1366, 728))] {
                for rows in [2, 4, 6] {
                    let (size, w, h) = fit(&tall(rows), dpi, hdc, work, None);
                    println!("{rows} 排 {dpi} dpi：字級 {size}，{w}x{h}，工作區 {work:?}");
                    assert!(rows == 2 || h <= work.1, "{rows} 排 {dpi} dpi：{h} 超出 {}", work.1);
                    assert!(rows > 2 || size == STANDARD_FONT_SIZE, "兩排照舊不縮");
                }
            }
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    /// 改前的做法（cac3db68）：每次從要求的字級一級一級縮，每級量工作區寬與不限寬兩種；用來對照 fit 的結果。
    unsafe fn fit_from_the_top(m: &UiMessage, dpi: u32, hdc: HDC, work: (i32, i32)) -> (u32, i32, i32) {
        let mut size = font_size(m);
        loop {
            let t = theme(dpi, size);
            let (width, height) = window_size(m, &t, hdc, work.0);
            let natural = if uses_grid(m) { window_size(m, &t, hdc, i32::MAX).0 } else { width };
            if size <= STANDARD_FONT_SIZE || (natural <= work.0 && height <= work.1) {
                return (size, width, height);
            }
            size = (size - 2).max(STANDARD_FONT_SIZE);
        }
    }

    #[test]
    fn size_search_starts_where_it_left_off_and_matches_shrinking_from_the_top() {
        assert_eq!(ladder(32), vec![32, 30, 28, 26, 24, 22, 20, 18]);
        assert_eq!(ladder(25), vec![25, 23, 21, 19, 18]);
        assert_eq!((ladder(18), ladder(12)), (vec![18], vec![12]));
        // 寬高照字級等比（再加一點不隨字級的邊框）：各種起點都找到同一個字級，跟從最大一級往下縮的結果一樣。
        let sizes = ladder(32);
        for work in [(2000, 2000), (1024, 708), (700, 500), (300, 300)] {
            let measure = |size: u32| (size as i32 * 30 + 2, size as i32 * 22 + 2);
            let top = sizes
                .iter()
                .position(|&size| { let e = measure(size); e.0 <= work.0 && e.1 <= work.1 })
                .unwrap_or(sizes.len() - 1);
            for start in 0..sizes.len() {
                let mut calls = 0;
                let (at, extent) = search(&sizes, start, work, |size| {
                    calls += 1;
                    measure(size)
                });
                assert_eq!((at, extent), (top, measure(sizes[top])), "{work:?} 從 {start} 開始");
                if start == top {
                    assert_eq!(calls, 1, "{work:?}：從上次的字級開始，只量一次");
                }
                assert!(calls <= 3, "{work:?} 從 {start} 開始量了 {calls} 次");
            }
        }
    }

    #[test]
    fn fitting_from_the_last_size_gives_the_same_window_and_reuses_themes() {
        let base = UiMessage {
            show: true,
            title: "修改「世界」 · Tab 切換詞長".into(),
            suggestion: "和平".into(),
            page: 1,
            pages: 3,
            font_size: 32,
            candidates: (0..10)
                .map(|i| UiCandidate {
                    id: i,
                    text: ["世界", "視界", "市界", "試", "式", "世", "室", "士", "視", "示"][i as usize].into(),
                    note: if i == 2 { "近音 ㄕˋ ㄐㄧㄝˋ".into() } else { String::new() },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let notice = "已加入詞庫：世界和平（之後打 ㄕˋ ㄐㄧㄝˋ ㄏㄜˊ ㄆㄧㄥˊ 就會排在前面，可在設定程式的「我的詞彙」修改或刪除）";
        let messages = [
            ("直排", base.clone()),
            ("多排", UiMessage { columns: 5, ..base.clone() }),
            ("橫排", UiMessage { columns: 10, ..base.clone() }),
            ("直排提示", UiMessage { notice: notice.into(), ..base.clone() }),
            ("多排提示", UiMessage { columns: 5, notice: notice.into(), ..base.clone() }),
            ("大", UiMessage { columns: 5, font_size: 24, ..base.clone() }),
            // 標準字級只有一級可選：寬高跟改前逐一相同（繪製也就逐像素相同）。
            ("標準直排", UiMessage { font_size: 0, ..base.clone() }),
            ("標準多排", UiMessage { columns: 5, font_size: 0, ..base.clone() }),
            ("標準橫排", UiMessage { columns: 10, font_size: 0, ..base.clone() }),
            ("標準提示", UiMessage { columns: 5, notice: notice.into(), font_size: 0, ..base.clone() }),
            ("標準 Emoji", UiMessage {
                kind: "emoji".into(),
                columns: 5,
                font_size: 0,
                candidates: ["😀", "🇹🇼", "👨‍👩‍👧‍👦", "👍🏽", "❤️"]
                    .iter()
                    .enumerate()
                    .map(|(i, e)| UiCandidate { id: i as i64, text: (*e).into(), ..Default::default() })
                    .collect(),
                ..base.clone()
            }),
        ];
        unsafe {
            let hdc = GetDC(None);
            for dpi in [96, 120, 144, 168, 192, 288] {
                for work in [(1920, 1040), (1366, 728), (1024, 708), (800, 560)] {
                    for (name, m) in &messages {
                        let want = fit_from_the_top(m, dpi, hdc, work);
                        // 沒有 memo、memo 是別的字級（上一則訊息縮到的）、memo 是同一個字級：結果都一樣。
                        for size in [None, Some(32), Some(26), Some(want.0), Some(18)] {
                            let memo = size.map(|size| FitMemo { requested: font_size(m), dpi, work, size });
                            let (got, w, h, next) = layout(m, dpi, hdc, work, memo);
                            assert_eq!((got, w, h), want, "{name} {dpi} {work:?} memo {size:?}");
                            assert_eq!(next, FitMemo { requested: font_size(m), dpi, work, size: got });
                        }
                    }
                }
            }
            // 每個按鍵：從上次的字級開始，量測與繪製都用快取的主題，不重建字型、筆刷與 D2D 物件。
            release_theme();
            let grid = UiMessage { columns: 5, ..base.clone() };
            let (size, _, _, memo) = layout(&grid, 120, hdc, (1024, 708), None);
            assert!(size < 32, "1024×708、125% 的特大多排要縮");
            let drawn = theme(120, size);
            for highlight in 0..10 {
                let key = UiMessage { highlight, ..grid.clone() };
                assert_eq!(layout(&key, 120, hdc, (1024, 708), Some(memo)).0, size);
                assert!(Rc::ptr_eq(&drawn, &theme(120, size)), "第 {highlight} 鍵重建了主題");
            }
            assert!(THEME.with(|cell| cell.borrow().len()) <= THEME_CACHE);
            drop(drawn);
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    #[test]
    fn size_grows_back_once_the_notice_or_dpi_no_longer_needs_shrinking() {
        // 提示比工作區寬時特大直排要縮；提示收起（without_notice，用存著的訊息重畫）後長回要求的 32。
        let m = UiMessage {
            show: true,
            notice: "已加入詞庫：世界和平，之後打這個讀音就會排在前面".into(),
            font_size: 32,
            candidates: vec![UiCandidate { id: 1, text: "世界".into(), ..Default::default() }],
            ..Default::default()
        };
        unsafe {
            let hdc = GetDC(None);
            let work = (900, 708);
            let (shrunk, _, _, memo) = layout(&m, 120, hdc, work, None);
            assert!(shrunk < 32 && shrunk > STANDARD_FONT_SIZE, "提示讓特大直排比工作區寬：{shrunk}");
            assert_eq!(font_size(&m), 32, "訊息仍是要求的字級");
            let (after, _, _, memo) = layout(&without_notice(m.clone()), 120, hdc, work, Some(memo));
            assert_eq!(after, 32, "提示收起後長回 32");
            // DPI 變大縮小（WM_DPICHANGED 後用存著的訊息重畫）：memo 的 DPI 不同，從要求的字級重新找。
            let (big_dpi, _, _, memo) = layout(&m, 192, hdc, work, Some(memo));
            assert!(big_dpi < shrunk, "200% 縮得更多：{big_dpi}");
            assert_eq!(layout(&m, 120, hdc, work, Some(memo)).0, shrunk, "回到 125% 長回原來的字級");
            ReleaseDC(None, hdc);
        }
        release_theme();
    }

    // #371：D2D／DXGI 物件不能留到 thread_local 解構（0c-ui 是 ExitProcess 裡）才釋放。
    #[test]
    fn released_theme_is_rebuilt_on_next_use() {
        let t = theme(96, STANDARD_FONT_SIZE);
        assert!(theme_cached());
        // 彩色 Emoji 開著時，快取裡真的有 render target（系統主題關掉彩色字型時只有 GDI 物件）。
        let had_color = t.color_emoji.is_some();
        release_theme();
        assert!(!theme_cached(), "收尾後快取是空的");
        // 還拿著舊主題的呼叫端照常用到它放掉為止；快取不再持有。
        assert_eq!(t.row, 28);
        drop(t);
        release_theme(); // 重複呼叫不 panic
        // 收尾後還有訊息進來：照常重建，不 panic。
        let again = theme(96, STANDARD_FONT_SIZE);
        assert!(theme_cached());
        assert_eq!(again.color_emoji.is_some(), had_color);
        drop(again);
        release_theme();
    }

    #[test]
    fn destroying_the_window_releases_the_theme() {
        use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, DestroyWindow, UnregisterClassW};
        unsafe extern "system" fn test_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            handle(hwnd, msg, wparam, lparam).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam))
        }
        unsafe {
            let instance: HINSTANCE = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .unwrap_or_default()
                .into();
            let class = w!("0cCandidateTest371");
            register_class(instance, class, Some(test_proc));
            let hwnd = create(instance, class, None).expect("建立測試候選窗");
            // 繪製路徑（WM_PRINTCLIENT 同 WM_PAINT）建立主題與彩色 Emoji 的 render target。
            let hdc = GetDC(Some(hwnd));
            draw(hwnd, Some(hdc));
            ReleaseDC(Some(hwnd), hdc);
            assert!(theme_cached());
            // 0c-ui 結束（WM_CLOSE → DestroyWindow）與 DLL 的 service 結束都走這裡。
            DestroyWindow(hwnd).expect("銷毀測試候選窗");
            assert!(!theme_cached(), "WM_NCDESTROY 就釋放，不等執行緒結束");
            let _ = UnregisterClassW(class, Some(instance));
        }
    }
}
