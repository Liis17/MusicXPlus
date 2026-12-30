// Renews a sign-in the way Music-M does: an exchange token issued for the live
// session is traded for a new access token once VK rejects the old one.
use crate::{
    auth::{self, Session},
    library::{self, Error},
};
use reqwest::{blocking::Client, redirect::Policy};
use serde_json::Value;
use std::{
    io::Read,
    sync::{Mutex, PoisonError},
    time::Duration,
};

const API: &str = "https://api.vk.ru/method/";

// The rejected access token and the session that replaced it.
type Last = Mutex<Option<(String, Session)>>;
static LAST: Last = Mutex::new(None);

pub fn renewable(error: Error) -> bool {
    error.rejects_session() || error == Error::Vk(1114)
}

fn field(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
}

fn call(
    api: &str,
    method: &str,
    session: &Session,
    params: &[(&str, &str)],
) -> Result<Value, Error> {
    let mut form = vec![("v", auth::API_VERSION), ("lang", "ru")];
    form.extend(session.device_id.as_deref().map(|id| ("device_id", id)));
    form.extend(params);
    let reply = Client::builder()
        .timeout(Duration::from_secs(12))
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map(|client| auth::api_headers(client.post(format!("{api}{method}"))))
        .map_err(|_| Error::Unavailable)?
        .form(&form)
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                Error::Timeout
            } else {
                Error::Unavailable
            }
        })?;
    if !reply.status().is_success() {
        return Err(Error::Http(reply.status().as_u16()));
    }
    let body =
        serde_json::from_reader(reply.take(1024 * 1024)).map_err(|_| Error::InvalidResponse)?;
    library::response(body)
}

// VK issues it only while the access token still works.
pub fn exchange_token(session: &Session) -> Result<String, Error> {
    issue(API, session)
}

fn issue(api: &str, session: &Session) -> Result<String, Error> {
    let body = call(
        api,
        "execute.getUserInfo",
        session,
        &[
            ("access_token", &session.access_token),
            ("func_v", "30"),
            ("androidVersion", "32"),
            ("androidManufacturer", "MusicX+"),
            ("androidModel", "MusicX+"),
            ("needExchangeToken", "1"),
        ],
    )?;
    field(&body["exchange_token"]).ok_or(Error::InvalidResponse)
}

fn trade(api: &str, session: &Session, id: &str, secret: &str) -> Result<Session, Error> {
    let exchange = session
        .exchange_token
        .as_deref()
        .ok_or(Error::InvalidToken)?;
    let body = call(
        api,
        "auth.refreshTokens",
        session,
        &[
            ("exchange_tokens", exchange),
            ("scope", "all"),
            ("initiator", "expired_token"),
            ("active_index", "0"),
            ("api_id", id),
            ("client_id", id),
            ("client_secret", secret),
        ],
    )?;
    let Some(slot) = body["success"].get(0) else {
        // A refused exchange token is reported inside a successful response.
        return Err(match body["errors"][0]["code"].as_u64() {
            Some(5) => Error::InvalidToken,
            Some(code) => Error::Vk(code),
            None => Error::InvalidResponse,
        });
    };
    if session.user_id.is_none() || slot["user_id"].as_u64() != session.user_id {
        return Err(Error::InvalidResponse);
    }
    Ok(Session {
        access_token: field(&slot["access_token"]["token"]).ok_or(Error::InvalidResponse)?,
        ..session.clone()
    })
}

// The player, the library and the catalog can all meet the expiry at once.
// Only the first of them talks to VK, the others take its result.
fn once(
    last: &Last,
    session: &Session,
    refresh: impl FnOnce(&Session) -> Result<Session, Error>,
) -> Result<Session, Error> {
    let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((old, new)) = &*last
        && *old == session.access_token
    {
        return Ok(new.clone());
    }
    let new = refresh(session)?;
    *last = Some((session.access_token.clone(), new.clone()));
    Ok(new)
}

fn refresh(session: &Session) -> Result<Session, Error> {
    let (id, secret) = auth::qr_keys().map_err(|_| Error::InvalidToken)?;
    once(&LAST, session, |s| trade(API, s, &id, &secret))
}

// Returns the reason VK rejected the request when the session cannot be renewed.
pub async fn renew(session: Session, reason: Error) -> Result<Session, Error> {
    renew_with(session, reason, refresh).await
}

async fn renew_with(
    session: Session,
    reason: Error,
    refresh: impl FnOnce(&Session) -> Result<Session, Error> + Send + 'static,
) -> Result<Session, Error> {
    if !renewable(reason) || session.exchange_token.is_none() {
        return Err(reason);
    }
    smol::unblock(move || refresh(&session))
        .await
        .map_err(|e| if e.rejects_session() { reason } else { e })
}

pub async fn execute<T: Send + 'static>(
    session: Session,
    request: impl Fn(&Session) -> Result<T, Error> + Clone + Send + 'static,
    save: impl FnOnce(&Session) -> Result<(), Error>,
) -> Result<T, Error> {
    execute_with(session, request, save, refresh).await
}

async fn execute_with<T: Send + 'static>(
    session: Session,
    request: impl Fn(&Session) -> Result<T, Error> + Clone + Send + 'static,
    save: impl FnOnce(&Session) -> Result<(), Error>,
    refresh: impl FnOnce(&Session) -> Result<Session, Error> + Send + 'static,
) -> Result<T, Error> {
    let attempt = request.clone();
    let current = session.clone();
    let reason = match smol::unblock(move || attempt(&current)).await {
        Err(e) if renewable(e) => e,
        result => return result,
    };
    let updated = renew_with(session, reason, refresh).await?;
    // Save the new token before the retry, even if the retry times out.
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
        sync::atomic::{AtomicUsize, Ordering},
    };

    fn session() -> Session {
        serde_json::from_value(json!({
            "user_id":42,"access_token":"old","device_id":"local","exchange_token":"spare"
        }))
        .unwrap()
    }

    fn renewed(s: &Session) -> Result<Session, Error> {
        Ok(Session {
            access_token: "new".into(),
            ..s.clone()
        })
    }

    // Answers one request and returns its first line with the decoded form.
    fn serve(reply: Value) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}/", listener.local_addr().unwrap());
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
            let len = headers
                .to_lowercase()
                .lines()
                .find_map(|l| l.strip_prefix("content-length: ")?.parse().ok())
                .unwrap();
            let mut data = vec![0; len];
            reader.read_exact(&mut data).unwrap();
            let reply = reply.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len(),
            )
            .unwrap();
            format!(
                "{}&{}&",
                headers.lines().next().unwrap(),
                String::from_utf8(data).unwrap()
            )
        });
        (api, server)
    }

    #[test]
    fn exchange_token_is_requested_with_the_session_and_read_from_the_reply() {
        let (api, server) = serve(json!({"response":{"exchange_token":"fresh","profile":{}}}));
        assert_eq!(issue(&api, &session()), Ok("fresh".into()));
        let sent = server.join().unwrap();
        assert!(sent.starts_with("POST /execute.getUserInfo HTTP/"));
        for part in [
            "access_token=old&",
            "needExchangeToken=1&",
            "device_id=local&",
        ] {
            assert!(sent.contains(part), "{part}");
        }
        for (reply, error) in [
            (json!({"response":{"profile":{}}}), Error::InvalidResponse),
            (json!({"error":{"error_code":15}}), Error::Vk(15)),
        ] {
            let (api, server) = serve(reply);
            assert_eq!(issue(&api, &session()), Err(error));
            server.join().unwrap();
        }
    }

    #[test]
    fn exchange_token_buys_a_new_access_token_without_sending_the_old_one() {
        let (api, server) = serve(json!({"response":{"errors":[],"success":[
            {"index":0,"user_id":42,"access_token":{"token":"new","expires_in":86400}}]}}));
        let new = trade(&api, &session(), "7", "sample").unwrap();
        assert!(new.access_token == "new" && new.exchange_token.as_deref() == Some("spare"));
        let sent = server.join().unwrap();
        assert!(sent.starts_with("POST /auth.refreshTokens HTTP/"));
        for part in [
            "exchange_tokens=spare&",
            "initiator=expired_token&",
            "client_id=7&",
            "client_secret=sample&",
            "device_id=local&",
        ] {
            assert!(sent.contains(part), "{part}");
        }
        assert!(!sent.contains("access_token="));
    }

    #[test]
    fn refused_and_foreign_replies_do_not_replace_the_session() {
        let foreign = json!({"index":0,"user_id":43,"access_token":{"token":"new"}});
        let empty = json!({"index":0,"user_id":42,"access_token":{"token":""}});
        for (reply, error) in [
            // The reply VK gives to an unknown exchange token.
            (
                json!({"success":[],"errors":[{"index":0,"code":5}]}),
                Error::InvalidToken,
            ),
            (
                json!({"success":[],"errors":[{"index":0,"code":10}]}),
                Error::Vk(10),
            ),
            (
                json!({"success":[foreign],"errors":[]}),
                Error::InvalidResponse,
            ),
            (
                json!({"success":[empty],"errors":[]}),
                Error::InvalidResponse,
            ),
        ] {
            let (api, server) = serve(json!({"response":reply}));
            assert_eq!(trade(&api, &session(), "7", "sample").err(), Some(error));
            server.join().unwrap();
        }
    }

    #[test]
    fn new_token_is_saved_before_a_failed_retry_and_survives_restart() {
        for error in [Error::InvalidToken, Error::ExpiredToken, Error::Vk(1114)] {
            let mut stored = Vec::new();
            let result = smol::block_on(execute_with(
                session(),
                move |s| {
                    Err::<(), _>(if s.access_token == "old" {
                        error
                    } else {
                        Error::Timeout
                    })
                },
                |s| {
                    stored = serde_json::to_vec(s).unwrap();
                    Ok(())
                },
                renewed,
            ));
            assert_eq!(result, Err(Error::Timeout));
            let restored: Session = serde_json::from_slice(&stored).unwrap();
            assert!(restored.access_token == "new");
            assert!(restored.exchange_token.as_deref() == Some("spare"));
        }
    }

    #[test]
    fn a_session_is_renewed_only_once_per_request() {
        let result = smol::block_on(execute_with(
            session(),
            |_| Err::<(), _>(Error::InvalidToken),
            |_| Ok(()),
            renewed,
        ));
        assert_eq!(result, Err(Error::InvalidToken));
    }

    #[test]
    fn sessions_without_an_exchange_token_and_other_errors_are_not_renewed() {
        // A record saved by an earlier version, with its unused VK ID grant.
        let old: Session = serde_json::from_value(json!({"access_token":"old","user_id":42,
            "renewal":{"user_id":42,"refresh_token":"a","device_id":"b","expires_at":null}}))
        .unwrap();
        assert!(old.exchange_token.is_none());
        for (s, error) in [
            (old.clone(), Error::ExpiredToken),
            (old, Error::Vk(1114)),
            (session(), Error::Timeout),
            (session(), Error::Vk(15)),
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
    fn failed_renewal_asks_for_a_sign_in_only_when_vk_refuses_it() {
        for (reason, refusal, shown) in [
            (
                Error::ExpiredToken,
                Error::InvalidToken,
                Error::ExpiredToken,
            ),
            (Error::Vk(1114), Error::InvalidToken, Error::Vk(1114)),
            (Error::ExpiredToken, Error::Timeout, Error::Timeout),
            (Error::ExpiredToken, Error::Unavailable, Error::Unavailable),
        ] {
            let result = smol::block_on(renew_with(session(), reason, move |_| Err(refusal)));
            assert_eq!(result.err(), Some(shown));
        }
    }

    #[test]
    fn simultaneous_rejections_share_one_renewal() {
        let last = Last::default();
        let calls = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let new = once(&last, &session(), |s| {
                        calls.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(30));
                        renewed(s)
                    });
                    assert!(new.unwrap().access_token == "new");
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        // The replacement expires in its turn.
        let next = once(&last, &renewed(&session()).unwrap(), |s| {
            Ok(Session {
                access_token: "newest".into(),
                ..s.clone()
            })
        });
        assert!(next.unwrap().access_token == "newest");
    }
}
