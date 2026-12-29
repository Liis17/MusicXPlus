use crate::{auth::Session, library::Error};
use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    io::Read,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const CLIENT_ID: u64 = 55005249;

#[derive(Clone, Serialize, Deserialize)]
pub struct Grant {
    pub user_id: u64,
    refresh_token: String,
    device_id: String,
    expires_at: Option<u64>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

// A zero lifetime gives us no useful deadline. Keep the issued pair and let
// an actual authorization error trigger one refresh instead of a startup loop.
fn deadline(ttl: u64) -> Option<u64> {
    (ttl > 0).then(|| now().saturating_add(ttl))
}

fn field(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| !v.trim().is_empty())
}

impl Grant {
    pub fn from_login(payload: &Value) -> Option<Self> {
        // Never mix another application's QR session or a locally generated
        // device identifier with a VK ID grant issued for MusicX+.
        if number(payload.get("client_id").or_else(|| payload.get("app_id"))?)? != CLIENT_ID {
            return None;
        }
        Some(Self {
            user_id: number(&payload["user_id"]).filter(|id| *id != 0)?,
            refresh_token: field(&payload["refresh_token"])?.into(),
            device_id: field(&payload["device_id"])?.into(),
            expires_at: number(&payload["expires_in"]).and_then(deadline),
        })
    }

    fn rotate(&self, body: &Value, state: &str) -> Result<(String, Self), Error> {
        if body["state"].as_str() != Some(state) || number(&body["user_id"]) != Some(self.user_id) {
            return Err(Error::InvalidResponse);
        }
        let ttl = number(&body["expires_in"]).ok_or(Error::InvalidResponse)?;
        let next = Self {
            refresh_token: field(&body["refresh_token"])
                .ok_or(Error::InvalidResponse)?
                .into(),
            expires_at: deadline(ttl),
            ..self.clone()
        };
        Ok((
            field(&body["access_token"])
                .ok_or(Error::InvalidResponse)?
                .into(),
            next,
        ))
    }
}

fn renew(session: Session) -> Result<Session, Error> {
    exchange(session, "https://id.vk.ru/oauth2/auth")
}

fn exchange(mut session: Session, endpoint: &str) -> Result<Session, Error> {
    let grant = session.renewal.as_ref().ok_or(Error::InvalidToken)?;
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| Error::Unavailable)?;
    let state = format!("{:032x}", u128::from_be_bytes(random));
    let response = Client::builder()
        .timeout(Duration::from_secs(12))
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map_err(|_| Error::Unavailable)?
        .post(endpoint)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", &CLIENT_ID.to_string()),
            ("device_id", grant.device_id.as_str()),
            ("refresh_token", grant.refresh_token.as_str()),
            ("state", state.as_str()),
        ])
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                Error::Timeout
            } else {
                Error::Unavailable
            }
        })?;
    let status = response.status();
    if !status.is_success() && status.as_u16() != 400 {
        return Err(Error::Http(status.as_u16()));
    }
    let body: Value =
        serde_json::from_reader(response.take(1024 * 1024)).map_err(|_| Error::InvalidResponse)?;
    if matches!(
        body["error"].as_str(),
        Some("invalid_grant" | "invalid_refresh_token")
    ) {
        return Err(Error::InvalidToken);
    }
    if !status.is_success() || body.get("error").is_some() {
        return Err(Error::InvalidResponse);
    }
    let (token, next) = grant.rotate(&body, &state)?;
    session.access_token = token;
    session.renewal = Some(next);
    Ok(session)
}

pub async fn execute<T: Send + 'static>(
    session: Session,
    request: impl Fn(&Session) -> Result<T, Error> + Clone + Send + 'static,
    save: impl FnOnce(&Session) -> Result<(), Error>,
) -> Result<T, Error> {
    execute_with(session, request, save, renew).await
}

async fn execute_with<T: Send + 'static>(
    session: Session,
    request: impl Fn(&Session) -> Result<T, Error> + Clone + Send + 'static,
    save: impl FnOnce(&Session) -> Result<(), Error>,
    refresh: impl FnOnce(Session) -> Result<Session, Error> + Send + 'static,
) -> Result<T, Error> {
    let grant = session
        .renewal
        .as_ref()
        .filter(|g| Some(g.user_id) == session.user_id);
    let expired = grant.and_then(|g| g.expires_at).is_some_and(|t| t <= now());
    if !expired {
        let attempt = request.clone();
        let current = session.clone();
        let result = smol::unblock(move || attempt(&current)).await;
        if grant.is_none() || !matches!(result, Err(e) if e.rejects_session()) {
            return result;
        }
    }
    let updated = smol::unblock(move || refresh(session)).await?;
    // Save the rotated credential before the retry, even if the retry times out.
    save(&updated)?;
    smol::unblock(move || request(&updated)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    fn session() -> Session {
        let mut session: Session = serde_json::from_value(json!({
            "user_id":42,"access_token":"old","device_id":"local"
        }))
        .unwrap();
        session.renewal = Grant::from_login(&json!({
            "client_id":CLIENT_ID,"user_id":"42","refresh_token":"before","device_id":"issued","expires_in":3600
        }));
        session
    }

    #[test]
    fn rotation_is_saved_before_failed_retry_and_survives_restart() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/auth", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut headers).unwrap() > 0);
            }
            assert!(headers.starts_with("POST /auth HTTP/"));
            let len = headers
                .to_lowercase()
                .lines()
                .find_map(|l| {
                    l.strip_prefix("content-length: ")
                        .map(|v| v.parse::<usize>().unwrap())
                })
                .unwrap();
            let mut data = vec![0; len];
            reader.read_exact(&mut data).unwrap();
            let form = String::from_utf8(data).unwrap();
            assert!(
                form.contains("grant_type=refresh_token")
                    && form.contains("device_id=issued")
                    && form.contains("refresh_token=before")
            );
            let state = form
                .split('&')
                .find_map(|v| v.strip_prefix("state="))
                .unwrap();
            assert_eq!(state.len(), 32);
            let reply=json!({"state":state,"user_id":42,"access_token":"new","refresh_token":"after","expires_in":300}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            )
            .unwrap();
        });
        let mut stored = Vec::new();
        let result = smol::block_on(execute_with(
            session(),
            |s| {
                if s.access_token == "old" {
                    Err::<(), _>(Error::ExpiredToken)
                } else {
                    Err(Error::Timeout)
                }
            },
            |s| {
                stored = serde_json::to_vec(s).unwrap();
                Ok(())
            },
            move |s| exchange(s, &url),
        ));
        server.join().unwrap();
        assert_eq!(result, Err(Error::Timeout));
        let restored: Session = serde_json::from_slice(&stored).unwrap();
        assert!(restored.renewal.as_ref().unwrap().refresh_token == "after");
        let result = smol::block_on(execute_with(
            restored,
            |s| Ok(s.access_token == "new"),
            |_| panic!(),
            |_| panic!(),
        ));
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn expired_token_is_replaced_before_first_request_and_only_once() {
        let mut old = session();
        old.renewal.as_mut().unwrap().expires_at = Some(1);
        let result = smol::block_on(execute_with(
            old,
            |s| {
                assert!(s.access_token == "new");
                Err::<(), _>(Error::InvalidToken)
            },
            |_| Ok(()),
            |mut s| {
                s.access_token = "new".into();
                Ok(s)
            },
        ));
        assert_eq!(result, Err(Error::InvalidToken));
    }

    #[test]
    fn zero_lifetime_does_not_discard_a_rotated_pair_or_refresh_on_every_start() {
        let mut s = session();
        let response = json!({"state":"ok", "user_id":42, "access_token":"new",
            "refresh_token":"rotated","expires_in":0});
        let (token, next) = s.renewal.as_ref().unwrap().rotate(&response, "ok").unwrap();
        assert!(next.refresh_token == "rotated");
        s.access_token = token;
        s.renewal = Some(next);
        let result = smol::block_on(execute_with(
            s,
            |current| Ok(current.access_token == "new"),
            |_| panic!(),
            |_| panic!(),
        ));
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn legacy_session_and_transient_failures_do_not_rotate() {
        let old: Session =
            serde_json::from_value(json!({"access_token":"old","user_id":42})).unwrap();
        assert!(old.renewal.is_none());
        for (s, error) in [
            (old, Error::InvalidToken),
            (session(), Error::Timeout),
            (session(), Error::InvalidResponse),
            (session(), Error::Vk(1114)),
        ] {
            let result = smol::block_on(execute_with(
                s,
                move |_| Err::<(), _>(error),
                |_| panic!(),
                |_| panic!(),
            ));
            assert_eq!(result, Err(error));
        }
    }

    #[test]
    fn rejects_foreign_grants_mismatched_responses_and_partial_rotations() {
        assert!(
            Grant::from_login(
                &json!({"client_id":1,"user_id":42,"device_id":"issued","refresh_token":"test"})
            )
            .is_none()
        );
        let grant = session().renewal.unwrap();
        let mut reply = json!({"state":"ok","user_id":42,"access_token":"new","refresh_token":"after","expires_in":300});
        assert!(grant.rotate(&reply, "other").is_err());
        reply["user_id"] = json!(123);
        assert!(grant.rotate(&reply, "ok").is_err());
        reply["user_id"] = json!(42);
        reply["refresh_token"] = json!("");
        assert!(grant.rotate(&reply, "ok").is_err());
    }
}
