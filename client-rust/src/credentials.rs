use crate::auth::Session;

#[cfg_attr(windows, path = "credentials/windows.rs")]
#[cfg_attr(target_os = "macos", path = "credentials/macos.rs")]
mod store;
pub use store::{clear, load, save};

// A QR confirmation is provisional until the account returned by users.get
// has been checked. Keep the previous saved entry intact in the meantime.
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

    // Return true only if the verified session needs to be saved.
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

    // A request that outlived a sign-out must not bring the session back.
    // Return true only if the session changed.
    pub fn renew(&mut self, updated: &Session) -> bool {
        let Some(current) = self.current() else {
            return false;
        };
        if current.user_id != updated.user_id || current.access_token == updated.access_token {
            return false;
        }
        *self = match self {
            Self::Pending(_) => Self::Pending(updated.clone()),
            _ => Self::Active(updated.clone()),
        };
        true
    }

    // The token belongs to the session it was requested for.
    pub fn attach(&mut self, access_token: &str, exchange_token: String) -> bool {
        match self {
            Self::Active(session) if session.access_token == access_token => {
                session.exchange_token = Some(exchange_token);
                true
            }
            _ => false,
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Error as ApiError;

    fn sample(id: u64, token: &str) -> Session {
        Session {
            access_token: token.into(),
            user_id: Some(id),
            device_id: Some("test-device".into()),
            exchange_token: None,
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
    fn late_renewals_do_not_undo_a_sign_out_or_replace_a_newer_session() {
        let mut empty = LoginSession::Empty;
        assert!(!empty.renew(&sample(42, "new")));
        assert!(empty.current().is_none());
        assert!(!empty.attach("new", "spare".into()));

        let mut state = LoginSession::Active(sample(42, "old"));
        assert!(!state.renew(&sample(43, "foreign")));
        assert!(state.renew(&sample(42, "new")));
        assert!(!state.attach("old", "stale".into()));
        assert!(state.attach("new", "spare".into()));
        // A second request that met the same expiry reports the same token.
        assert!(!state.renew(&sample(42, "new")));
        assert_eq!(
            state.current().unwrap().exchange_token.as_deref(),
            Some("spare")
        );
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
    #[ignore = "Uses a temporary entry in the system credential store"]
    fn session_survives_restart() {
        if std::env::var_os(TEST_ID).is_some() {
            let session = load().unwrap().unwrap();
            assert!(session.access_token == "verified" && session.user_id == Some(42));
            assert!(session.device_id.as_deref() == Some("test-device"));
            return;
        }
        assert!(load().unwrap().is_none());
        save(&sample(42, "old")).unwrap();
        let mut pending = LoginSession::Pending(sample(42, "verified"));
        assert!(pending.confirm(42));
        save(pending.current().unwrap()).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env(TEST_ID, record_id().to_string())
            .args([
                "--ignored",
                "--exact",
                "credentials::tests::session_survives_restart",
            ])
            .output();
        clear().unwrap();
        clear().unwrap();
        assert!(load().unwrap().is_none());
        let result = result.unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed")
        );
    }
}
