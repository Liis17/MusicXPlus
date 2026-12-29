use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT},
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                IsWindowVisible, LoadIconW, RegisterWindowMessageW, SW_HIDE, SW_SHOW,
                SetForegroundWindow, ShowWindow, WM_APP, WM_CLOSE, WM_LBUTTONUP, WM_NCDESTROY,
            },
        },
    },
    core::{PCWSTR, w},
};

const TRAY_CLICK: u32 = WM_APP + 1;

pub fn install(window: &gpui::Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(raw.hwnd.get() as _);
    // The subclass runs on the GPUI window thread and retains no Rust references.
    unsafe {
        let recreated = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SetWindowSubclass(hwnd, Some(messages), 1, recreated as usize);
    }
}

fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn add(hwnd: HWND) -> windows::core::Result<()> {
    let mut data = icon(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY_CLICK;
    for (dst, unit) in data.szTip.iter_mut().zip("MusicX+".encode_utf16()) {
        *dst = unit;
    }
    unsafe {
        data.hIcon = LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1 as _))?;
        Shell_NotifyIconW(NIM_ADD, &data).ok()
    }
}

pub static CLOSE_TO_TRAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

unsafe extern "system" fn messages(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    recreated: usize,
) -> LRESULT {
    // Only hide after Explorer accepts the icon, so the window stays reachable.
    unsafe {
        match msg {
            WM_CLOSE
                if CLOSE_TO_TRAY.load(std::sync::atomic::Ordering::Relaxed)
                    && GetKeyState(VK_SHIFT.0 as i32) >= 0
                    && add(hwnd).is_ok() =>
            {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
            TRAY_CLICK if lp.0 as u32 == WM_LBUTTONUP => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
                let _ = RemoveWindowSubclass(hwnd, Some(messages), id);
            }
            _ if msg != 0 && msg as usize == recreated && !IsWindowVisible(hwnd).as_bool() => {
                if add(hwnd).is_err() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
