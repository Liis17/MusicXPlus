use crate::Language;
use async_channel::Sender;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicU8, Ordering},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT},
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETFOCUS, NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIcon, CreatePopupMenu, GetCursorPos, GetSystemMetrics, HICON,
                HMENU, IsIconic, IsWindowVisible, LoadIconW, MF_STRING, PostMessageW,
                RegisterWindowMessageW, SM_CXSMICON, SW_HIDE, SW_RESTORE, SW_SHOW,
                SetForegroundWindow, ShowWindow, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
                WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
            },
        },
    },
    core::{HSTRING, Owned, PCWSTR, w},
};

const TRAY_CLICK: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
const RESTORE: usize = 1;
const CLOSE: usize = 2;

thread_local! {
    pub static MENU_LANGUAGE: Cell<Language> = const { Cell::new(Language::Russian) };
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    // GPUI has to show a window that was created hidden, it applies the saved size then.
    static FIRST_SHOW: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum IconStyle {
    #[default]
    Color,
    White,
    Black,
}

impl IconStyle {
    pub const ALL: [Self; 3] = [Self::Color, Self::White, Self::Black];

    pub fn apply(self) {
        ICON_STYLE.store(self as u8, Ordering::Relaxed);
        if let Some(hwnd) = WINDOW.get() {
            let _ = put(hwnd);
        }
    }
}

static ICON_STYLE: AtomicU8 = AtomicU8::new(IconStyle::Color as u8);

pub fn hwnd(window: &gpui::Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return None;
    };
    Some(HWND(raw.hwnd.get() as _))
}

pub fn hidden(window: &gpui::Window) -> bool {
    hwnd(window)
        .is_some_and(|hwnd| unsafe { IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() })
}

// Return false if Explorer rejected the icon and the window has to be shown at once.
pub fn start_hidden(window: &gpui::Window, show: Sender<()>) -> bool {
    let added = hwnd(window).is_some_and(|hwnd| put(hwnd).is_ok());
    if added {
        FIRST_SHOW.set(Some(show));
    }
    added
}

pub fn install(window: &gpui::Window, language: Language) {
    MENU_LANGUAGE.set(language);
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    // The subclass runs on the GPUI window thread and retains no Rust references.
    unsafe {
        let recreated = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SetWindowSubclass(hwnd, Some(messages), 1, recreated as usize);
    }
    WINDOW.set(Some(hwnd));
    let _ = put(hwnd);
}

// Quitting ends the process before the window gets WM_NCDESTROY.
pub fn remove() {
    if let Some(hwnd) = WINDOW.take() {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
        }
    }
}

fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    }
}

// One color for a light or a dark taskbar. The shades of blue become opacity,
// otherwise the fold of the logo would disappear.
fn flat_icon(shade: u8) -> Option<Owned<HICON>> {
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let mut image = image::load_from_memory(include_bytes!("../musicx.ico"))
        .ok()?
        .into_rgba8();
    for pixel in image.pixels_mut() {
        let light = ((f32::from(pixel[1]) - 86.) / 77.).clamp(0., 1.);
        let alpha = (f32::from(pixel[3]) * (0.5 + 0.5 * light)) as u8;
        pixel.0 = [shade, shade, shade, alpha];
    }
    let filter = image::imageops::FilterType::Lanczos3;
    let image = image::imageops::resize(&image, side as u32, side as u32, filter);
    let alpha: Vec<u8> = image.pixels().map(|pixel| pixel[3]).collect();
    create_icon(side, shade, &alpha)
}

pub fn create_icon(side: i32, shade: u8, alpha: &[u8]) -> Option<Owned<HICON>> {
    let pixels: Vec<u8> = alpha
        .iter()
        .flat_map(|alpha| [shade, shade, shade, *alpha])
        .collect();
    let mask = vec![0u8; (side as usize).div_ceil(16) * 2 * side as usize];
    unsafe {
        CreateIcon(None, side, side, 1, 32, mask.as_ptr(), pixels.as_ptr())
            .ok()
            .map(|icon| Owned::new(icon))
    }
}

// Add the icon or redraw the existing one. Explorer forgets it after a restart.
fn put(hwnd: HWND) -> windows::core::Result<()> {
    let mut data = icon(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY_CLICK;
    for (dst, unit) in data.szTip.iter_mut().zip("MusicX+".encode_utf16()) {
        *dst = unit;
    }
    // Explorer copies the icon, so the owned one can be freed afterwards.
    let flat = match ICON_STYLE.load(Ordering::Relaxed) {
        style if style == IconStyle::White as u8 => flat_icon(0xff),
        style if style == IconStyle::Black as u8 => flat_icon(0),
        _ => None,
    };
    unsafe {
        data.hIcon = match &flat {
            Some(icon) => **icon,
            None => LoadIconW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1 as _))?,
        };
        if Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() {
            return Ok(());
        }
        Shell_NotifyIconW(NIM_ADD, &data).ok()
    }
}

fn restore(hwnd: HWND) {
    unsafe {
        if let Some(show) = FIRST_SHOW.take() {
            let _ = show.try_send(());
            return;
        }
        let show = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, show);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn create_menu(language: Language) -> windows::core::Result<Owned<HMENU>> {
    let text = language.strings();
    unsafe {
        let menu = Owned::new(CreatePopupMenu()?);
        AppendMenuW(*menu, MF_STRING, RESTORE, &HSTRING::from(text.show_window))?;
        AppendMenuW(*menu, MF_STRING, CLOSE, &HSTRING::from(text.close_window))?;
        Ok(menu)
    }
}

fn show_menu(hwnd: HWND) -> windows::core::Result<()> {
    let menu = create_menu(MENU_LANGUAGE.get())?;
    let mut pos = POINT::default();
    unsafe {
        GetCursorPos(&mut pos)?;
        // Let outside clicks dismiss the menu and allow it to reopen immediately.
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            *menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY | TPM_BOTTOMALIGN | TPM_RIGHTALIGN,
            pos.x,
            pos.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        match command.0 as usize {
            RESTORE => restore(hwnd),
            // The marker closes a visible window too instead of hiding it.
            CLOSE => PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(CLOSE), LPARAM(0))?,
            _ => {
                let _ = Shell_NotifyIconW(NIM_SETFOCUS, &icon(hwnd));
            }
        }
        Ok(())
    }
}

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
                if wp.0 != CLOSE
                    && IsWindowVisible(hwnd).as_bool()
                    && crate::desktop::HIDE_ON_CLOSE.load(Ordering::Relaxed)
                    && GetKeyState(VK_SHIFT.0 as i32) >= 0
                    && put(hwnd).is_ok() =>
            {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
            TRAY_CLICK if wp.0 == ICON_ID as usize => {
                match lp.0 as u32 {
                    WM_LBUTTONUP => restore(hwnd),
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        let _ = show_menu(hwnd);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            _ if msg != 0 && msg == crate::instance::show_message() => {
                restore(hwnd);
                return LRESULT(0);
            }
            WM_NCDESTROY => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
                let _ = RemoveWindowSubclass(hwnd, Some(messages), id);
            }
            _ if msg != 0
                && msg as usize == recreated
                && put(hwnd).is_err()
                && !IsWindowVisible(hwnd).as_bool() =>
            {
                restore(hwnd);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMenuItemCount, GetMenuItemID, GetMenuStringW, MF_BYPOSITION,
    };

    #[test]
    fn flat_icons_can_be_created() {
        assert!(flat_icon(0xff).is_some() && flat_icon(0).is_some());
    }

    #[test]
    fn native_menu_pairs_localized_labels_with_the_right_commands() {
        for (language, labels) in [
            (Language::Russian, ["Развернуть", "Закрыть"]),
            (Language::English, ["Restore", "Close"]),
        ] {
            let menu = create_menu(language).unwrap();
            unsafe {
                assert_eq!(GetMenuItemCount(Some(*menu)), 2);
                for (index, command) in [RESTORE, CLOSE].into_iter().enumerate() {
                    assert_eq!(GetMenuItemID(*menu, index as i32), command as u32);
                    let mut text = [0; 32];
                    let count = GetMenuStringW(*menu, index as u32, Some(&mut text), MF_BYPOSITION);
                    assert_eq!(
                        String::from_utf16(&text[..count as usize]).unwrap(),
                        labels[index]
                    );
                }
            }
        }
    }
}
