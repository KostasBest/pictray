//! The few parts of Immich's API that Pictray uses. All of them work with a key that may only upload.
//!
//! There is deliberately no call here that could delete or change anything on the server.

use super::db::Sha1;
use reqwest::{Response, StatusCode, Url, header, redirect};
use serde::Deserialize;
use serde_json::json;
use std::error::Error as _;
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const PERMISSION: &str = "asset.upload";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// No answer, or not from Immich (a router's login page, a proxy error).
    Unreachable(String),
    /// The key is wrong or was removed.
    KeyInvalid,
    /// The key exists but may not upload.
    KeyMayNotUpload,
    /// Immich is there but refuses this file. Contains the message.
    Refused(u16, String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Unreachable(e) => write!(f, "unreachable: {e}"),
            ApiError::KeyInvalid => f.write_str("key invalid"),
            ApiError::KeyMayNotUpload => f.write_str("key may not upload"),
            ApiError::Refused(status, message) => write!(f, "HTTP {status}: {message}"),
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        // The URL says nothing new, the innermost cause does.
        let e = e.without_url();
        let mut text = e.to_string();
        let mut source = e.source();
        while let Some(s) = source {
            text = s.to_string();
            source = s.source();
        }
        ApiError::Unreachable(text)
    }
}

/// What a key may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyScope {
    UploadOnly,
    /// Works, but could do more than Pictray needs.
    More,
}

#[derive(Clone, Debug)]
pub struct Server {
    /// Without a trailing slash: `http://photos.lan:2283`
    pub origin: String,
    pub version: String,
}

pub struct Client {
    http: reqwest::Client,
    origin: String,
    key: header::HeaderValue,
}

fn http(redirects: redirect::Policy) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("Pictray/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(CONNECT_TIMEOUT)
        .tcp_keepalive(Duration::from_secs(20))
        // A connection that slept through standby is dead, do not reuse old ones.
        .pool_idle_timeout(Duration::from_secs(20))
        .redirect(redirects)
        .build()
        .expect("HTTP client")
}

/// Addresses to try for what the user typed, the encrypted one first.
pub fn candidates(input: &str) -> Vec<Url> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() || input.contains(char::is_whitespace) {
        return Vec::new();
    }
    let typed = if input.contains("://") {
        vec![input.to_string()]
    } else {
        vec![format!("https://{input}"), format!("http://{input}")]
    };
    typed
        .iter()
        .filter_map(|s| Url::parse(s).ok())
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        // Passwords in the address would end up in the database.
        .filter(|u| u.username().is_empty() && u.password().is_none())
        .collect()
}

/// Finds an Immich server at the address the user typed.
pub async fn discover(input: &str) -> Result<Server, ApiError> {
    let http = http(redirect::Policy::limited(5));
    let mut last = ApiError::Unreachable("not an address".into());
    for url in candidates(input) {
        match probe(&http, &url).await {
            Ok(server) => return Ok(server),
            Err(e) => last = e,
        }
    }
    Err(last)
}

async fn probe(http: &reqwest::Client, url: &Url) -> Result<Server, ApiError> {
    #[derive(Deserialize)]
    struct Version {
        major: u32,
        minor: u32,
        patch: u32,
    }
    let origin = url.origin().ascii_serialization();
    let res = http
        .get(format!("{origin}/api/server/ping"))
        .timeout(CONNECT_TIMEOUT)
        .send()
        .await?;
    // http may redirect to https or to another name. Uploads must go there directly.
    let origin = res.url().origin().ascii_serialization();
    is_pong(res).await?;
    let v: Version = http
        .get(format!("{origin}/api/server/version"))
        .timeout(CONNECT_TIMEOUT)
        .send()
        .await?
        .json()
        .await?;
    Ok(Server {
        origin,
        version: format!("{}.{}.{}", v.major, v.minor, v.patch),
    })
}

/// Can this server search by content, or only by file name?
pub async fn has_smart_search(origin: &str) -> bool {
    let url = format!("{}/api/server/features", origin.trim_end_matches('/'));
    let res = http(redirect::Policy::none())
        .get(url)
        .timeout(CONNECT_TIMEOUT)
        .send();
    let Ok(res) = res.await else { return true };
    let body: serde_json::Value = res.json().await.unwrap_or_default();
    body["smartSearch"] != false
}

async fn is_pong(res: Response) -> Result<(), ApiError> {
    let status = res.status();
    let body: serde_json::Value = res.json().await.unwrap_or_default();
    if status.is_success() && body["res"] == "pong" {
        Ok(())
    } else {
        Err(ApiError::Unreachable(format!(
            "no Immich server there (HTTP {})",
            status.as_u16()
        )))
    }
}

/// Turns an error answer into something we can act on.
async fn check(res: Response) -> Result<Response, ApiError> {
    let status = res.status();
    if status.is_success() {
        return Ok(res);
    }
    let text = res.text().await.unwrap_or_default();
    let body: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    // Immich always explains itself in JSON. Anything else comes from something in between.
    let message = body["message"].as_str().map(str::to_string);
    Err(classify(status, message))
}

fn classify(status: StatusCode, message: Option<String>) -> ApiError {
    match (status, message) {
        (StatusCode::UNAUTHORIZED, Some(_)) => ApiError::KeyInvalid,
        (StatusCode::FORBIDDEN, Some(_)) => ApiError::KeyMayNotUpload,
        // Typically a proxy in front of Immich with a size limit.
        (StatusCode::PAYLOAD_TOO_LARGE, m) => ApiError::Refused(413, m.unwrap_or_default()),
        (s, Some(m)) if !matches!(s.as_u16(), 429 | 502..=504) => ApiError::Refused(s.as_u16(), m),
        (s, _) => ApiError::Unreachable(format!("HTTP {}", s.as_u16())),
    }
}

impl Client {
    pub fn new(origin: &str, key: &str) -> Result<Client, ApiError> {
        let mut key =
            header::HeaderValue::from_str(key.trim()).map_err(|_| ApiError::KeyInvalid)?;
        key.set_sensitive(true); // never shows up in debug output
        Ok(Client {
            // The key must not follow a redirect to somewhere else.
            http: http(redirect::Policy::none()),
            origin: origin.trim_end_matches('/').to_string(),
            key,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api{path}", self.origin)
    }

    pub async fn ping(&self) -> Result<(), ApiError> {
        let res = self
            .http
            .get(self.url("/server/ping"))
            .timeout(CONNECT_TIMEOUT)
            .send()
            .await?;
        is_pong(res).await
    }

    /// File extensions this server accepts, in lower case and without the dot.
    pub async fn media_types(&self) -> Result<Vec<String>, ApiError> {
        #[derive(Deserialize)]
        struct Types {
            image: Vec<String>,
            video: Vec<String>,
        }
        let res = self
            .http
            .get(self.url("/server/media-types"))
            .header("x-api-key", self.key.clone())
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        let t: Types = check(res).await?.json().await?;
        Ok(t.image
            .iter()
            .chain(&t.video)
            .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
            .collect())
    }

    /// Checks that the key may upload, without uploading anything.
    pub async fn check_key(&self) -> Result<KeyScope, ApiError> {
        self.exists(&[[0; 20]]).await?;
        #[derive(Deserialize)]
        struct Me {
            permissions: Vec<String>,
        }
        let res = self
            .http
            .get(self.url("/api-keys/me"))
            .header("x-api-key", self.key.clone())
            .timeout(REQUEST_TIMEOUT)
            .send()
            .await?;
        // Older servers do not have this, then we cannot tell.
        let Ok(me) = res.json::<Me>().await else {
            return Ok(KeyScope::UploadOnly);
        };
        Ok(if me.permissions.iter().all(|p| p == PERMISSION) {
            KeyScope::UploadOnly
        } else {
            KeyScope::More
        })
    }

    /// For each checksum: does the server have this file?
    pub async fn exists(&self, sums: &[Sha1]) -> Result<Vec<bool>, ApiError> {
        #[derive(Deserialize)]
        struct Answer {
            results: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            id: String,
            action: String,
            reason: Option<String>,
        }
        let assets: Vec<_> = sums
            .iter()
            .enumerate()
            .map(|(i, s)| json!({ "id": i.to_string(), "checksum": hex(s) }))
            .collect();
        let res = self
            .http
            .post(self.url("/assets/bulk-upload-check"))
            .header("x-api-key", self.key.clone())
            .timeout(REQUEST_TIMEOUT)
            .json(&json!({ "assets": assets }))
            .send()
            .await?;
        let answer: Answer = check(res).await?.json().await?;
        let mut out = vec![false; sums.len()];
        for item in answer.results {
            if let Some(slot) = item.id.parse().ok().and_then(|i: usize| out.get_mut(i)) {
                *slot = item.action == "reject" && item.reason.as_deref() == Some("duplicate");
            }
        }
        Ok(out)
    }

    /// Sends one file. `body` must be exactly `length` bytes of a multipart form.
    pub async fn upload(
        &self,
        boundary: &str,
        length: u64,
        sha1: &Sha1,
        body: reqwest::Body,
    ) -> Result<(), ApiError> {
        let res = self
            .http
            .post(self.url("/assets"))
            .header("x-api-key", self.key.clone())
            .header("x-immich-checksum", hex(sha1))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header(header::CONTENT_LENGTH, length)
            .body(body)
            .send()
            .await?;
        check(res).await.map(|_| ())
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(s: &str) -> Vec<String> {
        candidates(s)
            .iter()
            .map(|u| u.origin().ascii_serialization())
            .collect()
    }

    #[test]
    fn addresses_people_type() {
        assert_eq!(
            urls(" photos.home.lan:2283/ "),
            [
                "https://photos.home.lan:2283",
                "http://photos.home.lan:2283"
            ]
        );
        assert_eq!(
            urls("http://10.0.0.5:2283/photos"),
            ["http://10.0.0.5:2283"]
        );
        assert_eq!(urls("https://a.example"), ["https://a.example"]);
        assert!(urls("").is_empty());
        assert!(urls("my server").is_empty());
        assert!(urls("ftp://a.example").is_empty());
        assert!(urls("https://user:pw@a.example").is_empty());
    }

    #[test]
    fn answers_are_told_apart() {
        let m = || Some("text".to_string());
        assert_eq!(
            classify(StatusCode::UNAUTHORIZED, m()),
            ApiError::KeyInvalid
        );
        assert_eq!(
            classify(StatusCode::FORBIDDEN, m()),
            ApiError::KeyMayNotUpload
        );
        // A proxy's login page is not Immich rejecting the key
        assert!(matches!(
            classify(StatusCode::UNAUTHORIZED, None),
            ApiError::Unreachable(_)
        ));
        assert!(matches!(
            classify(StatusCode::BAD_GATEWAY, None),
            ApiError::Unreachable(_)
        ));
        assert!(matches!(
            classify(StatusCode::PAYLOAD_TOO_LARGE, None),
            ApiError::Refused(413, _)
        ));
        assert!(matches!(
            classify(StatusCode::INTERNAL_SERVER_ERROR, m()),
            ApiError::Refused(500, _)
        ));
    }

    #[test]
    fn the_key_never_shows_up_in_debug_output() {
        let c = Client::new("http://localhost", "secret-key").unwrap();
        assert!(!format!("{:?}", c.key).contains("secret"));
    }
}
