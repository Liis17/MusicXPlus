use crate::auth::{Error, Session};
use windows::{
    Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*},
    core::{HSTRING, PWSTR},
};

// A QR confirmation is provisional until the account returned by users.get
// has been checked. Keep the previous Windows entry intact in the meantime.
pub enum LoginSession {
    Empty,
    Restored { session: Session, migrated: bool },
    Pending(Session),
    Active(Session),
    Rejected(crate::library::Error),
}

#[derive(Debug, PartialEq)]
pub enum Recovery {
    CheckNewer,
    RequestQr,
    ShowError,
}

impl LoginSession {
    pub fn restored(mut session: Session) -> Self {
        let migrated = session.device_id.is_none();
        session
            .device_id
            .get_or_insert_with(|| format!("{:016x}", fastrand::u64(..)));
        Self::Restored { session, migrated }
    }

    pub fn current(&self) -> Option<&Session> {
        match self {
            Self::Restored { session: s, .. } | Self::Pending(s) | Self::Active(s) => Some(s),
            Self::Empty | Self::Rejected(_) => None,
        }
    }

    // Return true only if the verified session needs to be written to Windows.
    pub fn confirm(&mut self, user_id: u64) -> bool {
        let (session, changed) = match self {
            Self::Restored { session, migrated } => (session, *migrated),
            Self::Pending(session) => (session, true),
            _ => return false,
        };
        let needs_save = changed || session.user_id.is_none();
        session.user_id = Some(user_id);
        *self = Self::Active(session.clone());
        needs_save
    }

    pub fn recover(&mut self, error: crate::library::Error, saved: Option<Session>) -> Recovery {
        if !error.rejects_session() {
            return Recovery::ShowError;
        }
        // A second instance may have completed sign-in while this one was
        // starting. Only retry a different credential for the same account once.
        if let (Self::Restored { session: old, .. }, Some(new)) = (&*self, saved)
            && old.user_id.is_some()
            && old.user_id == new.user_id
            && new.access_token != old.access_token
        {
            *self = Self::Active(new);
            return Recovery::CheckNewer;
        }
        let pending = matches!(self, Self::Pending(_));
        *self = Self::Rejected(error);
        if pending {
            Recovery::ShowError
        } else {
            Recovery::RequestQr
        }
    }
}

#[cfg(not(test))]
fn target() -> HSTRING {
    HSTRING::from("MusicX+/VKQR")
}

// Even an integration test must never touch the user's actual sign-in.
#[cfg(test)]
fn target() -> HSTRING {
    HSTRING::from(format!("MusicX+/Test/{}", tests::record_id()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Error as ApiError;

    fn sample(id: u64, token: &str) -> Session {
        Session {
            access_token: token.into(),
            user_id: Some(id),
            device_id: Some("test-device".into()),
            renewal: None,
        }
    }

    #[test]
    fn transient_errors_keep_the_session_and_do_not_request_a_qr() {
        let mut state = LoginSession::restored(sample(42, "saved"));
        for error in [
            ApiError::Timeout,
            ApiError::Unavailable,
            ApiError::Vk(1114),
            ApiError::Http(503),
        ] {
            assert_eq!(state.recover(error, None), Recovery::ShowError);
            assert!(state.current().is_some());
        }
        assert!(!state.confirm(42));
    }

    #[test]
    fn legacy_device_is_only_saved_after_profile_confirmation() {
        let mut old = sample(42, "saved");
        old.device_id = None;
        let mut state = LoginSession::restored(old);
        let device = state.current().unwrap().device_id.clone().unwrap();
        assert_eq!(state.recover(ApiError::Timeout, None), Recovery::ShowError);
        assert!(state.confirm(42));
        assert_eq!(state.current().unwrap().device_id.as_ref(), Some(&device));
        assert!(!state.confirm(42));
    }

    #[test]
    fn only_a_changed_session_for_the_same_account_is_retried_once() {
        for saved in [None, Some(sample(42, "old")), Some(sample(43, "different"))] {
            let mut state = LoginSession::restored(sample(42, "old"));
            assert_eq!(
                state.recover(ApiError::ExpiredToken, saved),
                Recovery::RequestQr
            );
            assert!(state.current().is_none());
        }
        let mut state = LoginSession::restored(sample(42, "old"));
        assert_eq!(
            state.recover(ApiError::InvalidToken, Some(sample(42, "new"))),
            Recovery::CheckNewer
        );
        assert!(state.current().unwrap().access_token == "new");
        assert_eq!(
            state.recover(ApiError::InvalidToken, Some(sample(42, "third"))),
            Recovery::RequestQr
        );
    }

    #[test]
    fn rejected_qr_does_not_loop_and_only_a_verified_login_is_saved() {
        let mut state = LoginSession::Pending(sample(42, "unverified"));
        assert_eq!(
            state.recover(ApiError::InvalidToken, None),
            Recovery::ShowError
        );
        assert!(state.current().is_none());
        let mut session = sample(42, "confirmed");
        session.user_id = None;
        let mut state = LoginSession::Pending(session);
        assert!(state.confirm(42));
        assert_eq!(state.current().unwrap().user_id, Some(42));
        assert!(!state.confirm(42));
    }

    const TEST_ID: &str = "MUSICX_TEST_CREDENTIAL_ID";
    pub(super) fn record_id() -> u64 {
        static ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        *ID.get_or_init(|| match std::env::var(TEST_ID) {
            Ok(id) => id.parse().unwrap(),
            Err(_) => fastrand::u64(..),
        })
    }

    #[test]
    #[ignore = "Uses a temporary test entry in Windows Credential Manager"]
    fn windows_session_survives_restart() {
        if std::env::var_os(TEST_ID).is_some() {
            let session = load().unwrap().unwrap();
            assert!(session.access_token == "verified" && session.user_id == Some(42));
            assert!(session.device_id.as_deref() == Some("test-device"));
            return;
        }
        assert!(load().unwrap().is_none());
        let mut pending = LoginSession::Pending(sample(42, "verified"));
        assert!(pending.confirm(42));
        save(pending.current().unwrap()).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env(TEST_ID, record_id().to_string())
            .args([
                "--ignored",
                "--exact",
                "credentials::tests::windows_session_survives_restart",
            ])
            .output();
        clear().unwrap();
        assert!(load().unwrap().is_none());
        let result = result.unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed")
        );
    }
}
