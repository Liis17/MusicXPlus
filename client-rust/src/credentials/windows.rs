use crate::auth::{Error, Session};
use windows::{
    Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*},
    core::{HSTRING, PWSTR},
};

#[cfg(not(test))]
fn target() -> HSTRING {
    HSTRING::from("MusicX+/VKQR")
}

// Even an integration test must never touch the user's actual sign-in.
#[cfg(test)]
fn target() -> HSTRING {
    HSTRING::from(format!("MusicX+/Test/{}", super::tests::record_id()))
}

pub fn load() -> Result<Option<Session>, Error> {
    let mut ptr = std::ptr::null_mut();
    // CredReadW owns both the structure and its blob until CredFree.
    unsafe {
        if let Err(e) = CredReadW(&target(), CRED_TYPE_GENERIC, None, &mut ptr) {
            return if e.code() == ERROR_NOT_FOUND.to_hresult() {
                Ok(None)
            } else {
                Err(Error::Invalid)
            };
        }
        let cred = &*ptr;
        let result = if cred.CredentialBlob.is_null() {
            Err(Error::Invalid)
        } else {
            let blob =
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            serde_json::from_slice(blob)
                .map(Some)
                .map_err(|_| Error::Invalid)
        };
        CredFree(ptr.cast());
        result
    }
}

pub fn save(session: &Session) -> Result<(), Error> {
    let name = target();
    let mut blob = serde_json::to_vec(session).map_err(|_| Error::Invalid)?;
    if blob.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        // The sign-in itself matters more than the means to renew it.
        if session.exchange_token.is_some() {
            return save(&Session {
                exchange_token: None,
                ..session.clone()
            });
        }
        return Err(Error::Invalid);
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
    unsafe { CredWriteW(&cred, 0) }.map_err(|_| Error::Invalid)
}

pub fn clear() -> Result<(), Error> {
    match unsafe { CredDeleteW(&target(), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(_) => Err(Error::Invalid),
    }
}
