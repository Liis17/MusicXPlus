use crate::auth::{Error, Saved};
use windows::{
    Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*},
    core::{HSTRING, PWSTR},
};

fn target(app: u64) -> HSTRING {
    HSTRING::from(format!("MusicX+/VKID/{app}"))
}

pub fn load(app: u64) -> Result<Option<Saved>, Error> {
    let mut ptr = std::ptr::null_mut();
    // CredReadW owns both the structure and its blob until CredFree.
    unsafe {
        if let Err(e) = CredReadW(&target(app), CRED_TYPE_GENERIC, None, &mut ptr) {
            return if e.code() == ERROR_NOT_FOUND.to_hresult() {
                Ok(None)
            } else {
                Err(Error::Storage)
            };
        }
        let cred = &*ptr;
        let result = if cred.CredentialBlob.is_null() {
            Err(Error::Storage)
        } else {
            let blob =
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            serde_json::from_slice(blob)
                .map(Some)
                .map_err(|_| Error::Storage)
        };
        CredFree(ptr.cast());
        result
    }
}

pub fn save(app: u64, saved: &Saved) -> Result<(), Error> {
    let name = target(app);
    let mut blob = serde_json::to_vec(saved).map_err(|_| Error::Storage)?;
    if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(Error::Storage);
    }
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr().cast_mut()),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        ..Default::default()
    };
    // Both buffers outlive this synchronous call.
    unsafe { CredWriteW(&cred, 0) }.map_err(|_| Error::Storage)
}

pub fn clear(app: u64) -> Result<(), Error> {
    match unsafe { CredDeleteW(&target(app), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(_) => Err(Error::Storage),
    }
}
