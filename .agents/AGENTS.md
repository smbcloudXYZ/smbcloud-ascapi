# AGENTS.md

This file provides guidance to AI coding agents (siGit Code, Claude Code, etc.) when working with code in this repository. It is the canonical agent doc, symlinked from the repo root as both `AGENTS.md` and `CLAUDE.md`.

Guidance for AI coding agents working in this repository.

## What this is

`smbcloud-ascapi` is a Rust workspace wrapping the App Store Connect API. It
ships two front ends over one shared core:

- the `asc` CLI (`crates/cli`), and
- an MCP stdio server (`crates/mcp`, reachable via `asc --mcp`).

Both go through `smbcloud-ascapi-frontend` so they can't drift. See `README.md`
for the full crate table.

## Workspace layout

Domain crates (`aso`, `pricing`, `iap`, `signing`, `reports`) know nothing about each
other or the front ends. Each extends `smbcloud_ascapi_core::Client` with an
**extension trait** (Rust only allows inherent impls in the crate that owns the
type). Import a domain's `prelude::*` to pull its traits in at once.

## Conventions

- JSON:API responses deserialize through `ListDocument<T>` / the core
  envelopes; `Resource.id` is the ASC id.
- CLI `ValueEnum` wrappers (`CliPlatform`, `CliBundleIdPlatform`,
  `CliProfileType`, …) wrap the domain enums so clap owns the arg parsing;
  map them to the domain type in the match arm (e.g. `.map(Platform::from)`).
- Tests live in-module: `#[cfg(test)] mod tests { use super::*; … }` with plain
  `#[test]` fns (see `crates/aso/src/bundle_id.rs`, `crates/aso/src/build.rs`).
- Pin exact ASC filter keys in assertions — e.g.
  `filter[preReleaseVersion.version]` vs `filter[version]`; the wrong key
  silently returns the wrong rows.

## Builds API (CLI)

All are subcommands of `apps` (clap kebab-cases the command names):

```sh
# GET /v1/builds?filter[app]={id} — newest first. Check processingState
# (VALID / INVALID / PROCESSING / FAILED).
asc apps builds <APP_ID> \
  [--version <BUILD_NUMBER>] \            # filter[version], e.g. 42
  [--pre-release-version <MARKETING>] \   # filter[preReleaseVersion.version], e.g. 1.1.0
  [--processing-state <STATE>]            # filter[processingState]

# GET /v1/builds/{id} — a single build by its ASC id.
asc apps build <BUILD_ID>

# PATCH /v1/builds/{id} usesNonExemptEncryption — answer export compliance on a
# build showing "Missing Compliance". Without an answer, review-submissions
# submit fails with 409 STATE_ERROR.ENTITY_STATE_INVALID. false = "None of the
# algorithms mentioned above" (HTTPS through Apple's OS only).
asc apps set-encryption <BUILD_ID> --uses-non-exempt-encryption false

# GET /v1/preReleaseVersions?filter[app]={id} — the marketing version strings
# TestFlight groups builds under.
asc apps pre-release-versions <APP_ID> [--platform <ios|mac-os|tv-os|vision-os>]

# xcrun altool --upload-package, authenticated with the same key id, issuer
# and .p8 (--p8-file-path) as every other command. --dry-run prints the argv.
asc apps upload <PATH.ipa|PATH.pkg> [--wait]
```

The underlying API lives in `crates/aso/src/build.rs`: `BuildsApi` (in the
`aso` prelude) plus `BuildFilter`, whose private `query_pairs` maps each set
field to its ASC filter key. The upload lives in
`crates/frontend/src/upload.rs`. It always passes `--p8-file-path` and never
`--auth-string`: letting altool search its key directories can pick up a
stale `AuthKey_<id>.p8` and fail with a 401, and `--auth-string` would put
the key in the process table. Upload is CLI-only, because a tool call that
blocks for minutes and publishes a build doesn't belong in MCP.

## In-app purchases (CLI)

One-time products (the v2 `inAppPurchases` resource) through `crates/iap`.
Subscriptions are not covered. A product is ready to submit once it has a
localization, a price, territories and a review screenshot:

```sh
asc in-app-purchases list <APP_ID>
asc in-app-purchases get <IAP_ID>        # product, localizations, manual price, territories, screenshot
asc in-app-purchases create <APP_ID> --product-id onde.unlock --name Onde --type non-consumable \
  [--family-sharable] [--review-note-file note.txt]
asc in-app-purchases update <IAP_ID> [--name …] [--review-note-file …]
asc in-app-purchases localize <IAP_ID> --locale en-US --name "Unlock Onde" --description "Unlimited answers, paid once"
asc in-app-purchases price-points <IAP_ID> [--territory USA]
asc in-app-purchases set-price <IAP_ID> --price 4.99 [--territory USA]
asc in-app-purchases set-availability <IAP_ID> (--all-territories | --territory SWE …) [--no-new-territories]
asc in-app-purchases review-screenshot <IAP_ID> paywall.png [--replace]
asc in-app-purchases promotional-image <IAP_ID> unlock.png [--replace]   # optional 1024x1024 store image
```

- Every write honours the global `--dry-run` and reads the result back,
  exiting nonzero when it does not match.
- The product id is permanent: Apple never lets this account reuse it, even
  after deletion. `create` refuses an id the app already has.
- Family Sharing can be turned on later but never off, so `create` leaves it
  off unless `--family-sharable` is given, and `update` cannot change it.
- `set-price` matches the customer price string exactly ("4.99") against the
  territory's price points and posts a schedule with that one manual price;
  Apple derives the other storefronts. The inline price uses the local id
  `${price1}`, as Apple documents.
- There is no submit command. An app's first in-app purchase is reviewed with
  an app version and is attached on the version page in App Store Connect.
- A freshly created product can answer one read with a 401 for a few seconds.
  Rerunning the same command is safe: every write is idempotent.
- No MCP tools yet, like `pricing`.

## Team users (CLI)

`asc users` reads team members and sends invitations through
`crates/aso/src/user.rs`. The key needs the Admin role. An invitation is
limited to the apps you name:

```sh
asc users list                # members and the app ids each can see
asc users invitations         # pending invitations and the apps they grant
asc --dry-run users invite --email dev@example.com --first-name Dev \
  --last-name Eloper --role developer --app <APP_ID>
```

`invite` refuses to run without `--app` or an explicit `--all-apps`, and
refuses Admin, Finance, Account Holder and Access to Reports with an app
list, because Apple grants those on every app. Certificate access
(`--provisioning-allowed`) is team-wide and off by default. After sending, it
reads the granted apps back; Apple answers 404 for a second or two after
creating the invitation, so the read retries. The invitation expires after
three days.

## Onde Store (CLI)

`asc onde-store` covers the Onde Store Connect API through `crates/ondestore`
and `crates/frontend/src/ondestore.rs`. See [`docs/onde-store.md`](docs/onde-store.md).

- The key comes from `--key-file` or `ONDE_STORE_API_KEY`, never from an
  argument, and goes only over HTTPS or to localhost. Redirects are off.
- Every write honours `--dry-run` and is read back.
- There is no approve command: review happens in the browser.
- No MCP tools yet.

## AppGallery (CLI)

`asc appgallery` covers the Android Publishing API through `crates/appgallery`
(`publish.rs` app info and listings, `upload.rs` files, `release.rs` submit,
phased release, release time, GMS flag, packages); the shared operations are
in `crates/frontend/src/appgallery.rs`. Endpoints sit under
`https://connect-api.cloud.huawei.com/api/publish/v2/`.

- Auth is a PS256 JWT signed locally from the Service Account file and sent as
  the bearer token; no token exchange and no `client_id` header (confirmed
  live 2026-10-27).
- A 200 reply with a non-zero `ret.code` is an error.
- `AppInfo` and `LanguageInfo` type the common fields and keep the rest in a
  flattened `other`, so `listings list` returns everything the API sends.
- Files: `GET upload-url/for-obs`, `PUT` the bytes to the pre-signed URL (our
  JWT is not sent there), then `PUT app-file-info`. Binding an image for a
  language reset that language's text (seen 2026-10-27), so `upload_files`
  reads the text first and writes it back if it went missing.
- `PUT app-info` needs `privacyPolicy` on every call.
- Update limits (name 64, description 8000, brief 80, release notes 500) come
  from the update reference; the query reference says 60 and 1000 for brief
  and release notes.
- MCP is read-only (`appgallery_app_info_get`, `appgallery_package_list`,
  `appgallery_package_status`); writes, and above all `submit`, stay on the CLI.
- Not implemented: `app-submit-with-file` and `add-packageurl` (download mode)
  and the callback they report to; they need a public URL and a server.

## Git branching workflow

Branches flow in one direction: `main` ← `development` ← feature branch.

- `main` is the release branch. Never commit to it directly; it only advances
  by merging `development`.
- `development` is the integration/base branch. Never commit to it directly
  either — every change lands through a pull request.
- Do the work on a short-lived **feature branch** cut from `development`
  (`feat/…`, `fix/…`, `docs/…`), then **open a PR into `development`**. Let CI
  (fmt / clippy `-D warnings` / test / doc / lower-crate solo builds) pass
  before merge.
- When `development` is ready to release, it is merged into `main` via its own
  PR — not by pushing commits onto `main`.

So: branch off `development`, push the feature branch, open a PR → `development`.
Do not commit straight to `development` or `main`.

## Verify before committing

CI (`.github/workflows/ci.yml`, ubuntu + macOS) runs these, and warnings are
errors, so run the strict forms locally:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace --locked
cargo check -p smbcloud-ascapi-core --locked   # each lower crate must build alone:
for c in core aso pricing iap signing reports play appgallery msstore admob amazon xiaomi ondestore; do
  cargo check -p "smbcloud-ascapi-$c" --locked
done
```

Single test: `cargo test -p smbcloud-ascapi-aso build::tests::<name>`.
Intra-doc links are load-bearing (a broken one fails CI), and the CSR tests
shell out to `openssl`, whose output differs between OpenSSL 3 and macOS
LibreSSL.

## Verify before relying on a freshly built `asc`

The released/installed `asc` binary can silently lag `development`. This
hides because `asc apps upload` only shells out to `xcrun altool` and
doesn't touch newer code paths, so an upload succeeds against a stale
binary that lacks e.g. the `testflight` subcommand. Before relying on a
newly-added command, rebuild from `development`:

```sh
cargo build --release
# or, to be sure you're on the current branch's binary:
cargo install --path crates/cli --locked
```

`unrecognized subcommand` on a command that's been merged is the symptom;
the cure is a rebuild, not a workaround.

The Homebrew build (`brew install ascapi`) can lag too: the formula only
moves when a tagged release runs `release-homebrew.yml`. Check
`asc --version` against the latest tag, and use a local build for anything
merged since.

## Architecture notes

- Layering is `core` → `aso`/`pricing`/`iap`/`signing`/`reports` → `frontend` →
  `mcp` / `cli`. The non-Apple store backends `play`, `appgallery`, `msstore`,
  `admob` and `amazon` are siblings of `core`'s dependents: they use their own
  auth and error envelopes, so they don't depend on `core` either, and they
  feed `frontend` and `cli` directly. Don't add a dependency that points up or
  sideways; CI checks the lower crates build alone.
- The MCP tool set is declared by the `ascapi_mcp_tools!` macro
  (`crates/mcp/src/lib.rs`), which takes every tool name as a literal;
  `crates/mcp/src/server.rs` supplies them. Adding a tool means touching the
  macro, the invocation, and `requests.rs`.
- stdout belongs to the MCP JSON-RPC stream: nothing under a tool call may
  `println!`. Results sent to a model never contain private keys or
  certificate/profile bodies; return the path written instead. That is
  enforced by the result types in `crates/frontend`, so keep new result types
  free of key material rather than filtering at the edge.
- Destructive or irreversible operations stay CLI-only (certificate revoke,
  review submission, upload). Recreatable deletes may be MCP tools, annotated
  destructive.
- `.agents/plans/` holds design plans from past release sessions; check them
  before reworking upload or signing-identity behaviour.

## Credentials

The CLI needs an ASC API key: `--key-id`/`ASC_API_KEY`,
`--issuer-id`/`ASC_ISSUER_ID`, and the `.p8` at
`--private-key-path`/`ASC_PRIVATE_KEY_PATH` (defaults to
`~/.appstoreconnect/private_keys/AuthKey_<key-id>.p8`). `--mcp` resolves
credentials per tool call, so the server can list tools unconfigured.

### App Store Connect key location

`ascapi` itself defaults to `~/.appstoreconnect/private_keys/AuthKey_<key-id>.p8`.
Some sibling repos use a different default and can drift when two copies of
the same key id are on disk:

- `onde-store/scripts/build-ios.sh` and `smbcloud-browser/scripts/build-ios.sh`
  default to `~/private_keys/AuthKey_<id>.p8`.

A stale `AuthKey_<id>.p8` with the same id surfaces as an indistinguishable
401 on ASC API calls — ASC says "valid key id, signature doesn't verify."
`ascapi apps upload` dodges the half of the drift that goes through altool
by passing `--p8-file-path` explicitly (so altool can't search for a stale
key). For every other command the resolution rule is the one above; if a
401 appears where it shouldn't, the first thing to check is which `.p8`
both sides are actually reading. If you need the scripts to use a single
key file, set `ASC_PRIVATE_KEY_PATH` explicitly in the environment
instead of relying on either default.

## Finish-the-release recipe (TestFlight)

The shortest path from a signed `.pkg` to a TestFlight group:

1. **Upload:** `asc apps upload <PKG> --wait` (always passes
   `--p8-file-path`; never call `altool` by hand — its key search can pick a
   stale `AuthKey_<id>.p8` and fail with a 401).
2. **Poll to VALID:** `asc apps builds <APP_ID> --version <BUILD_NUMBER>`
   until `processingState` is `VALID`, then read the build id off the
   response. (`asc apps await-processing` is the non-blocking alternative
   to `--wait` if you're driving this from CI.)
3. **Beta-review contact details** (one-time per app):
   `asc testflight app-review-detail update ...`.
4. **Submit:** find the Public Link group with
   `asc testflight groups list <APP_ID>`, then either
   `groups add-build --build-id <BUILD_ID> <GROUP_ID>` or
   `app-review-submissions submit <BUILD_ID>`. Both are CLI-only — adding
   to an external group / submitting to Beta App Review can trigger review,
   which an MCP tool call shouldn't do unattended.

## Review submissions (CLI)

```sh
# GET /v1/appStoreVersions/{id}/build — the build attached to a version, or
# null (with "no build attached" on stderr). Run it before submitting.
asc app-store-versions build <APP_STORE_VERSION_ID>

# PATCH the version's build relationship, then read the build back and fail if
# it isn't the one requested. Prints the build's id, version, processingState
# and usesNonExemptEncryption. --no-verify skips the read-back; --dry-run
# stays offline.
asc app-store-versions set-build <APP_STORE_VERSION_ID> --build-id <BUILD_ID> [--no-verify]

# GET /v1/reviewSubmissions?filter[app]={id}
asc review-submissions list <APP_ID> [--platform <...>] [--state READY_FOR_REVIEW]

# Reuse the platform's open (READY_FOR_REVIEW) submission or create one, add
# the version as an item, then PATCH submitted: true. --dry-run reads and
# prints the plan. Refuses a version that is already WAITING_FOR_REVIEW,
# IN_REVIEW or live, before any write.
asc review-submissions submit <APP_ID> --version-id <APP_STORE_VERSION_ID>

# PATCH canceled: true, for a submission App Review hasn't picked up.
asc review-submissions cancel <SUBMISSION_ID>
```

The API is `ReviewSubmissionsApi` in `crates/aso/src/review_submission.rs`;
the plan/submit orchestration is `crates/frontend/src/review.rs`. Submitting is
CLI-only on purpose: it sends a build to App Review, which an MCP tool call
shouldn't do on a model's say-so.

## Google Play (CLI)

`crates/play` is the one non-Apple store backend. It does not depend on
`core`: Play authenticates with a service account (RS256 JWT exchanged at
`oauth2.googleapis.com/token`, scope `androidpublisher`) and has its own error
envelope. The key comes from `--play-service-account`,
`PLAY_SERVICE_ACCOUNT_JSON_PATH`, or the contents in `PLAY_SERVICE_ACCOUNT_JSON`.
`asc play` does not need the App Store Connect key.

Everything in Play happens inside an *edit*. Each command opens one, applies,
`validate`s, and commits only without `--dry-run`; a dry run prints the body
and deletes the edit. Writes read back after commit and fail on any difference.

```sh
asc play details get <PACKAGE>
asc play details update <PACKAGE> [--contact-website U] [--contact-email E] [--contact-phone P] [--default-language L]
asc play listings list <PACKAGE>
asc play listings update <PACKAGE> --locale en-US \
  --title-file t.txt --short-description-file s.txt --full-description-file d.txt
asc play images list <PACKAGE> --locale en-US --type phone-screenshots
asc play images replace <PACKAGE> --locale en-US --type phone-screenshots --file a.png --file b.png
asc play tracks get <PACKAGE> --track internal
asc play tracks set-notes <PACKAGE> --track internal --version-code 120 --locale en-US --notes-file n.txt
asc play bundles upload <PACKAGE> --file app.aab --track internal \
  [--status draft|completed] [--mapping-file mapping.txt] [--ack-install-warning]
asc play products list <PACKAGE>
asc play products create <PACKAGE> --id app.unlock --title "Unlock" --description "..." \
  --price 4.99 --language en-GB     # --dry-run prints the body and sends nothing
asc play products update <PACKAGE> <ID> [--title T] [--description D] [--language L] [--price 5.99 --currency USD]
asc play products activate|deactivate <PACKAGE> <ID> [--purchase-option buy]
```

Limits linted before sending: title 30, short description 80, full description
4000, release notes 500 characters per language; feature graphic exactly
1024x500, icon 512x512, screenshots 320 to 3840 px with at most 2:1 aspect.
`images replace` deletes the bucket and uploads the files in one edit, so a
failed upload keeps the old set. MCP exposes only the reads
(`play_listing_list`, `play_images_list`, `play_track_get`); every write stays
CLI-only, like review submission. `bundles upload` puts an `.aab` on a track in
one edit: it uploads, compares Play's SHA-256 with the local file's, optionally
attaches a ProGuard `mapping.txt`, replaces a `draft` or `inProgress` release on
the track (`completed` ones stay), commits and reads the track back. It prints
the `versionCode` Play assigned, for `tracks set-notes` or `tracks promote`. `bundles upload`, `tracks promote` and `tracks set-notes` take
`--changes-not-sent-for-review` for an app with rejected changes pending; Play rejects the flag
when nothing is pending, so it is opt-in. The
default status is `draft`. `--dry-run` is local only (the file is a zip with
`base/manifest/AndroidManifest.xml`, the mapping file exists) and needs no
credentials; it cannot report the version code. A real upload uses up its
version code permanently, even if the edit fails afterwards. One-time products are not inside an edit:
`products create` converts one price to every region
(`pricing:convertRegionPrices`), creates the product with `onetimeproducts.patch`
(`allowMissing`), activates its purchase option and reads it back; it refuses an
id that exists. Note the patch path is lowercase `onetimeproducts` while get,
list and the state change use `oneTimeProducts`.
`products update` reads the product, changes only the given fields and patches
with an `updateMask` and no `allowMissing`, so a mistyped id is a 404, not a new
product; a price change is converted again and only touches regions the product
already prices, keeping each region's availability. `activate` and `deactivate`
use the product's only purchase option (`--purchase-option` if there are
several) and read the state back. A `create` refused with a 4xx that mentions
billing gets a line pointing at `asc play bundles upload`, since Play wants a
build declaring `com.android.vending.BILLING` first; that match is covered by
unit tests only. The operations live in
`crates/frontend/src/play.rs`.

**New apps.** An app that has never been published is a draft app, and the API cannot take
it public. Creating the app, the content forms, and the first production or open-testing release
are Console steps. The API answers `Staged rollout is not permitted on draft app.` or
`Only releases with status draft may be created on draft app.` when you try. Do not retry with other
flags; send the release from Console. `products create` also needs an uploaded build that
declares `com.android.vending.BILLING`. The full order is in
[`docs/google-play-new-app.md`](../docs/google-play-new-app.md).

## AdMob (CLI)

`crates/admob` is a sibling of `crates/play` and does not depend on `core`. AdMob takes user OAuth
only: `auth.rs` runs the installed-app flow (PKCE, loopback redirect) and caches a refresh token at
`~/.config/asc/admob-token.json` (0600). The client JSON comes from `--admob-oauth-client` or
`ADMOB_OAUTH_CLIENT_JSON_PATH`. `Debug` impls redact secrets; keep it that way.

```bash
asc admob login
asc admob accounts
asc admob apps list
asc admob adunits list [--app ca-app-pub-...~...]
asc admob adunits create --app ... --name ... --format rewarded --reward-amount 50 --reward-item Semitones
```

`adunits create` (v1beta) is limited access and answers 403 without a grant; the client maps that to a
clear error. `create` reads the units back to confirm. MCP exposes only `admob_apps_list` and
`admob_adunits_list`. The SSV callback URL and GDPR messages are console-only. Setup and limits:
[`docs/admob.md`](../docs/admob.md). Shared code: `crates/frontend/src/admob.rs`.

## Microsoft Store (CLI)

`crates/msstore` is a sibling of `crates/play` and does not depend on `core`.
Auth is Entra client credentials (`login.microsoftonline.com/{tenant}/oauth2/token`,
resource `https://manage.devcenter.microsoft.com`), cached until expiry. The
credentials come from a dotenv file (`--msstore-env` or `MSSTORE_ENV_PATH`) with
`MSSTORE_TENANT_ID`, `MSSTORE_CLIENT_ID`, `MSSTORE_CLIENT_SECRET`,
`MSSTORE_SELLER_ID` and `MSSTORE_PRODUCT_ID`, or from the same variables set
directly. `asc msstore` does not need the App Store Connect key.

The package upload stays with CI. This only edits listing text, and it reuses
the pending submission (the CI draft that holds the MSIX) instead of replacing
it; a submission is created only when none is pending. A submission being
processed or certified is refused. Submissions are `serde_json::Value`, and only
the `baseListing` keys title, shortDescription, description, releaseNotes,
features and keywords are replaced, so packages and pricing round-trip. Commit
to certification is deliberately not implemented: it stays a Partner Center
click or the CI `commit_submission` input.

```sh
asc msstore app [--product-id 9P69PH1K7NXX]
asc msstore submissions status
asc msstore listings get --locale en-us
asc --dry-run msstore listings update --locale en-us \
  --title-file t.txt --short-description-file s.txt --description-file d.txt \
  --release-notes-file n.txt --features-file f.txt --keywords-file k.txt
```

`--dry-run` prints the diff and writes nothing; if it had to create a
submission, it deletes it again. After the PUT the listing is read back and
compared exactly. Limits linted before sending: title 256, short description
1000, description 10000, release notes 1500, up to 20 features of 200
characters, up to 7 search terms of 30 characters and 21 words in total; em
dashes and curly quotes warn. MCP exposes only the reads (`msstore_app_get`,
`msstore_submission_status`, `msstore_listing_get`). The operations live in
`crates/frontend/src/msstore.rs`.
