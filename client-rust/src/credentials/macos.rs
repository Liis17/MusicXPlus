use crate::auth::{Error, Session};
use security_framework::passwords::{
    PasswordOptions, delete_generic_password, generic_password, set_generic_password,
};
use security_framework_sys::base::errSecItemNotFound;

const SERVICE: &str = "Liis17.MusicXPlus";

#[cfg(not(test))]
fn account() -> String {
    "VKQR".into()
}

#[cfg(test)]
fn account() -> String {
    format!("Test/{}", super::tests::record_id())
}

pub fn load() -> Result<Option<Session>, Error> {
    match generic_password(PasswordOptions::new_generic_password(SERVICE, &account())) {
        Ok(blob) => serde_json::from_slice(&blob)
            .map(Some)
            .map_err(|_| Error::Invalid),
        Err(e) if e.code() == errSecItemNotFound => Ok(None),
        Err(_) => Err(Error::Invalid),
    }
}

pub fn save(session: &Session) -> Result<(), Error> {
    let blob = serde_json::to_vec(session).map_err(|_| Error::Invalid)?;
    set_generic_password(SERVICE, &account(), &blob).map_err(|_| Error::Invalid)
}

pub fn clear() -> Result<(), Error> {
    match delete_generic_password(SERVICE, &account()) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == errSecItemNotFound => Ok(()),
        Err(_) => Err(Error::Invalid),
    }
}
