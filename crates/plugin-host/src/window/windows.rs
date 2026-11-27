// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Plug-in editor windows on Windows, made with the Win32 API: a window of its own, or one
//! shown over the engine's window where its panel is (an embedded editor).

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;

use std::time::Duration;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, ClientToScreen,
    CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CENTER,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FillRect,
    GetStockObject, InvalidateRect, NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, RoundRect, SelectObject,
    SetBkMode, SetDIBitsToDevice, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GW_CHILD,
    GetClientRect, GetWindow, HWND_TOP, IDC_ARROW, IsWindow, LoadCursorW, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, RegisterClassW, SW_HIDE,
    SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, SetWindowTextW,
    ShowWindow, TranslateMessage, WM_APP, WM_CLOSE, WM_LBUTTONDOWN, WM_PAINT, WM_SETFOCUS, WM_SIZE, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
};

use super::{Placement, Size, WindowId};

/// Wakes the main thread from [`wait`] when a control message has come, from another thread.
#[derive(Clone, Copy)]
pub(crate) struct Waker(u32);

impl Waker {
    /// A waker for the calling thread (the host's main thread).
    pub(crate) fn current() -> Self {
        // SAFETY: no arguments; the id of the calling thread.
        Self(unsafe { GetCurrentThreadId() })
    }

    pub(crate) fn wake(self) {
        // SAFETY: a message without pointers to a thread id; if that thread is gone the call
        // fails, which is fine.
        unsafe { PostThreadMessageW(self.0, WM_APP, 0, 0) };
    }
}

/// Waits until a window message is waiting for this thread (input, painting, a plug-in's
/// timer), the waker wakes it, or `timeout` has passed, so an editor is served at once
/// rather than between ticks.
pub(crate) fn wait(timeout: Duration) {
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: no handles to wait on, only this thread's message queue.
    unsafe { MsgWaitForMultipleObjectsEx(0, std::ptr::null(), millis, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
}

/// What happened to one open window.
struct State {
    id: WindowId,
    /// The user asked the window to close.
    close_requested: bool,
    /// The window's inside size as the system last reported it.
    size: Size,
    /// The window's style, for turning an inside size into a window size.
    style: u32,
    /// An embedded editor's clip window, shown over the engine's window where the panel is;
    /// the window itself (the view) is inside it.
    clip: Option<HWND>,
    /// The engine's window an embedded editor is shown over (it owns the clip).
    owner: Option<HWND>,
    /// Where an embedded editor was last put, and the screen point the engine's window's
    /// inside started at then: when that window moves, the editor moves with it.
    placed: Option<(Placement, (i32, i32))>,
    /// A window of its own: the child the plug-in's view is attached to, under the panel the
    /// window draws over it (Suhina's logo and the shortcuts button). `None` for an embedded one.
    view: Option<HWND>,
}

thread_local! {
    // The editors' windows live on the host's main thread, like the plug-ins' views.
    static OPEN: RefCell<Vec<State>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on the state of window `id`, if it is open. The window procedure may be called
/// from inside a system call made here; such a nested call finds the list busy and does
/// nothing rather than borrowing it twice.
fn with_state<R>(id: WindowId, f: impl FnOnce(&mut State) -> R) -> Option<R> {
    OPEN.with(|open| {
        let mut open = open.try_borrow_mut().ok()?;
        open.iter_mut().find(|s| s.id == id).map(f)
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

const CLASS: &str = "SuhinaPluginEditor";

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let id = WindowId(hwnd as usize);
    match message {
        WM_CLOSE => {
            // The host closes it, after the plug-in has let go of it.
            with_state(id, |s| s.close_requested = true);
            0
        }
        WM_SIZE => {
            let (width, height) = ((lparam & 0xFFFF) as u32, ((lparam >> 16) & 0xFFFF) as u32);
            // A window of its own: the view takes what the panel leaves, and that is the
            // editor's size.
            let panel = panel_height(hwnd);
            let view = with_state(id, |s| {
                let panel = if s.view.is_some() { panel } else { 0 };
                s.size = Size { width, height: height.saturating_sub(panel) };
                s.view.map(|view| (view, panel, s.size))
            })
            .flatten();
            if let Some((view, panel, size)) = view {
                let span = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
                // SAFETY: the view, a live child of this window; only its place and size change.
                unsafe {
                    SetWindowPos(
                        view,
                        std::ptr::null_mut(),
                        0,
                        span(panel),
                        span(size.width),
                        span(size.height),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
            }
            0
        }
        WM_PAINT if with_state(id, |s| s.view.is_some()).unwrap_or(false) => {
            paint_panel(hwnd);
            0
        }
        // A press on the panel's button: the app's shortcuts go to the app or stay with the
        // plug-ins, in every editor window.
        WM_LBUTTONDOWN if with_state(id, |s| s.view.is_some()).unwrap_or(false) => {
            let x = i32::from((lparam & 0xFFFF) as u16 as i16);
            let y = i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16);
            if panel_layout_of(hwnd).button.contains(x, y) {
                super::toggle_shortcuts();
                restyle();
            }
            0
        }
        // The keyboard goes on to the window inside, down to the plug-in's own view, so its
        // keys (Ctrl+Z in a pitch editor) reach it and not the engine's window.
        WM_SETFOCUS => {
            // SAFETY: a window of this thread; its first child, or null.
            let child = unsafe { GetWindow(hwnd, GW_CHILD) };
            if !child.is_null() {
                // SAFETY: a live child window of this one.
                unsafe { SetFocus(child) };
            }
            0
        }
        // SAFETY: the system's default handling of a message for this window.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Registers the window class once; whether it is registered.
fn register() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class = wide(CLASS);
        // SAFETY: a null name asks for this program's own module.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: the system's own arrow cursor.
        let cursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
        let description = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: cursor,
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        // SAFETY: the description and the class name it points to outlive the call; the
        // system copies them.
        unsafe { RegisterClassW(&description) != 0 }
    })
}

/// The window's scale, in dots per inch (96 at 100 %).
fn dpi_of(hwnd: HWND) -> u32 {
    // SAFETY: any handle; 0 when it names no window, then 96 is taken.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

/// Where the panel's parts go in window `hwnd`, as wide as its inside is now.
fn panel_layout_of(hwnd: HWND) -> super::PanelLayout {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: the call fills the rectangle it is given; a handle that is no window makes it fail
    // and leaves it empty.
    unsafe { GetClientRect(hwnd, &mut rect) };
    super::panel_layout(rect.right - rect.left, dpi_of(hwnd))
}

/// The height of the panel over a window of its own at `hwnd`'s scale, in pixels.
fn panel_height(hwnd: HWND) -> u32 {
    u32::try_from(super::panel_layout(0, dpi_of(hwnd)).height).unwrap_or(0)
}

/// A color as GDI and the window manager take it (`0x00BBGGRR`).
fn colorref([r, g, b]: [u8; 3]) -> COLORREF {
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
}

/// Draws the panel over window `hwnd`'s editor: the theme's panel color, Suhina's logo at the
/// left with its name in the theme's text color, and the shortcuts button at the right, filled
/// with the theme's accent while the app's shortcuts go to the app and only outlined while they
/// stay with the plug-in.
fn paint_panel(hwnd: HWND) {
    let look = super::look();
    let layout = panel_layout_of(hwnd);
    // SAFETY: a zeroed paint structure is a valid value for the call to fill.
    let mut paint: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    // SAFETY: a window of this thread asked to paint; the structure outlives the call.
    let dc = unsafe { BeginPaint(hwnd, &mut paint) };
    if dc.is_null() {
        return;
    }
    let mut client = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: as in `panel_layout_of`.
    unsafe { GetClientRect(hwnd, &mut client) };
    let strip = RECT { left: 0, top: 0, right: client.right, bottom: layout.height };
    // SAFETY: a brush made here, used on this paint's device context and deleted after.
    unsafe {
        let brush = CreateSolidBrush(colorref(look.panel));
        FillRect(dc, &strip, brush);
        DeleteObject(brush);
    }
    // The logo, drawn over the panel's color so every pixel is opaque and is copied as it is.
    let logo = layout.logo;
    let size = (u32::try_from(logo.width).unwrap_or(0), u32::try_from(logo.height).unwrap_or(0));
    let [r, g, b] = look.text;
    if let Some(mut pixels) = suhina_brand::render(size.0, size.1, [r, g, b, 255], Some(look.panel)) {
        // RGBA to the BGRA rows a device-independent bitmap holds.
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: logo.width,
            // Negative: the rows go from the top down, as tiny-skia writes them.
            biHeight: -logo.height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        // SAFETY: a zeroed info with its header set describes 32-bit pixels with no palette.
        let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
        info.bmiHeader = header;
        // SAFETY: `pixels` holds `size.0 * size.1` 32-bit pixels, as the header says, and
        // outlives the call.
        unsafe {
            SetDIBitsToDevice(
                dc,
                logo.x,
                logo.y,
                size.0,
                size.1,
                0,
                0,
                0,
                size.1,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            )
        };
    }
    let button = layout.button;
    if button.width > 0 {
        let on = look.shortcuts;
        let scale = dpi_of(hwnd) as f32 / 96.0;
        let radius = (6.0 * scale).round() as i32;
        let words = if on { look.panel } else { look.text };
        // SAFETY: a pen, a brush and a font made here, selected into this paint's device context
        // and deleted once the previous objects are selected back.
        unsafe {
            let pen =
                CreatePen(PS_SOLID, (scale.round() as i32).max(1), colorref(if on { look.accent } else { look.text }));
            let fill = if on { CreateSolidBrush(colorref(look.accent)) } else { GetStockObject(NULL_BRUSH) };
            let old_pen = SelectObject(dc, pen);
            let old_brush = SelectObject(dc, fill);
            RoundRect(dc, button.x, button.y, button.x + button.width, button.y + button.height, radius, radius);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            DeleteObject(pen);
            if on {
                DeleteObject(fill);
            }
            let face = wide("Segoe UI");
            let font = CreateFontW(
                -(12.0 * scale).round() as i32,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(CLEARTYPE_QUALITY),
                u32::from(DEFAULT_PITCH),
                face.as_ptr(),
            );
            let old_font = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, colorref(words));
            let label: Vec<u16> = super::shortcuts_label(on).encode_utf16().collect();
            let mut area = RECT {
                left: button.x,
                top: button.y,
                right: button.x + button.width,
                bottom: button.y + button.height,
            };
            DrawTextW(
                dc,
                label.as_ptr(),
                i32::try_from(label.len()).unwrap_or(0),
                &mut area,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old_font);
            DeleteObject(font);
        }
    }
    // SAFETY: the paint begun above, ended once.
    unsafe { EndPaint(hwnd, &paint) };
}

/// The title bar of window `hwnd` in the theme's colors (Windows 11; earlier systems keep
/// their own).
fn color_title_bar(hwnd: HWND) {
    let look = super::look();
    for (attribute, color) in [
        (DWMWA_CAPTION_COLOR, look.title_bar),
        (DWMWA_BORDER_COLOR, look.title_bar),
        (DWMWA_TEXT_COLOR, look.title_text),
    ] {
        let value = colorref(color);
        // SAFETY: a window of this thread and a 4-byte color that outlives the call; a system
        // without the attribute refuses it, which changes nothing.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                std::ptr::from_ref(&value).cast(),
                std::mem::size_of::<COLORREF>() as u32,
            )
        };
    }
}

/// Every editor in a window of its own takes the look the engine last said: its title bar's
/// colors, and its panel drawn again.
pub(crate) fn restyle() {
    let frames: Vec<HWND> = OPEN
        .with(|open| {
            open.try_borrow().map(|open| open.iter().filter(|s| s.view.is_some()).map(|s| s.id.0 as HWND).collect())
        })
        .unwrap_or_default();
    for frame in frames {
        color_title_bar(frame);
        // SAFETY: an open window of this thread; the whole of it is drawn again (the view
        // inside paints itself).
        unsafe { InvalidateRect(frame, std::ptr::null(), 0) };
    }
}

/// The outer size for an inside of `size` with `style`.
fn outer(size: Size, style: u32) -> (i32, i32) {
    let mut rect = RECT { left: 0, top: 0, right: size.width as i32, bottom: size.height as i32 };
    // SAFETY: a rectangle to adjust in place.
    unsafe { AdjustWindowRectEx(&mut rect, style, 0, 0) };
    (rect.right - rect.left, rect.bottom - rect.top)
}

pub(crate) struct Window {
    hwnd: HWND,
    /// What the plug-in's view is attached to: a child of `hwnd` under its panel, or `hwnd`
    /// itself for an embedded editor.
    view: HWND,
}

impl Window {
    /// Opens a window `title` with an inside of `size`; the user may resize it when
    /// `resizable`.
    pub(crate) fn open(title: &str, size: Size, resizable: bool) -> Result<Self, String> {
        if !register() {
            return Err("could not register the editor's window class".into());
        }
        // Its children (the view) are not painted over by the panel.
        let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if resizable {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        let (width, height) = outer(size, style);
        let (class, title) = (wide(CLASS), wide(title));
        // SAFETY: as in `register`.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // The engine's window, if it still is one: the editor's is owned by it (not a child
        // of it), so it floats above Suhina and goes with it.
        let owner = super::owner()
            .and_then(|o| usize::try_from(o).ok())
            .map(|o| o as HWND)
            // SAFETY: only asks whether the handle names a window; any value is allowed.
            .filter(|&o| unsafe { IsWindow(o) } != 0)
            .unwrap_or(std::ptr::null_mut());
        // SAFETY: a registered class and two strings that outlive the call; an owner window
        // just checked (or none); no menu or creation data.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width,
                height,
                owner,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err("could not open the editor's window".into());
        }
        // The view the plug-in attaches to, under the panel; the frame's size puts it there.
        let view_style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
        let span = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        // SAFETY: as above, a child of the window just made.
        let view = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                view_style,
                0,
                0,
                span(size.width),
                span(size.height),
                hwnd,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if view.is_null() {
            // SAFETY: the window this made, on this thread.
            unsafe { DestroyWindow(hwnd) };
            return Err("could not open the editor's window".into());
        }
        let state = State {
            id: WindowId(hwnd as usize),
            close_requested: false,
            size,
            style,
            clip: None,
            owner: None,
            placed: None,
            view: Some(view),
        };
        let kept = OPEN.with(|open| open.try_borrow_mut().map(|mut open| open.push(state)).is_ok());
        let window = Self { hwnd, view };
        if !kept {
            return Err("could not keep the editor's window".into());
        }
        // Tall enough for the panel and the editor under it, at the window's own scale.
        resize(window.id(), size);
        color_title_bar(hwnd);
        // SAFETY: the window just made.
        unsafe { ShowWindow(hwnd, SW_SHOW) };
        Ok(window)
    }

    /// Opens an editor's window of inside `size` as a child inside the engine's window
    /// `parent` (a Win32 `HWND`, which may belong to another process), hidden until
    /// [`place`] puts it somewhere in it.
    pub(crate) fn open_embedded(parent: u64, size: Size) -> Result<Self, String> {
        per_monitor(|| Self::open_embedded_now(parent, size))
    }

    fn open_embedded_now(parent: u64, size: Size) -> Result<Self, String> {
        if !register() {
            return Err("could not register the editor's window class".into());
        }
        let parent = usize::try_from(parent).ok().map(|p| p as HWND).ok_or("no window to embed the editor in")?;
        // SAFETY: only asks whether the handle names a window; any value is allowed.
        if unsafe { IsWindow(parent) } == 0 {
            return Err("the window to embed the editor in is gone".into());
        }
        let (class, title) = (wide(CLASS), wide(""));
        // SAFETY: as in `register`.
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        // The clip: a hidden, empty window without a frame that the engine's window owns,
        // which `place` sizes to the panel's visible area and shows over it. Not a child of
        // that window: a window that draws through DirectComposition (the engine's, for its
        // see-through backgrounds) covers its child windows, so an embedded editor stayed
        // invisible behind it. An owned window stays above its owner, minimises with it and
        // leaves no button in the taskbar.
        let clip_style = WS_POPUP | WS_CLIPCHILDREN;
        // SAFETY: a registered class and two strings that outlive the call; an owner
        // window just checked; no menu or creation data.
        let clip = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                clip_style,
                0,
                0,
                0,
                0,
                parent,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if clip.is_null() {
            return Err("could not open the editor's window in the engine's".into());
        }
        // The view: the editor's full size, inside the clip.
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
        let (width, height) = outer(size, style);
        // SAFETY: as above, inside the clip just made.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                0,
                0,
                width,
                height,
                clip,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            // SAFETY: the clip this made, on this thread.
            unsafe { DestroyWindow(clip) };
            return Err("could not open the editor's window in the engine's".into());
        }
        let state = State {
            id: WindowId(hwnd as usize),
            close_requested: false,
            size,
            style,
            clip: Some(clip),
            owner: Some(parent),
            placed: None,
            view: None,
        };
        let kept = OPEN.with(|open| open.try_borrow_mut().map(|mut open| open.push(state)).is_ok());
        if !kept {
            // SAFETY: both windows this made, on this thread; the view first, as a child of
            // the clip.
            unsafe { DestroyWindow(hwnd) };
            // SAFETY: as above.
            unsafe { DestroyWindow(clip) };
            return Err("could not keep the editor's window".into());
        }
        Ok(Self { hwnd, view: hwnd })
    }

    /// The native handle, for the plug-in to attach its view to: the view under the panel of a
    /// window of its own, the embedded window itself.
    pub(crate) fn handle(&self) -> *mut c_void {
        self.view
    }

    pub(crate) fn id(&self) -> WindowId {
        WindowId(self.hwnd as usize)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let id = self.id();
        let clip = OPEN.with(|open| {
            let mut open = open.try_borrow_mut().ok()?;
            let at = open.iter().position(|s| s.id == id)?;
            open.swap_remove(at).clip
        });
        // SAFETY: the window this made, destroyed once, on the thread that made it.
        unsafe { DestroyWindow(self.hwnd) };
        if let Some(clip) = clip {
            // SAFETY: the clip this made for an embedded window, destroyed once, on the
            // thread that made it, after the view inside it.
            unsafe { DestroyWindow(clip) };
        }
    }
}

/// Puts embedded window `id` at `placement` in the engine's window: the clip at the
/// visible area, the view inside it so that the editor's origin lands at `(x, y)` of the
/// engine's window. An empty visible area hides it. Nothing happens to a window that is
/// not embedded.
pub(crate) fn place(id: WindowId, placement: Placement) {
    per_monitor(|| place_now(id, placement));
}

fn place_now(id: WindowId, placement: Placement) {
    let Some((Some(clip), owner)) = with_state(id, |s| (s.clip, s.owner)) else { return };
    let Placement { x, y, clip_x, clip_y, clip_width, clip_height } = placement;
    if clip_width == 0 || clip_height == 0 {
        with_state(id, |s| s.placed = None);
        // SAFETY: an open window (it is in the list).
        unsafe { ShowWindow(clip, SW_HIDE) };
        return;
    }
    // The clip is a window of its own over the engine's: its place is on the screen, from
    // where the engine's window's inside starts.
    let origin = owner.and_then(inside_origin).unwrap_or((0, 0));
    with_state(id, |s| s.placed = Some((placement, origin)));
    let span = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    // SAFETY: the view, an open window; only its place inside the clip changes.
    unsafe {
        SetWindowPos(
            id.0 as HWND,
            std::ptr::null_mut(),
            x.saturating_sub(clip_x),
            y.saturating_sub(clip_y),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    // SAFETY: the clip, an open window, put over the engine's other children where the
    // panel shows the editor.
    unsafe {
        SetWindowPos(
            clip,
            HWND_TOP,
            origin.0.saturating_add(clip_x),
            origin.1.saturating_add(clip_y),
            span(clip_width),
            span(clip_height),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
}

/// Runs `f` with this thread aware of each monitor's scale, as the engine's window is: an
/// embedded editor's window is made, measured and moved in the screen's own pixels, the ones
/// the engine places it in, and is not stretched by the system on a scaled monitor.
fn per_monitor<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: a documented constant; the call returns the thread's context before, or null
    // where it is not supported (before Windows 10 1607), and then changes nothing.
    let before = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let result = f();
    if !before.is_null() {
        // SAFETY: the context this thread had, given back.
        unsafe { SetThreadDpiAwarenessContext(before) };
    }
    result
}

/// Where the inside of window `window` starts on the screen, if it is a window.
fn inside_origin(window: HWND) -> Option<(i32, i32)> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: the call fills the point it is given; a handle that is no window makes it fail.
    (unsafe { ClientToScreen(window, &mut point) } != 0).then_some((point.x, point.y))
}

/// Moves the embedded editors with the engine's window when it has moved since they were put,
/// so they stay over their panels. Called from the host's main loop.
fn follow_owners() {
    let moved: Vec<(WindowId, Placement)> = per_monitor(moved_editors);
    for (id, placement) in moved {
        place(id, placement);
    }
}

/// The embedded editors whose engine's window moved since they were put, and where they were.
fn moved_editors() -> Vec<(WindowId, Placement)> {
    let moved: Vec<(WindowId, Placement)> = OPEN.with(|open| {
        let Ok(open) = open.try_borrow() else { return Vec::new() };
        open.iter()
            .filter_map(|s| {
                let (placement, origin) = s.placed?;
                (inside_origin(s.owner?)? != origin).then_some((s.id, placement))
            })
            .collect()
    });
    moved
}

/// Resizes window `id` so its inside is `size` (a plug-in asked for it).
pub(crate) fn resize(id: WindowId, size: Size) {
    let Some((style, framed)) = with_state(id, |s| {
        s.size = size;
        (s.style, s.view.is_some())
    }) else {
        return;
    };
    // A window of its own is as much taller as its panel.
    let panel = if framed { panel_height(id.0 as HWND) } else { 0 };
    let (width, height) = outer(Size { width: size.width, height: size.height.saturating_add(panel) }, style);
    // SAFETY: an open window (it is in the list); only its size changes.
    unsafe {
        SetWindowPos(
            id.0 as HWND,
            std::ptr::null_mut(),
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

/// Sets what window `id`'s title bar says.
pub(crate) fn set_title(id: WindowId, title: &str) {
    if with_state(id, |_| ()).is_none() {
        return;
    }
    let title = wide(title);
    // SAFETY: an open window (it is in the list) and a string that outlives the call, ended by
    // the 0 `wide` adds; the system copies it.
    unsafe { SetWindowTextW(id.0 as HWND, title.as_ptr()) };
}

/// Whether the user asked window `id` to close since the last call.
pub(crate) fn take_close_request(id: WindowId) -> bool {
    with_state(id, |s| std::mem::take(&mut s.close_requested)).unwrap_or(false)
}

/// Window `id`'s inside size as the system last reported it.
pub(crate) fn client_size(id: WindowId) -> Size {
    with_state(id, |s| s.size).unwrap_or(Size { width: 0, height: 0 })
}

/// The plug-in is taking text: the key's window is a system text field (an Edit or RichEdit
/// control, which VSTGUI and others open to type in) or this thread shows a text caret. A
/// space typed there is the plug-in's. A field a plug-in draws itself without a caret is not
/// seen here.
fn typing(hwnd: HWND) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetClassNameW, GetGUIThreadInfo};
    let mut class = [0u16; 32];
    // SAFETY: the buffer and its length are this array's.
    let length = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    let class = String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or(0)]).to_lowercase();
    if class == "edit" || class.starts_with("richedit") {
        return true;
    }
    // SAFETY: a zeroed info with its size set is what the call fills; thread 0 is this one's.
    let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    // SAFETY: no arguments; this thread's id.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: as above.
    let found = unsafe { GetGUIThreadInfo(thread, &mut info) };
    found != 0 && !info.hwndCaret.is_null()
}

/// Once an editor is open this process is interactive, not background work: Windows 11
/// otherwise may class a host with no console of its own as background, throttle it
/// (EcoQoS) and coarsen its timers, and a plug-in that paces its drawing by timers (Pro-Q 4)
/// then redraws a few times a second (#638). The timers get 1 ms resolution too, as DAWs
/// set it for their editors.
pub(crate) fn interactive() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
            SetProcessInformation,
        };
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            StateMask: 0,
        };
        // SAFETY: this process's pseudo handle; no arguments.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: the state lives through the call and its size is given.
        let _ = unsafe {
            SetProcessInformation(
                process,
                ProcessPowerThrottling,
                std::ptr::from_ref(&state).cast(),
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        // SAFETY: no pointers; kept for the life of the process, as DAWs keep it.
        let _ = unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
    });
}

thread_local! {
    /// The last Space press went to the engine, so its release does too.
    static SPACE_OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The keys whose press went to the app as a shortcut: their release goes there too (that
    /// is, nowhere), so the plug-in never sees a release without its press.
    static SHORTCUTS_HELD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Handles the window messages waiting for this thread's windows (the editors' and the
/// plug-ins' own). Called from the host's main loop.
pub(crate) fn pump() {
    follow_owners();
    // SAFETY: a zeroed message is a valid value to be filled.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: the message is filled by the call; null asks for any window of this thread.
    while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        // Space goes to the engine, not the plug-in: its press (bit 30 of lParam is set on
        // an auto-repeat) and its release are kept from the window. With Ctrl or the Windows
        // key held it is the plug-in's (Alt+Space is a system key, never seen here); its
        // release goes where its press went.
        const WM_KEYDOWN: u32 = 0x0100;
        const WM_KEYUP: u32 = 0x0101;
        const VK_SPACE: usize = 0x20;
        if message.wParam == VK_SPACE && message.message == WM_KEYDOWN {
            let held = |key: u16| {
                // SAFETY: reads this thread's keyboard state; no pointers.
                let state = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(key)) };
                state < 0
            };
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LWIN, VK_RWIN};
            let ours = !(held(VK_CONTROL) || held(VK_LWIN) || held(VK_RWIN) || typing(message.hwnd));
            SPACE_OURS.with(|s| s.set(ours));
            if ours {
                super::caught_space(message.lParam & (1 << 30) != 0);
                continue;
            }
        } else if message.wParam == VK_SPACE && message.message == WM_KEYUP && SPACE_OURS.with(std::cell::Cell::get) {
            continue;
        }
        // The app's shortcuts (Ctrl+S, Ctrl+Z, F9, Tab…) go to the app, not to the plug-in, unless
        // a text field of the plug-in's has the keyboard: the app's window never sees a key
        // pressed here. With Alt they come as system keys.
        const WM_SYSKEYDOWN: u32 = 0x0104;
        const WM_SYSKEYUP: u32 = 0x0105;
        if let Ok(key) = u8::try_from(message.wParam) {
            // The panel's button (the app's setting) may keep them with the plug-ins instead.
            if matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) && super::look().shortcuts && !typing(message.hwnd)
            {
                let held = |key: u16| {
                    // SAFETY: reads this thread's keyboard state; no pointers.
                    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(key)) < 0 }
                };
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
                let repeat = message.lParam & (1 << 30) != 0;
                if let Some(press) = super::shortcut_press(key, held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU), repeat)
                {
                    super::caught_shortcut(press);
                    SHORTCUTS_HELD.with(|h| {
                        let mut held = h.borrow_mut();
                        if !held.contains(&key) && held.len() < 16 {
                            held.push(key);
                        }
                    });
                    continue;
                }
            } else if matches!(message.message, WM_KEYUP | WM_SYSKEYUP)
                && SHORTCUTS_HELD.with(|h| {
                    let mut held = h.borrow_mut();
                    let was = held.contains(&key);
                    held.retain(|k| *k != key);
                    was
                })
            {
                continue;
            }
        }
        // While the app's computer keyboard plays notes, its keys go to the app as well, not to
        // the plug-in (#944), unless a text field of the plug-in's has the keyboard or Ctrl, Alt
        // or the Windows key is held. A held key's repeats are dropped.
        if (message.message == WM_KEYDOWN || message.message == WM_KEYUP)
            && suhina_plugins::keys_to_engine()
            && let Ok(key) = u8::try_from(message.wParam)
            && super::is_note_key(key)
        {
            let held = |key: u16| {
                // SAFETY: reads this thread's keyboard state; no pointers.
                unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(key)) < 0 }
            };
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN};
            if !(held(VK_CONTROL) || held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) || typing(message.hwnd)) {
                let pressed = message.message == WM_KEYDOWN;
                if !(pressed && message.lParam & (1 << 30) != 0) {
                    super::caught_key(key, pressed);
                }
                continue;
            }
        }
        // SAFETY: a message just taken from the queue.
        unsafe { TranslateMessage(&message) };
        // SAFETY: as above.
        unsafe { DispatchMessageW(&message) };
    }
}
