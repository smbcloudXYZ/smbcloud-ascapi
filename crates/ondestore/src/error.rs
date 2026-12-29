use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to read the key file {path}: {source}")]
    KeyRead {
        path: String,
        #[source]
        source: std::io::Error,
    },

    /// Never carries the value that was rejected.
    #[error("that is not an Onde Store API key: it should start with \"osk_\"")]
    NotAKey,

    #[error("{0}: the key is only sent over https, or to this machine over http")]
    UnsafeUrl(String),

    #[error("{0:?} can't be used in a URL path")]
    BadSegment(String),

    #[error("http request failed: {0}")]
    Http(#[from] reqwest::Error),

    /// The API's own refusal.
    #[error("Onde Store returned {status} {code}: {message}")]
    Api {
        status: u16,
        code: String,
        message: String,
    },

    /// An answer that isn't the API's JSON: a proxy page, a redirect.
    #[error("Onde Store returned HTTP {status} without an API answer")]
    Unexpected { status: u16 },
}

pub type Result<T> = std::result::Result<T, Error>;
