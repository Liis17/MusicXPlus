use super::*;
use std::{
    io::{BufRead, Read, Write},
    net::TcpListener as Server,
    thread,
};

#[test]
fn only_accept_the_current_callback_once_per_field() {
    let check = |query: &str| {
        parse(
            &format!("GET /musicx/callback?{query} HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            "current",
        )
    };
    assert_eq!(
        check("code=test&device_id=a%2Bb&state=current"),
        Some(Ok(("test".into(), "a+b".into())))
    );
    assert_eq!(check("state=old&code=test&device_id=device"), None);
    assert_eq!(
        check("state=current&state=old&code=test&device_id=device"),
        None
    );
    assert_eq!(
        check("state=current&error=access_denied"),
        Some(Err(Error::Denied))
    );
    assert_eq!(check("state=current&code=test"), Some(Err(Error::Invalid)));
    assert_eq!(
        parse(
            "GET /?state=current HTTP/1.1\r\nHost: localhost\r\n\r\n",
            "current"
        ),
        None
    );
    assert_eq!(
        parse(
            "GET /musicx/callback?state=current HTTP/1.1\r\nHost: example.org\r\n\r\n",
            "current"
        ),
        None
    );
}

#[test]
#[ignore = "requires both localhost addresses on port 80"]
fn browser_callback_and_cancellation() {
    smol::block_on(async {
        let first = Attempt::start(42, Language::Russian, false).await.unwrap();
        let old_state = first.state.secret().clone();
        drop(first);
        let attempt = Attempt::start(42, Language::English, true).await.unwrap();
        let params: std::collections::HashMap<_, _> = attempt.url.query_pairs().collect();
        assert_eq!(params["redirect_uri"], REDIRECT);
        assert_eq!(params["code_challenge_method"], "S256");
        assert_eq!(
            params["code_challenge"],
            PkceCodeChallenge::from_code_verifier_sha256(&attempt.verifier).as_str()
        );
        assert!(!params.contains_key("code_verifier"));
        let state = params["state"].to_string();
        assert_ne!(old_state, state);
        let browser = async {
            for (address, nonce, status) in [
                ("127.0.0.1:80", old_state, "400"),
                ("[::1]:80", state, "200"),
            ] {
                let mut socket = TcpStream::connect(address).await.unwrap();
                socket.write_all(format!("GET /musicx/callback?state={nonce}&code=ok&device_id=dev HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
                let mut response = String::new();
                socket.read_to_string(&mut response).await.unwrap();
                assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
                assert!(!response.contains(&nonce));
            }
        };
        let (result, ()) = smol::future::zip(attempt.wait("Return"), browser).await;
        assert_eq!(result.unwrap().code, "ok");
    })
}

fn mock_vk(bad_state: bool) -> (String, thread::JoinHandle<()>) {
    let listener = Server::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        for path in ["auth", "user_info", "auth", "user_info"] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(&socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line, format!("POST /{path} HTTP/1.1\r\n"));
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length: ") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let params: std::collections::HashMap<_, _> = form_urlencoded::parse(&body).collect();
            assert_eq!(params["client_id"], "42");
            let json = if path == "auth" {
                assert_eq!(params["device_id"], "device");
                let next = match &*params["grant_type"] {
                    "authorization_code" => {
                        assert_eq!(params["code"], "abc");
                        assert_eq!(params["redirect_uri"], REDIRECT);
                        assert!(params["code_verifier"].len() >= 43);
                        "one"
                    }
                    "refresh_token" => {
                        assert_eq!(params["refresh_token"], "one");
                        "two"
                    }
                    _ => panic!(),
                };
                let state = if bad_state {
                    "different"
                } else {
                    &params["state"]
                };
                serde_json::json!({"state":state,"user_id":17,"access_token":"test","refresh_token":next,"expires_in":3600})
            } else {
                assert_eq!(params["access_token"], "test");
                serde_json::json!({"user":{"user_id":"17","first_name":"Test","last_name":"User","avatar":"https://example.vk.ru/photo.jpg"}})
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{json}",
                json.to_string().len()
            )
            .unwrap();
            if bad_state {
                break;
            }
        }
    });
    (api, handle)
}

#[test]
fn exchange_profile_and_refresh_with_rotation() {
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    for bad_state in [true, false] {
        let (api, server) = mock_vk(bad_state);
        let grant = Grant::Login(Code {
            code: "abc".into(),
            device: "device".into(),
            state: CsrfToken::new_random_len(32),
            verifier: PkceCodeChallenge::new_random_sha256().1,
        });
        let mut stored = None;
        let result = exchange(&client, &api, 42, grant, |saved| {
            stored = Some(serde_json::to_vec(saved).unwrap());
            Ok(())
        });
        if bad_state {
            assert!(matches!(result, Err(Error::Invalid)));
            assert!(stored.is_none());
        } else {
            let session = result.unwrap();
            assert_eq!(session.name, "Test User");
            assert_eq!(
                session.avatar_url.as_deref(),
                Some("https://example.vk.ru/photo.jpg")
            );
            let saved = serde_json::from_slice(&stored.unwrap()).unwrap();
            let renewed = exchange(&client, &api, 42, Grant::Refresh(saved), |saved| {
                assert_eq!(saved.refresh_token, "two");
                Ok(())
            })
            .unwrap();
            assert_eq!(renewed.name, "Test User");
        }
        server.join().unwrap();
    }
}

#[test]
#[ignore = "uses an isolated test entry in Windows Credential Manager"]
fn windows_session_roundtrip() {
    let app = fastrand::u64(1_000_000_000_000..);
    assert!(credentials::load(app).unwrap().is_none());
    let saved = Saved {
        refresh_token: "synthetic".into(),
        device_id: "device".into(),
        user_id: 17,
    };
    credentials::save(app, &saved).unwrap();
    let result = credentials::load(app);
    credentials::clear(app).unwrap();
    assert_eq!(result.unwrap().unwrap().refresh_token, "synthetic");
    assert!(credentials::load(app).unwrap().is_none());
}
