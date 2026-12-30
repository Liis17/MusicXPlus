use std::sync::OnceLock;
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, HWND_BROADCAST, PostMessageW,
            RegisterWindowMessageW,
        },
    },
    core::w,
};

// Asks the running copy to show its window.
pub fn show_message() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Liis17.MusicXPlus.Show")) })
}

// Return false if another copy already runs for this user.
pub fn claim() -> bool {
    unsafe {
        // Windows releases the name when the process ends, even after a crash.
        let mutex = CreateMutexW(None, false, w!(r"Local\Liis17.MusicXPlus"));
        mutex.is_err() || GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn show_running() {
    unsafe {
        // Only the process the user has just started may pass on the foreground.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = PostMessageW(Some(HWND_BROADCAST), show_message(), WPARAM(0), LPARAM(0));
    }
}
