//! Onde Store Connect operations behind `asc onde-store`.
//!
//! Every write is read back and compared with what was sent. With `dry_run` the
//! request is described and nothing is sent. Approving a review has no
//! operation: it is done in the browser.

use std::path::Path;

use serde_json::{json, Map, Value};
use smbcloud_ascapi_ondestore::{ApiKey, Method, OndeStoreClient, DEFAULT_URL};

/// Resolve the client. `key_file` wins, then `ONDE_STORE_API_KEY`. `url`, then
/// `ONDE_STORE_URL`, then the real store. The key never appears in an error.
pub fn ondestore_client(
    key_file: Option<&Path>,
    url: Option<&str>,
) -> Result<OndeStoreClient, String> {
    let key = if let Some(path) = key_file {
        ApiKey::from_file(path)
    } else if let Ok(value) = std::env::var("ONDE_STORE_API_KEY") {
        ApiKey::new(&value)
    } else {
        return Err("no Onde Store API key: pass --key-file, or set \
                    ONDE_STORE_API_KEY. Create a key under Users and Access \
                    at connect.ondestore.com"
            .to_string());
    }
    .map_err(|e| e.to_string())?;
    let env_url = std::env::var("ONDE_STORE_URL").ok();
    let url = url.or(env_url.as_deref()).unwrap_or(DEFAULT_URL);
    OndeStoreClient::new(key, url).map_err(|e| e.to_string())
}

async fn send(
    client: &OndeStoreClient,
    method: Method,
    segments: &[&str],
    body: Option<Value>,
) -> Result<Value, String> {
    let prepared = client
        .prepare(method, segments, body)
        .map_err(|e| e.to_string())?;
    client.send(prepared).await.map_err(|e| e.to_string())
}

fn describe(
    client: &OndeStoreClient,
    method: Method,
    segments: &[&str],
    body: Option<Value>,
) -> Result<Value, String> {
    client
        .prepare(method, segments, body)
        .map(|p| p.describe())
        .map_err(|e| e.to_string())
}

pub async fn me(client: &OndeStoreClient) -> Result<Value, String> {
    send(client, Method::GET, &["me"], None).await
}

pub async fn list_apps(client: &OndeStoreClient) -> Result<Value, String> {
    send(client, Method::GET, &["apps"], None).await
}

pub async fn get_app(client: &OndeStoreClient, app: &str) -> Result<Value, String> {
    send(client, Method::GET, &["apps", app], None).await
}

pub async fn releases(client: &OndeStoreClient, app: &str) -> Result<Value, String> {
    send(client, Method::GET, &["apps", app, "releases"], None).await
}

pub async fn get_version(
    client: &OndeStoreClient,
    app: &str,
    channel: &str,
    version: &str,
) -> Result<Value, String> {
    let path = ["apps", app, "versions", channel, version];
    send(client, Method::GET, &path, None).await
}

pub async fn create_app(
    client: &OndeStoreClient,
    bundle_id: &str,
    name: &str,
    category: &str,
    dry_run: bool,
) -> Result<Value, String> {
    let body = json!({"bundleId": bundle_id, "name": name, "category": category});
    if dry_run {
        return describe(client, Method::POST, &["apps"], Some(body));
    }
    send(client, Method::POST, &["apps"], Some(body)).await?;
    let read = get_app(client, bundle_id).await?;
    expect(
        &read["app"],
        &json!({"id": bundle_id, "name": name, "category": category}),
    )?;
    Ok(read)
}

/// Listing fields, keyed as the API names them.
pub type Listing = Map<String, Value>;

/// Change the listing, the price or countries, or both. The API takes them in
/// separate requests, listing first.
pub async fn update_app(
    client: &OndeStoreClient,
    app: &str,
    listing: Listing,
    pricing: Listing,
    dry_run: bool,
) -> Result<Value, String> {
    let changes: Vec<Value> = [listing, pricing]
        .into_iter()
        .filter(|fields| !fields.is_empty())
        .map(Value::Object)
        .collect();
    if changes.is_empty() {
        return Err("nothing to change: pass at least one field".to_string());
    }
    let path = ["apps", app];
    if dry_run {
        let requests = changes
            .into_iter()
            .map(|body| describe(client, Method::PATCH, &path, Some(body)))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Value::Array(requests));
    }
    for body in &changes {
        send(client, Method::PATCH, &path, Some(body.clone())).await?;
    }
    let read = get_app(client, app).await?;
    for body in &changes {
        expect(&read["app"], body)?;
    }
    Ok(read)
}

pub async fn set_source(
    client: &OndeStoreClient,
    app: &str,
    repo: &str,
    tag_prefix: &str,
    dry_run: bool,
) -> Result<Value, String> {
    let path = ["apps", app, "source"];
    let body = json!({"repo": repo, "tagPrefix": tag_prefix});
    if dry_run {
        return describe(client, Method::PUT, &path, Some(body));
    }
    send(client, Method::PUT, &path, Some(body)).await?;
    let read = get_app(client, app).await?;
    let github = &read["app"]["github"];
    // The store keeps GitHub's spelling of the repository.
    let same_repo = github["repo"]
        .as_str()
        .is_some_and(|r| r.eq_ignore_ascii_case(repo.trim()));
    if !same_repo || github["tagPrefix"].as_str() != Some(tag_prefix.trim()) {
        return Err(format!("the app now links {github}, not what was sent"));
    }
    Ok(read)
}

pub async fn import_version(
    client: &OndeStoreClient,
    app: &str,
    channel: &str,
    tag: &str,
    dry_run: bool,
) -> Result<Value, String> {
    let path = ["apps", app, "versions"];
    let body = json!({"tag": tag, "channel": channel});
    if dry_run {
        return describe(client, Method::POST, &path, Some(body));
    }
    let made = send(client, Method::POST, &path, Some(body)).await?;
    let version = made["version"]["version"]
        .as_str()
        .ok_or("the answer named no version")?
        .to_string();
    get_version(client, app, channel, &version).await
}

pub async fn update_version(
    client: &OndeStoreClient,
    app: &str,
    channel: &str,
    version: &str,
    fields: Listing,
    dry_run: bool,
) -> Result<Value, String> {
    if fields.is_empty() {
        return Err("nothing to change: pass at least one field".to_string());
    }
    let path = ["apps", app, "versions", channel, version];
    let body = Value::Object(fields);
    if dry_run {
        return describe(client, Method::PATCH, &path, Some(body));
    }
    send(client, Method::PATCH, &path, Some(body.clone())).await?;
    let read = get_version(client, app, channel, version).await?;
    expect(&read["version"], &body)?;
    Ok(read)
}

/// The owner's steps on a version.
#[derive(Debug, Clone, Copy)]
pub enum Step {
    Submit { auto_release: bool },
    Withdraw,
    Release,
}

impl Step {
    fn parts(self) -> (&'static str, Option<Value>, &'static str) {
        match self {
            Step::Submit { auto_release } => (
                "submit",
                Some(json!({"autoRelease": auto_release})),
                "waiting-for-review",
            ),
            Step::Withdraw => ("withdraw", None, "prepare"),
            Step::Release => ("release", None, "released"),
        }
    }
}

pub async fn step_version(
    client: &OndeStoreClient,
    app: &str,
    channel: &str,
    version: &str,
    step: Step,
    dry_run: bool,
) -> Result<Value, String> {
    let (action, body, state) = step.parts();
    let path = ["apps", app, "versions", channel, version, action];
    if dry_run {
        return describe(client, Method::POST, &path, body);
    }
    send(client, Method::POST, &path, body).await?;
    let read = get_version(client, app, channel, version).await?;
    expect(&read["version"], &json!({ "state": state }))?;
    Ok(read)
}

/// Fails naming the first field of `sent` that `stored` doesn't hold.
fn expect(stored: &Value, sent: &Value) -> Result<(), String> {
    let Some(sent) = sent.as_object() else {
        return Ok(());
    };
    match sent.iter().find(|(key, value)| !same(&stored[*key], value)) {
        None => Ok(()),
        Some((key, value)) => Err(format!(
            "read back {key} as {}, after sending {value}",
            stored[key]
        )),
    }
}

/// Equal as the store keeps it: text is trimmed, and a price amount sent as
/// "4.99" or "4,99" is kept as a number.
fn same(stored: &Value, sent: &Value) -> bool {
    match (stored, sent) {
        (Value::String(a), Value::String(b)) => a.trim() == b.trim(),
        (Value::Number(a), Value::String(b)) => {
            b.trim().replace(',', ".").parse::<f64>().ok() == a.as_f64()
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && b.iter().all(|(k, v)| a.get(k).is_some_and(|s| same(s, v)))
        }
        _ => stored == sent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_back_compares_what_the_store_keeps() {
        let stored = json!({"name": "Onde", "price": {"kind": "paid", "amount": 4.99}});
        assert!(expect(&stored, &json!({"name": " Onde "})).is_ok());
        assert!(expect(
            &stored,
            &json!({"price": {"kind": "paid", "amount": "4,99"}})
        )
        .is_ok());
        assert!(expect(&stored, &json!({"price": {"kind": "free"}})).is_err());
        assert!(expect(&stored, &json!({"subtitle": "x"}))
            .unwrap_err()
            .contains("subtitle"));
    }

    #[test]
    fn steps_name_the_state_they_reach() {
        assert_eq!(Step::Release.parts().2, "released");
        assert_eq!(
            Step::Submit { auto_release: true }.parts().1,
            Some(json!({"autoRelease": true}))
        );
    }
}
