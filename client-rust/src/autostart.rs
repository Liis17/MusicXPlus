use windows::{
    Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*},
    core::{HSTRING, Result, w},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const TRAY: &str = "--tray";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Autostart {
    #[default]
    Off,
    Window,
    Tray,
}

impl Autostart {
    pub const ALL: [Self; 3] = [Self::Off, Self::Window, Self::Tray];

    // Windows itself is the storage, so the choice cannot disagree with it.
    pub fn load() -> Self {
        let Some(saved) = read(RUN) else {
            return Self::Off;
        };
        let mode = if saved.ends_with(TRAY) {
            Self::Tray
        } else {
            Self::Window
        };
        // Follow the application when it was moved.
        if mode.command().is_some_and(|command| command != saved) {
            let _ = mode.save();
        }
        mode
    }

    pub fn save(self) -> Result<()> {
        write(RUN, self.command())
    }

    fn command(self) -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        match self {
            Self::Off => None,
            Self::Window => Some(format!("\"{}\"", exe.display())),
            Self::Tray => Some(format!("\"{}\" {TRAY}", exe.display())),
        }
    }
}

pub fn starts_in_tray() -> bool {
    std::env::args().any(|arg| arg == TRAY)
}

fn read(key: &str) -> Option<String> {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            w!("MusicX+"),
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let end = value.iter().position(|c| *c == 0)?;
    String::from_utf16(&value[..end]).ok()
}

fn write(key: &str, command: Option<String>) -> Result<()> {
    let key = HSTRING::from(key);
    let name = w!("MusicX+");
    let status = match command {
        Some(command) => {
            let value: Vec<_> = command.encode_utf16().chain([0]).collect();
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    name,
                    REG_SZ.0,
                    Some(value.as_ptr().cast()),
                    size_of_val(value.as_slice()) as u32,
                )
            }
        }
        None => match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, name) } {
            ERROR_FILE_NOT_FOUND => return Ok(()),
            status => status,
        },
    };
    status.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_written_replaced_and_removed() {
        // Never touch the real startup entry of the user.
        let key = format!(r"Software\MusicXPlusTest-{:016x}", fastrand::u64(..));
        assert_eq!(read(&key), None);
        write(&key, None).unwrap();
        for mode in [Autostart::Window, Autostart::Tray] {
            write(&key, mode.command()).unwrap();
            let saved = read(&key).unwrap();
            assert!(saved.starts_with('"'));
            assert_eq!(saved.ends_with(TRAY), mode == Autostart::Tray);
        }
        write(&key, Autostart::Off.command()).unwrap();
        assert_eq!(read(&key), None);
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key)) }
            .ok()
            .unwrap();
    }
}
