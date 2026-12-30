use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::sync::Mutex;
use std::time::Duration;

pub(crate) const API_VERSION: &str = "5.291";
const QR_API_VERSION: &str = "5.280";
const VK_ANDROID_USER_AGENT: &str =
    "VKAndroidApp/8.154-99999 (Android 14; SDK 34; arm64-v8a; SM-A546B; ru; 1080x2340)";
const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/58.0.3029.110 Safari/537.3";

pub fn api_headers(request: RequestBuilder) -> RequestBuilder {
    request
        .header("User-Agent", VK_ANDROID_USER_AGENT)
        .header("X-VK-Android-Client", "new")
        .header("Referer", "https://id.vk.ru/")
        .header("Origin", "https://id.vk.ru")
        .header("Sec-Fetch-Mode", "cors")
        .header("Sec-Fetch-Dest", "empty")
        .header("Sec-Fetch-Site", "same-site")
        .header("Sec-Ch-Ua-Platform", "\"Android\"")
        .header("Sec-Ch-Ua-Mobile", "?1")
        .header(
            "Sec-Ch-Ua",
            "\"Chromium\";v=\"122\", \"Not(A:Brand\";v=\"24\", \"Android WebView\";v=\"122\"",
        )
        .header("X-Quic", "1")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotConfigured,
    Network,
    Timeout,
    Rejected,
    Invalid,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub user_id: Option<u64>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewal: Option<crate::renewal::Grant>,
}

#[derive(Clone)]
pub struct Qr {
    pub auth_hash: String,
    pub auth_id: String,
    pub url: String,
    pub expires_in: u64,
}

pub enum Poll {
    Waiting,
    Scanned,
    Confirmed(Session),
    Expired,
}

pub struct Auth {
    client_id: String,
    client_secret: String,
    client: Client,
    device_id: String,
    anon_token: Mutex<Option<String>>,
}

fn qr_credentials(id: Option<String>, secret: Option<String>) -> Result<(String, String), Error> {
    let id = id
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .ok_or(Error::NotConfigured)?;
    let secret = secret
        .filter(|s| !s.trim().is_empty())
        .ok_or(Error::NotConfigured)?;
    Ok((id.to_string(), secret))
}

impl Auth {
    pub fn new() -> Result<Self, Error> {
        let (client_id, client_secret) = qr_credentials(
            std::env::var("MUSICX_QR_CLIENT_ID")
                .ok()
                .or(option_env!("MUSICX_QR_CLIENT_ID").map(String::from)),
            std::env::var("MUSICX_QR_CLIENT_SECRET")
                .ok()
                .or(option_env!("MUSICX_QR_CLIENT_SECRET").map(String::from)),
        )?;
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .map_err(|_| Error::Network)?;
        let device_id = format!("{:016x}", fastrand::u64(..));
        Ok(Self {
            client_id,
            client_secret,
            client,
            device_id,
            anon_token: Mutex::new(None),
        })
    }

    pub fn start_qr(&self, force_regenerate: bool) -> Result<Qr, Error> {
        let token = self.anonymous_token()?;
        let client_id = &self.client_id;
        let force_regenerate = if force_regenerate { "1" } else { "0" };
        let response = api_headers(self.client.post(format!(
            "https://api.vk.ru/method/auth.getAuthCode?v={QR_API_VERSION}&client_id={client_id}"
        )))
        .form(&[
            ("anonymous_token", token.as_str()),
            ("device_name", "MusicX+ on Windows"),
            ("auth_code_flow", "0"),
            ("verification_hash", ""),
            ("force_regenerate", force_regenerate),
            ("is_switcher_flow", ""),
            ("v", QR_API_VERSION),
            ("lang", "ru"),
            ("device_id", self.device_id.as_str()),
        ])
        .send()
        .map_err(request_error)?;
        let body = api_response(response)?;
        let auth_hash = string(&body, "auth_hash")?;
        let auth_id = body
            .get("auth_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let url = body
            .get("auth_url")
            .and_then(Value::as_str)
            .or_else(|| body.get("qr_code_url").and_then(Value::as_str))
            .filter(|url| !url.is_empty())
            .ok_or(Error::Invalid)?
            .to_owned();
        let expires_in = body
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(300);
        Ok(Qr {
            auth_hash,
            auth_id,
            url,
            expires_in,
        })
    }

    pub fn poll(&self, qr: &Qr) -> Result<Poll, Error> {
        let token = self.anonymous_token()?;
        let client_id = &self.client_id;
        let response = api_headers(self.client.post(format!(
            "https://api.vk.ru/method/auth.checkAuthCode?v={QR_API_VERSION}&client_id={client_id}"
        )))
        .form(&[
            ("auth_hash", qr.auth_hash.as_str()),
            ("web_auth", "1"),
            ("anonymous_token", token.as_str()),
            ("v", QR_API_VERSION),
            ("lang", "ru"),
            ("device_id", self.device_id.as_str()),
        ])
        .send()
        .map_err(request_error)?;
        let body = api_response(response)?;
        let status = body
            .get("status")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(0);
        match status {
            2 => {
                let super_app_token = body
                    .get("super_app_token")
                    .and_then(Value::as_str)
                    .filter(|token| !token.is_empty())
                    .ok_or(Error::Invalid)?;
                let (access_token, grant) = self.connect_code_auth(super_app_token, &qr.auth_id)?;
                let user_id = body.get("user_id").and_then(Value::as_u64).or_else(|| {
                    body.get("user_id")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                });
                let user_id = user_id.filter(|id| *id != 0);
                if let (Some(id), Some(g)) = (user_id, &grant)
                    && g.user_id != id
                {
                    return Err(Error::Invalid);
                }
                Ok(Poll::Confirmed(Session {
                    access_token,
                    user_id: user_id.or_else(|| grant.as_ref().map(|g| g.user_id)),
                    renewal: grant,
                    device_id: Some(self.device_id.clone()),
                }))
            }
            4 => Ok(Poll::Expired),
            5 => Ok(Poll::Scanned),
            _ => Ok(Poll::Waiting),
        }
    }

    pub fn validate(&self, qr: &Qr, code: &str) -> Result<bool, Error> {
        let token = self.anonymous_token()?;
        let client_id = &self.client_id;
        let response = api_headers(self.client.post(format!(
            "https://api.vk.ru/method/auth.validateAuthCode?v={QR_API_VERSION}&client_id={client_id}"
        )))
        .form(&[
            ("auth_hash", qr.auth_hash.as_str()),
            ("validation_code", code),
            ("access_token", token.as_str()),
            ("v", QR_API_VERSION),
            ("lang", "ru"),
            ("device_id", self.device_id.as_str()),
        ])
        .send()
        .map_err(request_error)?;
        let body = api_response(response)?;
        let status = body
            .get("status")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
            })
            .unwrap_or(1);
        Ok(status == 0)
    }

    fn anonymous_token(&self) -> Result<String, Error> {
        let mut cached = self.anon_token.lock().map_err(|_| Error::Network)?;
        if let Some(token) = cached.as_ref() {
            return Ok(token.clone());
        }
        let response = api_headers(self.client.post("https://api.vk.ru/oauth/get_anonym_token"))
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("api_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("device_id", self.device_id.as_str()),
                ("https", "true"),
                ("lang", "ru"),
                ("v", QR_API_VERSION),
            ])
            .send()
            .map_err(request_error)?;
        let body = json(response)?;
        let payload = body.get("response").unwrap_or(&body);
        let token = payload
            .get("token")
            .or_else(|| payload.get("anonymous_token"))
            .or_else(|| body.get("token"))
            .or_else(|| body.get("anonymous_token"))
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or(Error::Invalid)?
            .to_owned();
        *cached = Some(token.clone());
        Ok(token)
    }

    fn connect_code_auth(
        &self,
        token: &str,
        uuid: &str,
    ) -> Result<(String, Option<crate::renewal::Grant>), Error> {
        let request = self
            .client
            .post("https://login.vk.ru/?act=connect_code_auth")
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Origin", "https://id.vk.ru")
            .form(&[
                ("token", token),
                ("uuid", uuid),
                ("version", "1"),
                ("app_id", self.client_id.as_str()),
                ("flow_start_state", ""),
                ("is_external_carousel", ""),
                ("oauth_version", ""),
                ("sid", ""),
                ("oauth_force_hash", "0"),
                ("is_registration", "0"),
                ("oauth_response_type", "silent_token"),
                ("vkid_oauth_hash", ""),
                ("is_oauth_migrated_flow", "0"),
                ("oauth_state", ""),
                ("to", "aHR0cHM6Ly92ay5ydS8="),
            ]);
        let response = request.send().map_err(request_error)?;
        let body = json(response)?;
        let access_token = body
            .get("access_token")
            .or_else(|| body.get("data").and_then(|data| data.get("access_token")))
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or(Error::Rejected)?
            .to_owned();
        if let Some(next) = body
            .get("data")
            .and_then(|data| data.get("next_step_url"))
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("https://"))
        {
            let _ = self.client.get(next).send();
        }
        let payload = if body.get("access_token").is_some() {
            &body
        } else {
            &body["data"]
        };
        Ok((access_token, crate::renewal::Grant::from_login(payload)))
    }
}

fn request_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else {
        Error::Network
    }
}

fn json(response: Response) -> Result<Value, Error> {
    let status = response.status();
    let body: Value = serde_json::from_reader(response.take(1024 * 1024)).map_err(|_| {
        if status.is_success() {
            Error::Invalid
        } else if status == reqwest::StatusCode::UNAUTHORIZED
            || status == reqwest::StatusCode::FORBIDDEN
        {
            Error::Rejected
        } else {
            Error::Network
        }
    })?;
    if let Some(error) = body.get("error") {
        if let Some(code) = error.get("error_code").and_then(Value::as_u64) {
            return Err(match code {
                5 | 15 | 1114 | 1117 => Error::Rejected,
                _ => Error::Invalid,
            });
        }
        if error.is_object() || error.is_string() {
            return Err(Error::Rejected);
        }
    }
    Ok(body)
}

fn api_response(response: Response) -> Result<Value, Error> {
    let mut body = json(response)?;
    body.get_mut("response")
        .map(Value::take)
        .filter(Value::is_object)
        .ok_or(Error::Invalid)
}

fn string(body: &Value, key: &str) -> Result<String, Error> {
    body.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .ok_or(Error::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_or_malformed_qr_settings_fail_before_network_access() {
        for (id, secret) in [
            (None, Some("sample")),
            (Some("0"), Some("sample")),
            (Some("1&x=2"), Some("sample")),
            (Some("42"), None),
            (Some("42"), Some("  ")),
        ] {
            assert!(matches!(
                qr_credentials(id.map(String::from), secret.map(String::from)),
                Err(Error::NotConfigured)
            ));
        }
        assert!(qr_credentials(Some("42".into()), Some("sample".into())).is_ok());
    }

    #[test]
    #[ignore = "Requires network access and the VK keys, does not use an account"]
    fn vk_issues_a_qr_code_anonymously() {
        let qr = Auth::new().unwrap().start_qr(false).unwrap();
        assert!(qr.url.starts_with("https://"));
    }

    #[test]
    fn parses_qr_response() {
        let response = api_response_json(json!({
            "response": {
                "auth_hash": "hash",
                "auth_id": "id",
                "auth_url": "https://qr.vk.ru/ca?q=code",
                "expires_in": 300
            }
        }))
        .unwrap();
        assert_eq!(string(&response, "auth_hash").unwrap(), "hash");
    }

    #[test]
    fn session_round_trips_without_logging() {
        let session = Session {
            access_token: "vk1.a.secret".into(),
            user_id: Some(42),
            device_id: Some("device".into()),
            renewal: None,
        };
        let encoded = serde_json::to_vec(&session).unwrap();
        let decoded: Session = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.access_token, "vk1.a.secret");
        assert_eq!(decoded.user_id, Some(42));
    }

    fn api_response_json(body: Value) -> Result<Value, Error> {
        let mut body = body;
        body.get_mut("response")
            .map(Value::take)
            .filter(Value::is_object)
            .ok_or(Error::Invalid)
    }
}
