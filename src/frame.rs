//! What a window without the system's title bar has to bring along itself: the snap layouts of
//! Windows 11 on the maximize button, the system menu, and the right corners.

use std::cell::Cell;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Window};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnableMenuItem, GetSystemMenu, HMENU, HTMAXBUTTON, HWND_TOP,
    MF_BYCOMMAND, MF_ENABLED, MF_GRAYED, PostMessageW, RegisterClassW, SC_MAXIMIZE, SC_MINIMIZE,
    SC_MOVE, SC_RESTORE, SC_SIZE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetWindowPos, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
    WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SYSCOMMAND, WNDCLASSW, WS_CHILD,
    WS_EX_NOREDIRECTIONBITMAP, WS_VISIBLE,
};
use windows_core::w;

/// The invisible window that covers the maximize button.
pub struct SnapButton(isize);

thread_local! {
    static APP: Cell<Option<AppHandle>> = const { Cell::new(None) };
    static HOVER: Cell<bool> = const { Cell::new(false) };
}

/// Rounded on Windows 11, square in the Windows 10 look.
pub fn set_corners(hwnd: HWND, round: bool) {
    let preference = if round {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const preference).cast(),
            size_of_val(&preference) as u32,
        );
    }
}

/// A window without a title bar keeps one line of it at the top. Without a color it would be black.
pub fn set_edge_color(hwnd: HWND, r: u8, g: u8, b: u8) {
    let color = u32::from_le_bytes([r, g, b, 0]);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const color).cast(),
            size_of::<u32>() as u32,
        );
    }
}

/// For the flyout, which draws its own border where Windows 10 needs one.
pub fn hide_border(hwnd: HWND) {
    let none = 0xffff_fffeu32; // DWMWA_COLOR_NONE
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const none).cast(),
            size_of::<u32>() as u32,
        );
    }
}

/// Windows 11 shows the snap layouts when the window under the pointer says "I am a maximize button".
/// Our button is drawn by a web page, which cannot say that. So a window without any content lies on
/// top of it, answers the question and passes hover and clicks on. Must run on the main thread.
pub fn add_snap_button(window: &Window) -> windows_core::Result<SnapButton> {
    let parent = window.hwnd().map_err(|_| windows_core::Error::empty())?;
    APP.with(|a| a.set(Some(window.app_handle().clone())));
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(snap_proc),
            hInstance: instance,
            lpszClassName: w!("PictrayMaximize"),
            ..Default::default()
        };
        // Fails harmlessly when the window is opened a second time.
        RegisterClassW(&raw const class);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            class.lpszClassName,
            None,
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )?;
        Ok(SnapButton(hwnd.0 as isize))
    }
}

impl SnapButton {
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        unsafe {
            let _ = SetWindowPos(
                HWND(self.0 as *mut _),
                Some(HWND_TOP),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

fn with_app(f: impl FnOnce(&AppHandle)) {
    APP.with(|a| {
        let app = a.take();
        if let Some(app) = &app {
            f(app);
        }
        a.set(app);
    });
}

fn set_hover(state: &str) {
    HOVER.set(state != "none");
    with_app(|app| {
        let _ = app.emit_to("shell", "maximize-hover", state);
    });
}

unsafe extern "system" fn snap_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCHITTEST => return LRESULT(HTMAXBUTTON as isize),
        WM_NCMOUSEMOVE => {
            if !HOVER.get() {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&raw mut track) };
                set_hover("hover");
            }
            return LRESULT(0);
        }
        WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
            set_hover("none");
            return LRESULT(0);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            set_hover("pressed");
            return LRESULT(0);
        }
        WM_NCLBUTTONUP => {
            set_hover("hover");
            with_app(|app| {
                if let Some(w) = app.get_window("main") {
                    toggle_maximize(&w);
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

pub fn toggle_maximize(window: &Window) {
    let _ = if window.is_maximized().unwrap_or(false) {
        window.unmaximize()
    } else {
        window.maximize()
    };
}

/// The menu behind Alt+Space and a right click on the title bar. Must run on the main thread.
pub fn system_menu(window: &Window, at: PhysicalPosition<i32>) {
    let Ok(hwnd) = window.hwnd() else { return };
    let maximized = window.is_maximized().unwrap_or(false);
    unsafe {
        let menu: HMENU = GetSystemMenu(hwnd, false);
        if menu.is_invalid() {
            return;
        }
        for (command, enabled) in [
            (SC_RESTORE, maximized),
            (SC_MOVE, !maximized),
            (SC_SIZE, !maximized),
            (SC_MAXIMIZE, !maximized),
            (SC_MINIMIZE, true),
        ] {
            let state = if enabled { MF_ENABLED } else { MF_GRAYED };
            let _ = EnableMenuItem(menu, command, MF_BYCOMMAND | state);
        }
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        if choice.0 != 0 {
            let _ = PostMessageW(
                Some(hwnd),
                WM_SYSCOMMAND,
                WPARAM(choice.0 as usize),
                LPARAM(0),
            );
        }
    }
}
