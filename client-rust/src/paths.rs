use std::path::PathBuf;

pub fn data() -> Option<PathBuf> {
    #[cfg(windows)]
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    #[cfg(target_os = "macos")]
    let root = std::env::home_dir()?.join("Library/Application Support");
    Some(root.join("MusicXPlus"))
}

pub fn media() -> Option<PathBuf> {
    #[cfg(windows)]
    return Some(std::env::current_exe().ok()?.parent()?.join(".temp"));
    #[cfg(target_os = "macos")]
    Some(std::env::home_dir()?.join("Library/Caches/MusicXPlus"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_data_is_outside_the_media_cache() {
        let data = data().unwrap();
        let media = media().unwrap();
        assert!(data.is_absolute() && media.is_absolute());
        assert!(!data.starts_with(&media) && !media.starts_with(&data));
        #[cfg(windows)]
        {
            assert_eq!(
                data,
                PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("MusicXPlus")
            );
            assert_eq!(
                media,
                std::env::current_exe()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .join(".temp")
            );
        }
        #[cfg(target_os = "macos")]
        {
            assert!(data.ends_with("Library/Application Support/MusicXPlus"));
            assert!(media.ends_with("Library/Caches/MusicXPlus"));
        }
    }
}
