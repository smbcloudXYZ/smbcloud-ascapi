//! Client for the Onde Store Connect API.
//!
//! [`OndeStoreClient::prepare`] builds a request without sending it, and
//! [`OndeStoreClient::send`] sends it with the developer's [`ApiKey`].

mod client;
mod error;

pub use client::{ApiKey, OndeStoreClient, Prepared, DEFAULT_URL};
pub use error::{Error, Result};
pub use reqwest::Method;
