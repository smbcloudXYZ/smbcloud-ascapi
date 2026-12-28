use std::path::Path;

use reqwest::{redirect, Method, Url};
use serde_json::{json, Value};

use crate::error::{Error, Result};

pub const DEFAULT_URL: &str = "https://connect.ondestore.com";

/// A key made under Users and Access. It acts as its developer.
#[derive(Clone)]
pub struct ApiKey(String);

// Hand-written so `{:?}` can never print the key.
impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

impl ApiKey {
    pub fn new(text: &str) -> Result<Self> {
        let text = text.trim();
        let ok = text.starts_with("osk_")
            && text.len() > 4
            && text.bytes().all(|b| b.is_ascii_graphic());
        if ok {
            Ok(Self(text.to_string()))
        } else {
            Err(Error::NotAKey)
        }
    }

    /// A file holding the key and nothing else.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|source| Error::KeyRead {
            path: path.display().to_string(),
            source,
        })?;
        Self::new(&text)
    }
}

/// A request that hasn't been sent: what `--dry-run` prints.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub method: Method,
    pub url: Url,
    pub body: Option<Value>,
}

impl Prepared {
    /// The method, URL and body. The key is not part of it.
    pub fn describe(&self) -> Value {
        json!({
            "method": self.method.as_str(),
            "url": self.url.as_str(),
            "body": self.body,
        })
    }
}

pub struct OndeStoreClient {
    http: reqwest::Client,
    key: ApiKey,
    root: Url,
}

impl OndeStoreClient {
    pub fn new(key: ApiKey, url: &str) -> Result<Self> {
        let unsafe_url = || Error::UnsafeUrl(url.to_string());
        let root = Url::parse(url).map_err(|_| unsafe_url())?;
        let local = matches!(root.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if !(root.scheme() == "https" || (root.scheme() == "http" && local)) {
            return Err(unsafe_url());
        }
        let http = reqwest::Client::builder()
            // A redirect could carry the key somewhere else.
            .redirect(redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(15 * 60))
            .build()?;
        Ok(Self { http, key, root })
    }

    /// `segments` follow `/api/v1/` and are percent-encoded one by one.
    pub fn prepare(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<Value>,
    ) -> Result<Prepared> {
        // `Url` drops "." and "..", which would address something else.
        if let Some(bad) = segments.iter().find(|s| matches!(**s, "" | "." | "..")) {
            return Err(Error::BadSegment(bad.to_string()));
        }
        let mut url = self.root.clone();
        url.set_query(None);
        url.path_segments_mut()
            .map_err(|_| Error::UnsafeUrl(self.root.to_string()))?
            .pop_if_empty()
            .extend(["api", "v1"])
            .extend(segments);
        Ok(Prepared { method, url, body })
    }

    pub async fn send(&self, prepared: Prepared) -> Result<Value> {
        let mut request = self
            .http
            .request(prepared.method, prepared.url)
            .bearer_auth(&self.key.0);
        if let Some(body) = &prepared.body {
            request = request.json(body);
        }
        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;
        let answer: Option<Value> = serde_json::from_str(&text).ok();
        match answer {
            Some(value) if status.is_success() => Ok(value),
            Some(value) if value["error"]["code"].is_string() => Err(Error::Api {
                status: status.as_u16(),
                code: value["error"]["code"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                message: value["error"]["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            }),
            _ => Err(Error::Unexpected {
                status: status.as_u16(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const KEY: &str = "osk_secret-value";

    fn client(url: &str) -> Result<OndeStoreClient> {
        OndeStoreClient::new(ApiKey::new(KEY).unwrap(), url)
    }

    /// Answers one request with `response` and returns what was asked.
    fn serve(response: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let read = socket.read(&mut buffer).unwrap();
            socket.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&buffer[..read]).into_owned()
        });
        (url, handle)
    }

    #[test]
    fn the_key_never_shows() {
        let client = client(DEFAULT_URL).unwrap();
        let prepared = client.prepare(Method::GET, &["me"], None).unwrap();
        assert!(!format!("{:?}{:?}", client.key, prepared).contains("secret"));
        assert!(!prepared.describe().to_string().contains("secret"));
        assert!(matches!(ApiKey::new("sk_live_other"), Err(Error::NotAKey)));
        assert!(!Error::NotAKey.to_string().contains("sk_live"));
    }

    #[test]
    fn plain_http_is_only_for_this_machine() {
        assert!(client("http://connect.ondestore.com").is_err());
        assert!(client("http://localhost.example.com").is_err());
        assert!(client("ftp://localhost").is_err());
        assert!(client("http://127.0.0.1:3003").is_ok());
        assert!(client("http://localhost:3003/").is_ok());
    }

    #[test]
    fn segments_are_encoded_and_cannot_climb() {
        let client = client("https://example.test/").unwrap();
        let url = client
            .prepare(Method::GET, &["apps", "a/b?c"], None)
            .unwrap()
            .url;
        assert_eq!(url.as_str(), "https://example.test/api/v1/apps/a%2Fb%3Fc");
        for bad in ["..", ".", ""] {
            assert!(client.prepare(Method::GET, &["apps", bad], None).is_err());
        }
    }

    #[tokio::test]
    async fn sends_the_key_and_reads_an_api_error() {
        let (url, seen) = serve(
            "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: 50\r\n\
             Connection: close\r\n\r\n{\"error\":{\"code\":\"wrong-state\",\"message\":\"Moved\"}}",
        );
        let client = client(&url).unwrap();
        let prepared = client.prepare(Method::GET, &["me"], None).unwrap();
        let error = client.send(prepared).await.unwrap_err();
        assert!(matches!(error, Error::Api { status: 409, ref code, .. } if code == "wrong-state"));
        let seen = seen.join().unwrap().to_lowercase();
        assert!(seen.starts_with("get /api/v1/me "));
        assert!(seen.contains(&format!("authorization: bearer {KEY}")));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let (url, seen) = serve(
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/elsewhere\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let client = client(&url).unwrap();
        let prepared = client.prepare(Method::GET, &["me"], None).unwrap();
        let error = client.send(prepared).await.unwrap_err();
        assert!(matches!(error, Error::Unexpected { status: 302 }));
        seen.join().unwrap();
    }
}
