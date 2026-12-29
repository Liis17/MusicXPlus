use crate::{credentials, i18n::Language};
use oauth2::{CsrfToken, PkceCodeChallenge, PkceCodeVerifier};
use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use smol::{
    Timer,
    future::race,
    io::BufReader,
    net::{TcpListener, TcpStream},
    prelude::*,
};
use std::time::Duration;
use url::{Url, form_urlencoded};

const REDIRECT: &str = "http://localhost/musicx/callback";
const API: &str = "https://id.vk.ru/oauth2";
const MUSICX_APP_ID: u64 = 55005249;

#[derive(Debug, PartialEq)]
pub enum Error {
    Port,
    Timeout,
    Denied,
    Network,
    Invalid,
    Storage,
}

pub fn client_id() -> u64 {
    std::env::var("MUSICX_VK_CLIENT_ID")
        .unwrap_or_default()
        .trim()
        .parse()
        .ok()
        .filter(|id| *id > 0)
        .unwrap_or(MUSICX_APP_ID)
}

pub struct Attempt {
    pub url: Url,
    state: CsrfToken,
    verifier: PkceCodeVerifier,
    ipv4: TcpListener,
    ipv6: TcpListener,
}

pub struct Code {
    code: String,
    device: String,
    verifier: PkceCodeVerifier,
    state: CsrfToken,
}

impl Attempt {
    pub async fn start(app: u64, language: Language, dark: bool) -> Result<Self, Error> {
        // localhost may resolve to either loopback address. Bind before opening the browser.
        let ipv4 = TcpListener::bind("127.0.0.1:80")
            .await
            .map_err(|_| Error::Port)?;
        let ipv6 = TcpListener::bind("[::1]:80")
            .await
            .map_err(|_| Error::Port)?;
        let state = CsrfToken::new_random_len(32);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let mut url = Url::parse("https://id.vk.ru/authorize").unwrap();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &app.to_string())
            .append_pair("redirect_uri", REDIRECT)
            .append_pair("state", state.secret())
            .append_pair("code_challenge", challenge.as_str())
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "lang_id",
                if language == Language::Russian {
                    "0"
                } else {
                    "3"
                },
            )
            .append_pair("scheme", if dark { "dark" } else { "light" });
        Ok(Self {
            url,
            state,
            verifier,
            ipv4,
            ipv6,
        })
    }

    pub async fn wait(self, reply: &'static str) -> Result<Code, Error> {
        let receive = async {
            loop {
                let (stream, _) = race(self.ipv4.accept(), self.ipv6.accept())
                    .await
                    .map_err(|_| Error::Port)?;
                let result = race(callback(stream, self.state.secret(), reply), async {
                    Timer::after(Duration::from_secs(2)).await;
                    None
                })
                .await;
                if let Some(result) = result {
                    return result;
                }
            }
        };
        let (code, device) = race(receive, async {
            Timer::after(Duration::from_secs(300)).await;
            Err(Error::Timeout)
        })
        .await?;
        Ok(Code {
            code,
            device,
            verifier: self.verifier,
            state: self.state,
        })
    }
}

type Callback = Result<(String, String), Error>;

fn parse(request: &str, state: &str) -> Option<Callback> {
    let (line, headers) = request.split_once("\r\n")?;
    if !headers
        .lines()
        .any(|h| h.eq_ignore_ascii_case("host: localhost"))
    {
        return None;
    }
    let target = line.strip_prefix("GET ")?.strip_suffix(" HTTP/1.1")?;
    let query = target.strip_prefix("/musicx/callback?")?;
    let mut fields = std::collections::HashMap::new();
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        if fields.insert(key, value).is_some() {
            return None;
        }
    }
    if fields.get("state")? != state {
        return None;
    }
    if fields.contains_key("error") {
        return Some(Err(Error::Denied));
    }
    match (fields.remove("code"), fields.remove("device_id")) {
        (Some(code), Some(device)) if !code.is_empty() && !device.is_empty() => {
            Some(Ok((code.into_owned(), device.into_owned())))
        }
        _ => Some(Err(Error::Invalid)),
    }
}

async fn callback(mut stream: TcpStream, state: &str, reply: &str) -> Option<Callback> {
    let mut reader = BufReader::new((&mut stream).take(16384));
    let mut request = String::new();
    while !request.ends_with("\r\n\r\n") {
        if reader.read_line(&mut request).await.ok()? == 0 {
            return None;
        }
    }
    let result = parse(&request, state);
    let (status, body) = if result.is_some() {
        ("200 OK", reply)
    } else {
        ("400 Bad Request", "")
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{body}"
    );
    let _ = stream.write_all(response.as_bytes()).await;
    result
}

#[derive(Serialize, Deserialize)]
pub struct Saved {
    refresh_token: String,
    device_id: String,
    user_id: u64,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: String,
    user_id: u64,
    expires_in: u64,
    state: String,
}

pub struct Session {
    pub name: String,
    pub renew_after: Duration,
    pub avatar_url: Option<String>,
    pub access_token: String,
}

fn post(client: &Client, url: String, form: &[(&str, &str)]) -> Result<serde_json::Value, Error> {
    let response = client
        .post(url)
        .form(form)
        .send()
        .map_err(|_| Error::Network)?;
    let status = response.status();
    if status.is_server_error() || status.as_u16() == 429 {
        return Err(Error::Network);
    }
    let body: serde_json::Value = response.json().map_err(|_| Error::Invalid)?;
    if !status.is_success() || body.get("error").is_some() {
        return Err(match body["error"].as_str() {
            Some("invalid_grant" | "invalid_token" | "access_denied") => Error::Denied,
            _ => Error::Invalid,
        });
    }
    Ok(body)
}

// Only the refresh credential is persisted.
pub fn sign_in(app: u64, code: Option<Code>) -> Result<Option<Session>, Error> {
    let grant = match code {
        Some(code) => Grant::Login(code),
        None => match credentials::load(app)? {
            Some(saved) => Grant::Refresh(saved),
            None => return Ok(None),
        },
    };
    let client = Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(Policy::none())
        .build()
        .map_err(|_| Error::Network)?;
    exchange(&client, API, app, grant, |saved| {
        credentials::save(app, saved)
    })
    .map(Some)
}

enum Grant {
    Login(Code),
    Refresh(Saved),
}

fn exchange(
    client: &Client,
    api: &str,
    app: u64,
    grant: Grant,
    mut save: impl FnMut(&Saved) -> Result<(), Error>,
) -> Result<Session, Error> {
    let id = app.to_string();
    let mut form = vec![("client_id", id.as_str())];
    let refresh_state;
    let (state, device, expected_user) = match &grant {
        Grant::Login(c) => {
            form.extend([
                ("grant_type", "authorization_code"),
                ("code", &c.code),
                ("redirect_uri", REDIRECT),
                ("code_verifier", c.verifier.secret()),
            ]);
            (&c.state, &c.device, None)
        }
        Grant::Refresh(saved) => {
            refresh_state = CsrfToken::new_random_len(32);
            form.extend([
                ("grant_type", "refresh_token"),
                ("refresh_token", &saved.refresh_token),
            ]);
            (&refresh_state, &saved.device_id, Some(saved.user_id))
        }
    };
    form.extend([
        ("state", state.secret().as_str()),
        ("device_id", device.as_str()),
    ]);
    let body = post(client, format!("{api}/auth"), &form)?;
    let tokens: Tokens = serde_json::from_value(body).map_err(|_| Error::Invalid)?;
    if tokens.state != *state.secret()
        || tokens.user_id == 0
        || expected_user.is_some_and(|user| user != tokens.user_id)
        || tokens.access_token.is_empty()
        || tokens.refresh_token.is_empty()
        || tokens.expires_in == 0
    {
        return Err(Error::Invalid);
    }
    let saved = Saved {
        refresh_token: tokens.refresh_token,
        device_id: device.clone(),
        user_id: tokens.user_id,
    };
    // A refresh invalidates the previous token even if user_info later times out.
    if expected_user.is_some() {
        save(&saved)?;
    }
    let profile = post(
        client,
        format!("{api}/user_info"),
        &[("client_id", &id), ("access_token", &tokens.access_token)],
    )?;
    let user = &profile["user"];
    let user_id = user["user_id"]
        .as_u64()
        .or_else(|| user["user_id"].as_str()?.parse().ok());
    if user_id != Some(tokens.user_id) {
        return Err(Error::Invalid);
    }
    if expected_user.is_none() {
        save(&saved)?;
    }
    let name = format!(
        "{} {}",
        user["first_name"].as_str().unwrap_or_default(),
        user["last_name"].as_str().unwrap_or_default()
    );
    Ok(Session {
        name: if name.trim().is_empty() {
            format!("VK ID {}", tokens.user_id)
        } else {
            name.trim().to_owned()
        },
        renew_after: Duration::from_secs(tokens.expires_in.saturating_sub(60).clamp(30, 86400)),
        avatar_url: user["avatar"].as_str().map(str::to_owned),
        access_token: tokens.access_token,
    })
}

#[cfg(test)]
mod tests;
