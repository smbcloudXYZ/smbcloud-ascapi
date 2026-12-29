# smbcloud-ascapi-ondestore

The [Onde Store Connect](https://connect.ondestore.com) API (`/api/v1`): apps,
listings, GitHub release imports, submission and release. Reviewing is done in
the browser and has no endpoint. It shares nothing with `smbcloud-ascapi-core`.

```rust
use smbcloud_ascapi_ondestore::{ApiKey, OndeStoreClient, DEFAULT_URL};

let client = OndeStoreClient::new(ApiKey::from_file("onde-store.key")?, DEFAULT_URL)?;
let request = client.prepare(reqwest::Method::GET, &["apps"], None)?;
let data = client.send(request).await?;
```

The key is sent only over HTTPS, or over HTTP to this machine for tests, and
redirects are not followed.
