use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        System::Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
            StructuredStorage::PROPVARIANT,
        },
        UI::Shell::{IShellLinkW, PropertiesSystem::IPropertyStore, ShellLink},
    },
    core::{HSTRING, Interface, Result},
};

const ID: &str = "Liis17.MusicXPlus";

// Windows takes the name and icon in its media controls from the Start menu shortcut
// with the same AppUserModelID as the process.
pub fn register(cx: &gpui::App) {
    cx.set_app_identity(ID, "MusicX+");
    let (Some(roaming), Ok(exe)) = (std::env::var_os("APPDATA"), std::env::current_exe()) else {
        return;
    };
    let link = PathBuf::from(roaming).join(r"Microsoft\Windows\Start Menu\Programs\MusicX+.lnk");
    // Rewrite it only when the application was moved.
    if !target(&link).is_ok_and(|path| path == exe) {
        let _ = create(&link, &exe);
    }
}

fn target(link: &Path) -> Result<PathBuf> {
    let mut path = [0; 1024];
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link), STGM_READ)?;
        shell.GetPath(&mut path, std::ptr::null_mut(), 0)?;
    }
    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    Ok(HSTRING::from_wide(&path[..end]).to_os_string().into())
}

fn create(link: &Path, exe: &Path) -> Result<()> {
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(exe))?;
        let store: IPropertyStore = shell.cast()?;
        store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(ID))?;
        store.Commit()?;
        shell
            .cast::<IPersistFile>()?
            .Save(&HSTRING::from(link), true)
    }
}
