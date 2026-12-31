use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM},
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

// Return false if another copy already runs for this user. After an update the previous
// version gets time to close.
pub fn claim(wait: bool) -> bool {
    let start = Instant::now();
    loop {
        unsafe {
            // Windows releases the name when the process ends, even after a crash.
            let Ok(mutex) = CreateMutexW(None, false, w!(r"Local\Liis17.MusicXPlus")) else {
                return true;
            };
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true;
            }
            // An open handle would keep the name taken.
            let _ = CloseHandle(mutex);
        }
        if !wait || start.elapsed() > Duration::from_secs(15) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn show_running() {
    unsafe {
        // Only the process the user has just started may pass on the foreground.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = PostMessageW(Some(HWND_BROADCAST), show_message(), WPARAM(0), LPARAM(0));
    }
}
