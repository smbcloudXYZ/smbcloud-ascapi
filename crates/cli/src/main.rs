use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use smbcloud_ascapi_appgallery::{
    AppInfoFields as AppGalleryInfoFields, FileType as AppGalleryFileType,
    ImageOrientation as AppGalleryOrientation, LanguageFields as AppGalleryLanguageFields,
    PhasedRelease as AppGalleryPhasedRelease, ReleaseTimeChange as AppGalleryReleaseTimeChange,
    Submit as AppGallerySubmit,
};
use smbcloud_ascapi_aso::age_rating;
use smbcloud_ascapi_aso::app::AppUpdateAttributes;
use smbcloud_ascapi_aso::app_info::AppInfoCategories;
use smbcloud_ascapi_aso::app_info_localization::{
    self, AppInfoLocalizationCreateAttributes, AppInfoLocalizationUpdateAttributes,
};
use smbcloud_ascapi_aso::app_screenshot_set::{
    AppScreenshotSetCreateAttributes, ScreenshotDisplayType,
};
use smbcloud_ascapi_aso::app_store_review_detail::{AppStoreReviewDetailWrite, NOTES_MAX_LEN};
use smbcloud_ascapi_aso::app_store_version::{
    AppStoreVersionCreateAttributes, AppStoreVersionUpdateFields, PhasedReleaseAction, Platform,
    ReleaseType,
};
use smbcloud_ascapi_aso::app_store_version_localization::{
    AppStoreVersionLocalizationAttributes, AppStoreVersionLocalizationCreateAttributes,
    AppStoreVersionLocalizationFields,
};
use smbcloud_ascapi_aso::beta_app_review_detail::BetaAppReviewDetailUpdate;
use smbcloud_ascapi_aso::build::{BuildFilter, BuildUpdateAttributes};
use smbcloud_ascapi_aso::bundle_id::{BundleIdCreateAttributes, BundleIdPlatform};
use smbcloud_ascapi_aso::prelude::*;
use smbcloud_ascapi_aso::user::{InviteRequest, UserRole};
use smbcloud_ascapi_core::{ApiKey, Client};
use smbcloud_ascapi_frontend::attach_build::attach_build;
use smbcloud_ascapi_frontend::await_processing::{
    answer_missing_compliance, await_processing, AwaitConfig,
};
use smbcloud_ascapi_frontend::release_controls;
use smbcloud_ascapi_frontend::review;
use smbcloud_ascapi_frontend::upload::{self, upload_package, validate_app, AltoolAuth, AltoolOp};
use smbcloud_ascapi_iap::in_app_purchase::{
    InAppPurchaseCreateAttributes, InAppPurchaseType, InAppPurchaseUpdateAttributes,
};
use smbcloud_ascapi_iap::localization::LocalizationUpdate;
use smbcloud_ascapi_iap::prelude::*;
use smbcloud_ascapi_msstore::ListingFields as MsStoreListingFields;
use smbcloud_ascapi_play::{
    Details as PlayDetails, ImageType as PlayImageType, ListingFields as PlayListingFields,
    Money as PlayMoney, NewProduct as PlayNewProduct,
};
use smbcloud_ascapi_pricing::app_price::PriceKind;
use smbcloud_ascapi_pricing::prelude::*;
use smbcloud_ascapi_reports::prelude::*;
use smbcloud_ascapi_reports::SalesReportRequest;
use smbcloud_ascapi_signing::certificate::{CertificateCreateAttributes, CertificateType};
use smbcloud_ascapi_signing::csr::generate_certificate_request;
use smbcloud_ascapi_signing::prelude::*;
use smbcloud_ascapi_signing::profile::{
    ProfileCreateAttributes, ProfileCreateRelationships, ProfileType,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

/// Add/update App Store Connect app metadata (apps, app infos, app store
/// versions, and their localizations) from the terminal or a script.
#[derive(Parser)]
#[command(name = "asc", version, about)]
struct Cli {
    /// App Store Connect API key ID (Users and Access → Integrations → App
    /// Store Connect API). Not required with `--mcp`, which resolves
    /// credentials per tool call so an unconfigured server can still list
    /// its tools.
    #[arg(long, env = "ASC_API_KEY")]
    key_id: Option<String>,

    /// App Store Connect API issuer ID (same page as the key).
    #[arg(long, env = "ASC_ISSUER_ID")]
    issuer_id: Option<String>,

    /// Run as an MCP server over stdio instead of executing a subcommand.
    ///
    /// stdout carries the JSON-RPC stream in this mode, so nothing else
    /// may be written to it.
    #[arg(long)]
    mcp: bool,

    /// Path to the key's .p8 private key file. Defaults to
    /// `~/.appstoreconnect/private_keys/AuthKey_<key-id>.p8`, matching
    /// Xcode's own convention.
    #[arg(long, env = "ASC_PRIVATE_KEY_PATH", global = true)]
    private_key_path: Option<PathBuf>,

    /// Print the request body that would be sent instead of sending it.
    /// Only affects commands that create or modify data.
    #[arg(long, global = true)]
    dry_run: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum AdmobCommand {
    /// Sign in with a browser once and cache the refresh token at
    /// ~/.config/asc/admob-token.json.
    Login,
    /// AdMob accounts the signed-in Google user can see.
    Accounts,
    /// Apps in the account.
    Apps {
        #[command(subcommand)]
        command: AdmobAppsCommand,
    },
    /// Ad units: list, or create a rewarded unit (limited access).
    Adunits {
        #[command(subcommand)]
        command: AdmobAdunitsCommand,
    },
}

#[derive(Subcommand)]
enum AdmobAppsCommand {
    /// List the account's apps with their `ca-app-pub-…~…` app IDs.
    List,
}

#[derive(Subcommand)]
enum AdmobAdunitsCommand {
    /// List ad units, optionally for one app.
    List {
        /// Only units of this app ID (`ca-app-pub-…~…`).
        #[arg(long)]
        app: Option<String>,
    },
    /// Create a rewarded ad unit. adUnits.create is limited access: without
    /// a grant from Google it answers 403, and the unit has to be created in
    /// the AdMob console. Honors --dry-run.
    Create {
        /// App ID (`ca-app-pub-…~…`), from `asc admob apps list`.
        #[arg(long)]
        app: String,
        #[arg(long)]
        name: String,
        /// Only `rewarded` is supported.
        #[arg(long, default_value = "rewarded")]
        format: String,
        #[arg(long)]
        reward_amount: u64,
        #[arg(long)]
        reward_item: String,
    },
}

#[derive(Subcommand)]
enum PlayDetailsCommand {
    /// Contact website, email, phone and default language.
    Get { package: String },
    /// Patch the details, then read them back from a fresh edit. Honors
    /// --dry-run.
    Update {
        package: String,
        #[arg(long)]
        contact_website: Option<String>,
        #[arg(long)]
        contact_email: Option<String>,
        #[arg(long)]
        contact_phone: Option<String>,
        /// BCP-47 tag, for example en-US.
        #[arg(long)]
        default_language: Option<String>,
    },
}

#[derive(Subcommand)]
enum PlayCommand {
    /// App details: contact website, email, phone, default language.
    Details {
        #[command(subcommand)]
        command: PlayDetailsCommand,
    },
    /// Localized store listing text (title, short and full description).
    Listings {
        #[command(subcommand)]
        command: PlayListingsCommand,
    },
    /// Listing images: screenshots, feature graphic, icon.
    Images {
        #[command(subcommand)]
        command: PlayImagesCommand,
    },
    /// Release notes on a track release.
    Tracks {
        #[command(subcommand)]
        command: PlayTracksCommand,
    },
    /// Upload an app bundle (.aab) to a track.
    Bundles {
        #[command(subcommand)]
        command: PlayBundlesCommand,
    },
    /// APKs Play generated from an uploaded bundle, including the universal
    /// APK signed with Play's app signing key that other stores ask for.
    GeneratedApks {
        #[command(subcommand)]
        command: PlayGeneratedApksCommand,
    },
    /// One-time products (in-app products): list, read, create, update, activate, deactivate.
    Products {
        #[command(subcommand)]
        command: PlayProductsCommand,
    },
    /// Auto-renewing subscriptions: list, read, create. The subscription's
    /// icon has no API; upload it in Play Console.
    Subscriptions {
        #[command(subcommand)]
        command: PlaySubscriptionsCommand,
    },
}

// Create carries many flags; boxing a clap subcommand field is not possible.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum PlaySubscriptionsCommand {
    /// Every subscription of the app, with its base plans and their state.
    List { package: String },
    /// One subscription by id, in full.
    Get { package: String, product_id: String },
    /// Create a subscription with one auto-renewing base plan, price it in
    /// every region from one price, and activate the base plan. Refuses an id
    /// that exists. With `--dry-run` it prints the body and sends nothing.
    Create {
        package: String,
        #[arg(long)]
        id: String,
        /// Shown on Play (at most 55 characters).
        #[arg(long)]
        title: String,
        /// At most 200 characters; Play does not show it to buyers.
        #[arg(long)]
        description: Option<String>,
        /// One benefit (at most 40 characters); repeat for up to four.
        #[arg(long)]
        benefit: Vec<String>,
        /// Price in `--currency` per billing period, for example 14.99.
        #[arg(long)]
        price: String,
        #[arg(long, default_value = "USD")]
        currency: String,
        /// Language of the listing; the app's default language.
        #[arg(long)]
        language: String,
        /// Base plan id (lowercase letters, digits and -).
        #[arg(long, default_value = "monthly")]
        base_plan_id: String,
        /// ISO 8601 billing period: P1W, P1M, P3M, P6M, P1Y.
        #[arg(long, default_value = "P1M")]
        billing_period: String,
        /// ISO 8601 grace period after a failed renewal, e.g. P3D. Leave it
        /// off for Play's default.
        #[arg(long)]
        grace_period: Option<String>,
    },
}

// The update commands carry many flags; boxing a clap subcommand field is not
// possible.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum AppGalleryCommand {
    /// Look up the AppGallery app id for a package name.
    AppId { package: String },
    /// Localized listing text: name, description, brief and release notes.
    Listings {
        #[command(subcommand)]
        command: AppGalleryListingsCommand,
    },
    /// Basic information: privacy links, category, countries, price and flags.
    Info {
        #[command(subcommand)]
        command: AppGalleryInfoCommand,
    },
    /// Upload and bind files: icon, screenshots, videos, promo images,
    /// certificates, VR assets, or the APK/AAB/RPK.
    #[command(alias = "images")]
    Files {
        #[command(subcommand)]
        command: AppGalleryFilesCommand,
    },
    /// Uploaded packages and whether they parsed.
    Packages {
        #[command(subcommand)]
        command: AppGalleryPackagesCommand,
    },
    /// Report whether the app depends on Google Mobile Services.
    Gms {
        app: String,
        /// true if the app needs GMS, false if it runs without it.
        #[arg(long, action = clap::ArgAction::Set)]
        needs_gms: bool,
    },
    /// Submit the app for review. Once approved it goes live (at
    /// --release-time if given). Check everything with --dry-run first.
    Submit {
        app: String,
        /// yyyy-MM-ddTHH:mm:ss+HHMM; released right after approval when unset.
        #[arg(long)]
        release_time: Option<String>,
        /// Note for the reviewer, 10-300 characters.
        #[arg(long, conflicts_with = "remark_file")]
        remark: Option<String>,
        #[arg(long)]
        remark_file: Option<PathBuf>,
        #[command(flatten)]
        phased: PhasedArgs,
    },
    /// Change a running phased release, or turn it into a full release.
    PhasedRelease {
        app: String,
        /// Release to the entire network instead; ignores the other flags.
        #[arg(long)]
        to_full: bool,
        /// SUSPEND or RELEASE.
        #[arg(long)]
        state: Option<String>,
        #[command(flatten)]
        phased: PhasedArgs,
    },
    /// Change when a version in Releasing state goes live.
    ReleaseTime {
        app: String,
        #[arg(long, conflicts_with = "at", required_unless_present = "at")]
        immediately: bool,
        /// yyyy-MM-ddTHH:mm:ss+HHMM
        #[arg(long)]
        at: Option<String>,
    },
}

/// The phased-release window. Setting any of these on `submit` makes it a
/// phased release, which needs a version already released.
#[derive(clap::Args)]
struct PhasedArgs {
    /// yyyy-MM-ddTHH:mm:ss+HHMM
    #[arg(long)]
    phased_start: Option<String>,
    /// yyyy-MM-ddTHH:mm:ss+HHMM
    #[arg(long)]
    phased_end: Option<String>,
    /// 0.00-100.00, no percent sign.
    #[arg(long)]
    phased_percent: Option<String>,
    /// Up to 500 characters.
    #[arg(long)]
    phased_description: Option<String>,
}

impl PhasedArgs {
    fn into_release(self, state: Option<String>) -> Option<AppGalleryPhasedRelease> {
        let any = self.phased_start.is_some()
            || self.phased_end.is_some()
            || self.phased_percent.is_some()
            || self.phased_description.is_some()
            || state.is_some();
        any.then_some(AppGalleryPhasedRelease {
            state,
            phased_release_start_time: self.phased_start,
            phased_release_end_time: self.phased_end,
            phased_release_percent: self.phased_percent,
            phased_release_description: self.phased_description,
        })
    }
}

#[derive(Subcommand)]
enum AppGalleryInfoCommand {
    /// Update basic information. The API needs --privacy-policy on every
    /// call; every other flag is left unchanged when omitted. Reads the
    /// privacy link back. With `--dry-run` nothing is sent.
    Update {
        app: String,
        #[arg(long)]
        privacy_policy: String,
        /// Default language, e.g. en-US.
        #[arg(long)]
        default_lang: Option<String>,
        /// Level-2 category id, e.g. 10000000 (Tools).
        #[arg(long)]
        category: Option<u32>,
        /// Level-3 category (tag) id, e.g. 15000005.
        #[arg(long)]
        category_tag: Option<u32>,
        /// Comma-separated country/region codes. Leave CN out to keep the
        /// app off the Chinese mainland.
        #[arg(long)]
        publish_country: Option<String>,
        /// 1 free, 0 paid (needs --price and --price-detail). Fixed after release.
        #[arg(long)]
        is_free: Option<u8>,
        /// {"countryCode":"price"}
        #[arg(long)]
        price: Option<String>,
        /// JSON array of {country, currency, price}.
        #[arg(long)]
        price_detail: Option<String>,
        /// Comma-separated in-app purchase types (1 activation ... 8 membership).
        #[arg(long)]
        tariff_type: Option<String>,
        #[arg(long)]
        developer_website: Option<String>,
        /// URL where users view, change and delete their personal data.
        #[arg(long)]
        privacy_rights_url: Option<String>,
        #[arg(long)]
        user_agreement_url: Option<String>,
        /// JSON, e.g. [{"deviceType":4,"appAdapters":"4,5"}] (4 phone, 5 tablet).
        #[arg(long)]
        device_types: Option<String>,
        /// 0 or 1.
        #[arg(long)]
        forced_update: Option<u8>,
        /// 0 or 1: let AppGallery fetch the package from the Internet.
        #[arg(long)]
        auto_download: Option<u8>,
        /// 0 or 1.
        #[arg(long)]
        family_share: Option<u8>,
        /// 0 or 1; the API defaults to 1.
        #[arg(long)]
        encrypted: Option<u8>,
        /// Games: 1 standalone, 2 online.
        #[arg(long)]
        net_type: Option<u8>,
        /// Games: 0 or 1.
        #[arg(long)]
        web_game: Option<u8>,
        /// Games: publication approval number.
        #[arg(long)]
        publication_number: Option<String>,
        /// Games, China only: Internet culture operation license number.
        #[arg(long)]
        culture_record_number: Option<String>,
        /// Trustlisted developers only.
        #[arg(long)]
        developer_name_cn: Option<String>,
        /// Trustlisted developers only.
        #[arg(long)]
        developer_name_en: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CliAppGalleryFileType {
    Icon,
    Screenshots,
    IntroVideo,
    PromoVideo,
    PromoImage,
    Package,
    AgentCertificate,
    ElectronicCertificate,
    CultureLicenseScreenshot,
    CultureLicense,
    VrCover,
    VrScreenshots,
    VrPromoImage,
    VrCoverLayered,
    #[value(name = "vr-promo-4x3")]
    VrPromo4x3,
    #[value(name = "vr-promo-1x1")]
    VrPromo1x1,
    VrPanorama,
}

impl From<CliAppGalleryFileType> for AppGalleryFileType {
    fn from(value: CliAppGalleryFileType) -> Self {
        match value {
            CliAppGalleryFileType::Icon => Self::Icon,
            CliAppGalleryFileType::Screenshots => Self::Screenshots,
            CliAppGalleryFileType::IntroVideo => Self::IntroVideo,
            CliAppGalleryFileType::PromoVideo => Self::PromoVideo,
            CliAppGalleryFileType::PromoImage => Self::PromoImage,
            CliAppGalleryFileType::Package => Self::Package,
            CliAppGalleryFileType::AgentCertificate => Self::AgentCertificate,
            CliAppGalleryFileType::ElectronicCertificate => Self::ElectronicCertificate,
            CliAppGalleryFileType::CultureLicenseScreenshot => Self::CultureLicenseScreenshot,
            CliAppGalleryFileType::CultureLicense => Self::CultureLicense,
            CliAppGalleryFileType::VrCover => Self::VrCover,
            CliAppGalleryFileType::VrScreenshots => Self::VrScreenshots,
            CliAppGalleryFileType::VrPromoImage => Self::VrPromoImage,
            CliAppGalleryFileType::VrCoverLayered => Self::VrCoverLayered,
            CliAppGalleryFileType::VrPromo4x3 => Self::VrPromo4x3,
            CliAppGalleryFileType::VrPromo1x1 => Self::VrPromo1x1,
            CliAppGalleryFileType::VrPanorama => Self::VrPanorama,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum CliAppGalleryOrientation {
    Portrait,
    Landscape,
}

impl From<CliAppGalleryOrientation> for AppGalleryOrientation {
    fn from(value: CliAppGalleryOrientation) -> Self {
        match value {
            CliAppGalleryOrientation::Portrait => Self::Portrait,
            CliAppGalleryOrientation::Landscape => Self::Landscape,
        }
    }
}

#[derive(Subcommand)]
enum AppGalleryFilesCommand {
    /// Upload files of one type, in display order, and bind them. Images
    /// and videos need --lang; that language's text is checked and written
    /// back if binding cleared it. With `--dry-run` it lists each file's size
    /// and SHA-256 and sends nothing.
    Upload {
        app: String,
        #[arg(long = "type", alias = "kind", value_enum)]
        file_type: CliAppGalleryFileType,
        #[arg(long)]
        lang: Option<String>,
        /// Screenshots: portrait or landscape.
        #[arg(long, value_enum)]
        orientation: Option<CliAppGalleryOrientation>,
        /// Videos: portrait or landscape.
        #[arg(long, value_enum)]
        video_orientation: Option<CliAppGalleryOrientation>,
        /// Packages: sensitive permission description.
        #[arg(long)]
        sensitive_permission_desc: Option<String>,
        /// Device type for visual assets on a multi-device app (4 phone).
        #[arg(long)]
        device_type: Option<u8>,
        /// Distribute the package to the Chinese mainland. Off by default.
        #[arg(long)]
        chinese_mainland: bool,
        /// The files. Videos alternate with their posters: video, poster, ...
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Subcommand)]
enum AppGalleryPackagesCommand {
    /// Packages uploaded for the app, newest first.
    List {
        app: String,
        /// First record, from 1.
        #[arg(long)]
        from: Option<u32>,
        /// Up to 100 (the API's default is 10).
        #[arg(long)]
        max: Option<u32>,
    },
    /// Parse status of packages: 0 normal, 1 parsing, 2 failed.
    Status {
        app: String,
        /// Package ids (pkgVersion from `packages list` or the upload).
        #[arg(required = true)]
        pkg_ids: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AppGalleryListingsCommand {
    /// App info and every language's text and assets, or one language's.
    /// `APP` is the numeric app id or the package name.
    List {
        app: String,
        #[arg(long)]
        lang: Option<String>,
    },
    /// Update one language's text (or add the language), then read it back.
    /// With `--dry-run` nothing is sent.
    Update {
        app: String,
        /// Language code such as en-US, zh-CN or id.
        #[arg(long)]
        lang: String,
        /// App name, up to 64 characters (required for a new language).
        #[arg(long, conflicts_with = "name_file")]
        name: Option<String>,
        #[arg(long)]
        name_file: Option<PathBuf>,
        /// Full description, up to 8000 characters.
        #[arg(long, conflicts_with = "description_file")]
        description: Option<String>,
        /// Read the description from a UTF-8 file; one trailing newline is dropped.
        #[arg(long)]
        description_file: Option<PathBuf>,
        /// Brief introduction, up to 80 characters.
        #[arg(long, conflicts_with = "brief_file")]
        brief: Option<String>,
        #[arg(long)]
        brief_file: Option<PathBuf>,
        /// Release notes, up to 500 characters.
        #[arg(long, conflicts_with = "release_notes_file")]
        release_notes: Option<String>,
        #[arg(long)]
        release_notes_file: Option<PathBuf>,
        /// 1 for the entire network (default) or 3 for a phased release.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=3))]
        release_type: Option<u8>,
    },
    /// Delete one language's listing. The default language cannot be deleted.
    Delete {
        app: String,
        #[arg(long)]
        lang: String,
    },
}

#[derive(Subcommand)]
enum PlayListingsCommand {
    /// Every localized listing of an app.
    List { package: String },
    /// Patch one locale's listing, then read it back. With `--dry-run` the
    /// edit is opened, the body printed, and the edit deleted.
    Update {
        package: String,
        #[arg(long)]
        locale: String,
        /// Title, up to 30 characters.
        #[arg(long, conflicts_with = "title_file")]
        title: Option<String>,
        /// Read the title from a UTF-8 file; one trailing newline is dropped.
        #[arg(long)]
        title_file: Option<PathBuf>,
        /// Short description, up to 80 characters.
        #[arg(long, conflicts_with = "short_description_file")]
        short_description: Option<String>,
        /// Read the short description from a UTF-8 file.
        #[arg(long)]
        short_description_file: Option<PathBuf>,
        /// Full description, up to 4000 characters.
        #[arg(long, conflicts_with = "full_description_file")]
        full_description: Option<String>,
        /// Read the full description from a UTF-8 file.
        #[arg(long)]
        full_description_file: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CliPlayImageType {
    PhoneScreenshots,
    SevenInchScreenshots,
    TenInchScreenshots,
    FeatureGraphic,
    Icon,
}

impl From<CliPlayImageType> for PlayImageType {
    fn from(value: CliPlayImageType) -> Self {
        match value {
            CliPlayImageType::PhoneScreenshots => Self::PhoneScreenshots,
            CliPlayImageType::SevenInchScreenshots => Self::SevenInchScreenshots,
            CliPlayImageType::TenInchScreenshots => Self::TenInchScreenshots,
            CliPlayImageType::FeatureGraphic => Self::FeatureGraphic,
            CliPlayImageType::Icon => Self::Icon,
        }
    }
}

#[derive(Subcommand)]
enum PlayImagesCommand {
    /// Images in one bucket of one locale.
    List {
        package: String,
        #[arg(long)]
        locale: String,
        #[arg(long = "type")]
        image_type: CliPlayImageType,
    },
    /// Replace a bucket with the given files, in order, in one edit: the old
    /// set is deleted and the new one uploaded, so a failed upload keeps the
    /// old set. Sizes are checked before anything is sent.
    Replace {
        package: String,
        #[arg(long)]
        locale: String,
        #[arg(long = "type")]
        image_type: CliPlayImageType,
        /// PNG or JPEG file; repeat for each image, in display order.
        #[arg(long = "file", required = true)]
        files: Vec<PathBuf>,
    },
}

#[derive(Subcommand)]
enum PlayTracksCommand {
    /// A track and its releases, with their release notes.
    Get {
        package: String,
        #[arg(long)]
        track: String,
    },
    /// Set one locale's release notes (up to 500 characters) on the release
    /// carrying a version code, then read the track back.
    SetNotes {
        package: String,
        #[arg(long)]
        track: String,
        #[arg(long)]
        version_code: String,
        #[arg(long)]
        locale: String,
        #[arg(
            long,
            conflicts_with = "notes_file",
            required_unless_present = "notes_file"
        )]
        notes: Option<String>,
        /// Read the notes from a UTF-8 file; one trailing newline is dropped.
        #[arg(long)]
        notes_file: Option<PathBuf>,
        /// Commit with changesNotSentForReview, for apps that have rejected
        /// changes pending.
        #[arg(long)]
        changes_not_sent_for_review: bool,
    },
    /// Promote a version code from one track to another, for example
    /// internal to production, in one edit. A staged rollout is the default
    /// shape: pass `--user-fraction 1.0` to release to everyone. With
    /// `--dry-run` the edit is deleted and the planned track is printed.
    Promote {
        package: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        version_code: String,
        /// Share of users to roll out to, above 0 and up to 1.0.
        #[arg(long, default_value_t = 1.0)]
        user_fraction: f64,
        /// Commit with changesNotSentForReview, for apps that have rejected
        /// changes pending.
        #[arg(long)]
        changes_not_sent_for_review: bool,
    },
    /// Change the rollout of a version code on a track, in one edit: a
    /// share of users, everyone, or a stop. A fraction is never lowered, and
    /// the track is read back after the commit. With `--dry-run` the edit is
    /// deleted and the planned track is printed.
    #[command(group(
        clap::ArgGroup::new("action")
            .required(true)
            .multiple(false)
            .args(["fraction", "complete", "halt"])
    ))]
    Rollout {
        package: String,
        #[arg(long, default_value = "production")]
        track: String,
        #[arg(long)]
        version_code: String,
        /// Roll out to this share of users, above 0 and up to 1.0 (1.0
        /// releases to everyone).
        #[arg(long)]
        fraction: Option<f64>,
        /// Release to everyone.
        #[arg(long)]
        complete: bool,
        /// Halt a staged rollout, keeping the fraction it reached.
        #[arg(long)]
        halt: bool,
        /// Commit with changesNotSentForReview, for apps that have rejected
        /// changes pending.
        #[arg(long)]
        changes_not_sent_for_review: bool,
    },
    /// The highest version code on any track, printed as a number. Play
    /// rejects an upload whose code is not above it.
    MaxVersionCode { package: String },
}

#[derive(Subcommand)]
enum PlayBundlesCommand {
    /// Upload an .aab and put it on a track as a new release, in one edit.
    /// Play's SHA-256 is compared with the local file's and the track is read
    /// back after the commit. A draft or inProgress release on the track is
    /// replaced; completed ones stay. The version code is printed so a script
    /// can chain `tracks set-notes` or `tracks promote`. A real upload uses up
    /// its version code for good. With `--dry-run` only local checks run and
    /// nothing is sent: the file is a zip with a base manifest, and the
    /// mapping file exists.
    Upload {
        package: String,
        /// The .aab to upload.
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        track: String,
        /// Release status on the track: draft (the default) or completed.
        #[arg(long, default_value = "draft")]
        status: String,
        /// ProGuard/R8 mapping.txt for the uploaded version code.
        #[arg(long)]
        mapping_file: Option<PathBuf>,
        /// Accept an install-time warning Play would otherwise refuse the
        /// bundle for.
        #[arg(long)]
        ack_install_warning: bool,
    },
}

#[derive(Subcommand)]
enum PlayGeneratedApksCommand {
    /// The generated APKs for a version code, one entry per signing
    /// certificate, as Play returns them.
    List {
        package: String,
        #[arg(long)]
        version_code: u64,
    },
    /// Download the universal APK for a version code. It is signed with the
    /// app signing key Play holds, not the upload key, which is what Xiaomi
    /// GetApps (PSV) and other stores ask for. The version code must be a
    /// bundle Play has processed; a draft release on internal testing is
    /// enough. Refuses to overwrite `--out`. With `--dry-run` it lists and
    /// writes nothing.
    DownloadUniversal {
        package: String,
        #[arg(long)]
        version_code: u64,
        /// Where to write the APK.
        #[arg(long)]
        out: PathBuf,
        /// SHA-256 of the signing certificate, when Play lists more than one.
        #[arg(long)]
        certificate: Option<String>,
    },
}

#[derive(Subcommand)]
enum PlayProductsCommand {
    /// Every one-time product of the app.
    List { package: String },
    /// One one-time product by id.
    Get { package: String, product_id: String },
    /// Create a one-time product, price it in every region from one price,
    /// and activate it. Refuses an id that exists. With `--dry-run` it prints
    /// the product body and sends nothing.
    Create {
        package: String,
        #[arg(long)]
        id: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        description: String,
        /// Price in `--currency`, for example 4.99. Play converts it to every
        /// other region, as Play Console does.
        #[arg(long)]
        price: String,
        #[arg(long, default_value = "USD")]
        currency: String,
        /// Language of the title and description; the app's default language.
        #[arg(long)]
        language: String,
        /// Purchase option id.
        #[arg(long, default_value = "buy")]
        option_id: String,
    },
    /// Change a product's title, description or price. Only the fields given
    /// change; the product must exist. With `--dry-run` it prints the patch
    /// body and sends nothing.
    Update {
        package: String,
        product_id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// Which listing's text to change; optional when the product has one.
        #[arg(long)]
        language: Option<String>,
        /// New price in `--currency`, converted to every region the product
        /// already prices.
        #[arg(long)]
        price: Option<String>,
        #[arg(long, default_value = "USD")]
        currency: String,
        /// Which purchase option a price change re-prices; optional when the
        /// product has one option.
        #[arg(long)]
        purchase_option: Option<String>,
    },
    /// Make a product buyable again. Without `--purchase-option`, uses the
    /// product's only option.
    Activate {
        package: String,
        product_id: String,
        #[arg(long)]
        purchase_option: Option<String>,
    },
    /// Stop selling a product. Without `--purchase-option`, uses the
    /// product's only option.
    Deactivate {
        package: String,
        product_id: String,
        #[arg(long)]
        purchase_option: Option<String>,
    },
}

#[derive(Subcommand)]
enum AmazonCommand {
    /// The app's open edit (the draft of the next release).
    Edits {
        #[command(subcommand)]
        command: AmazonEditsCommand,
    },
    /// APKs on the open edit.
    Apks {
        #[command(subcommand)]
        command: AmazonApksCommand,
    },
    /// Device targeting per APK (Fire tablets, Fire TV).
    Targeting {
        #[command(subcommand)]
        command: AmazonTargetingCommand,
    },
}

#[derive(Subcommand)]
enum AmazonEditsCommand {
    /// Print the open edit; prints `null` when there is none.
    Get { app_id: String },
    /// Open an edit; returns the existing one when there is already one.
    Create { app_id: String },
    /// Ask Amazon to validate the open edit. Submitting stays in the console.
    Validate { app_id: String },
    /// Discard the open edit.
    Delete { app_id: String },
}

#[derive(Subcommand)]
enum AmazonApksCommand {
    /// List the edit's APKs.
    List { app_id: String },
    /// Upload an APK. When the edit has one APK it is replaced (ETag +
    /// If-Match); with several, `--apk-id` must name the one to replace.
    Upload {
        app_id: String,
        /// The signed .apk.
        file: PathBuf,
        /// The APK to replace, from `apks list`.
        #[arg(long)]
        apk_id: Option<String>,
    },
    /// Remove an APK from the edit.
    Delete { app_id: String, apk_id: String },
}

#[derive(Subcommand)]
enum AmazonTargetingCommand {
    /// Print an APK's targeting.
    Get { app_id: String, apk_id: String },
    /// Replace an APK's targeting with a JSON document (read it with `get`
    /// first and change only the fields you mean to). The result is read back.
    Set {
        app_id: String,
        apk_id: String,
        /// Path to the JSON document.
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum OndeStoreCommand {
    /// Who the key belongs to
    Me,
    /// Your apps
    Apps {
        #[command(subcommand)]
        command: OndeStoreAppsCommand,
    },
    /// GitHub releases of the linked repository that can be imported
    Releases { app_id: String },
    /// Versions: import a release, submit it, release it. Approving a review is
    /// done in the browser.
    Versions {
        #[command(subcommand)]
        command: OndeStoreVersionsCommand,
    },
}

#[derive(Subcommand)]
// Built once, from the arguments.
#[allow(clippy::large_enum_variant)]
enum OndeStoreAppsCommand {
    /// Every app of the account
    List,
    /// One app with its versions and builds. APP_ID is its bundle ID.
    Get { app_id: String },
    /// Reserve a bundle ID and start a listing
    Create {
        #[arg(long)]
        bundle_id: String,
        #[arg(long)]
        name: String,
        /// productivity, developer, creativity, finance, education, lifestyle
        /// or music
        #[arg(long)]
        category: String,
    },
    /// Change the listing, the price or the countries. Only the options given
    /// are changed.
    Update {
        app_id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        subtitle: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long, conflicts_with = "description_file")]
        description: Option<String>,
        #[arg(long)]
        description_file: Option<PathBuf>,
        #[arg(long)]
        keywords: Option<String>,
        #[arg(long)]
        support_url: Option<String>,
        #[arg(long)]
        privacy_url: Option<String>,
        /// What the app's AI runs on: none, on-device or onde-cloud
        #[arg(long)]
        inference: Option<String>,
        /// "free", or euros such as 4.99
        #[arg(long)]
        price: Option<String>,
        /// "worldwide", or two-letter codes such as SE,NO
        #[arg(long)]
        countries: Option<String>,
    },
    /// Link the GitHub repository whose releases become builds (store operator
    /// only)
    SetSource {
        app_id: String,
        /// owner/name
        #[arg(long)]
        repo: String,
        /// The part of a release tag before the version, e.g. "app-v"
        #[arg(long, default_value = "")]
        tag_prefix: String,
    },
}

#[derive(clap::Args)]
struct OndeStoreVersion {
    app_id: String,
    version: String,
    /// stable or beta
    #[arg(long, default_value = "stable", value_parser = ["stable", "beta"])]
    channel: String,
}

#[derive(Subcommand)]
enum OndeStoreVersionsCommand {
    /// One version with its state and history
    Get(OndeStoreVersion),
    /// Make a version from a published GitHub release (store operator only)
    Import {
        app_id: String,
        /// The release's tag, e.g. "app-v1.2.0"
        #[arg(long)]
        tag: String,
        #[arg(long, default_value = "stable", value_parser = ["stable", "beta"])]
        channel: String,
    },
    /// What's New and the minimum macOS
    Update {
        #[command(flatten)]
        target: OndeStoreVersion,
        #[arg(long, conflicts_with = "whats_new_file")]
        whats_new: Option<String>,
        #[arg(long)]
        whats_new_file: Option<PathBuf>,
        #[arg(long)]
        minimum_macos: Option<String>,
    },
    /// Send the version to review
    Submit {
        #[command(flatten)]
        target: OndeStoreVersion,
        /// Release as soon as review approves
        #[arg(long)]
        auto_release: bool,
    },
    /// Take a version back that review hasn't started on
    Withdraw(OndeStoreVersion),
    /// Put an approved version on the store
    Release(OndeStoreVersion),
}

#[derive(Subcommand)]
enum XiaomiCommand {
    /// Orders in a window of up to 30 days (POST /third-api/order/v1/query).
    /// Xiaomi must allowlist the account first (overseas-dev@xiaomi.com);
    /// without it GetApps answers 999 "does not have … permission". At most
    /// one request a second. With `--dry-run` the signed request is printed
    /// instead of sent.
    Orders {
        /// Comma-separated package names; defaults to XIAOMI_PACKAGE.
        #[arg(long)]
        packages: Option<String>,
        /// Start: Unix seconds or YYYY-MM-DD (00:00 UTC).
        #[arg(long)]
        start: String,
        /// End: Unix seconds or YYYY-MM-DD (00:00 UTC). After the start.
        #[arg(long)]
        end: String,
        /// Comma-separated pricing regions, e.g. RO,ES.
        #[arg(long)]
        regions: Option<String>,
        /// Comma-separated payment states: 1 click to pay, 2 paid, 3 closed,
        /// 4 refund pending, 5 refund started, 6 refunded.
        #[arg(long)]
        pay_status: Option<String>,
        /// 0 normal, 1 test, 2 promotion, 3 incentive.
        #[arg(long)]
        pay_type: Option<i64>,
    },
    /// The APK upload address for XIAOMI_PACKAGE
    /// (GET /third-api/apk/v1/getUploadUrl). Uploads nothing. Useful as a
    /// credentials and signature check; signed URLs in the answer are cut to
    /// scheme, host and path.
    UploadUrl,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum MsStoreCommand {
    /// The app record, including its pending submission when a draft exists.
    App {
        /// Store product id; defaults to MSSTORE_PRODUCT_ID.
        #[arg(long)]
        product_id: Option<String>,
    },
    /// Submissions of the app.
    Submissions {
        #[command(subcommand)]
        command: MsStoreSubmissionsCommand,
    },
    /// Localized store listing text.
    Listings {
        #[command(subcommand)]
        command: MsStoreListingsCommand,
    },
    /// Add-ons (in-app products and subscriptions): list them and set their
    /// 300x300 store logo. Writes go into the add-on's pending submission and
    /// never commit it.
    Addons {
        #[command(subcommand)]
        command: MsStoreAddonsCommand,
    },
}

#[derive(Subcommand)]
enum MsStoreAddonsCommand {
    /// Every add-on of the app: Store id, product id, type, pending draft.
    List {
        /// Store product id of the app; defaults to MSSTORE_PRODUCT_ID.
        #[arg(long)]
        product_id: Option<String>,
    },
    /// Put a 300x300 PNG on an add-on's listing(s) as its logo, in the
    /// pending add-on submission (created from the last published one when
    /// there is none). Submit it in Partner Center afterwards.
    SetIcon {
        /// The add-on, by Store id or by the product id the app buys with
        /// (e.g. personal_pro_monthly).
        addon: String,
        #[arg(long)]
        file: PathBuf,
        /// Only this listing locale (e.g. en-us); every listing by default.
        #[arg(long)]
        locale: Option<String>,
        /// Store product id of the app; defaults to MSSTORE_PRODUCT_ID.
        #[arg(long)]
        product_id: Option<String>,
    },
}

#[derive(Subcommand)]
enum MsStoreSubmissionsCommand {
    /// Id and status of the pending submission, if any.
    Status {
        #[arg(long)]
        product_id: Option<String>,
    },
    /// The packages and listing locales of a submission: the pending one,
    /// else the last published one, unless `--submission-id` names one.
    Get {
        #[arg(long)]
        product_id: Option<String>,
        #[arg(long)]
        submission_id: Option<String>,
    },
    /// Send the pending submission to certification, then wait for the
    /// status to leave CommitStarted. A submission already committed is a
    /// no-op. With `--dry-run` the plan is printed and nothing is sent.
    Commit {
        #[arg(long)]
        product_id: Option<String>,
        /// Refuse unless a shipping package has this version, e.g. 1.3.2.0.
        /// Before the commit, an uploaded package still pending ingestion has
        /// no version in Partner Center, so it is matched by the version in
        /// its file name (siGit-1.3.2.0.msix). After the commit the Store's
        /// own version is compared exactly and a mismatch is an error.
        #[arg(long)]
        expect_package_version: Option<String>,
        /// How long to wait for the status to leave CommitStarted.
        #[arg(long, default_value_t = 120)]
        wait_seconds: u64,
    },
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum MsStoreListingsCommand {
    /// One locale's listing text, from the pending submission or, with no
    /// draft, the last published one.
    Get {
        #[arg(long)]
        product_id: Option<String>,
        #[arg(long)]
        locale: String,
    },
    /// Write listing text into the pending submission (one is created only
    /// when none exists), then read it back. Never commits to certification.
    /// With `--dry-run` the diff is printed and nothing is written.
    Update {
        #[arg(long)]
        product_id: Option<String>,
        #[arg(long)]
        locale: String,
        /// Title, up to 256 characters.
        #[arg(long, conflicts_with = "title_file")]
        title: Option<String>,
        /// Read the title from a UTF-8 file; one trailing newline is dropped.
        #[arg(long)]
        title_file: Option<PathBuf>,
        /// Short description, up to 1000 characters.
        #[arg(long, conflicts_with = "short_description_file")]
        short_description: Option<String>,
        #[arg(long)]
        short_description_file: Option<PathBuf>,
        /// Description, up to 10000 characters.
        #[arg(long, conflicts_with = "description_file")]
        description: Option<String>,
        #[arg(long)]
        description_file: Option<PathBuf>,
        /// Release notes, up to 1500 characters.
        #[arg(long, conflicts_with = "release_notes_file")]
        release_notes: Option<String>,
        #[arg(long)]
        release_notes_file: Option<PathBuf>,
        /// UTF-8 file with one feature per line (up to 20, 200 characters each).
        #[arg(long)]
        features_file: Option<PathBuf>,
        /// UTF-8 file with one search term per line (up to 7, 30 characters
        /// and 21 words in total).
        #[arg(long)]
        keywords_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum Command {
    /// Huawei AppGallery listing text. Uses an AppGallery Connect Service
    /// Account, not the App Store Connect key.
    #[command(name = "appgallery")]
    AppGallery {
        /// Path to the Service Account credential file (`*private.json`).
        /// Falls back to `APPGALLERY_SERVICE_ACCOUNT_JSON_PATH`, then to the
        /// contents in `APPGALLERY_SERVICE_ACCOUNT_JSON`.
        #[arg(long, global = true)]
        service_account: Option<PathBuf>,
        /// Sent as the `client_id` header when set. Falls back to
        /// `APPGALLERY_CLIENT_ID`.
        #[arg(long, global = true)]
        client_id: Option<String>,
        #[command(subcommand)]
        command: AppGalleryCommand,
    },
    /// AdMob accounts, apps and ad units. Uses a Google user OAuth sign-in
    /// (AdMob has no service accounts), not the App Store Connect key.
    Admob {
        /// Path to a Desktop-app OAuth client JSON. Falls back to
        /// `ADMOB_OAUTH_CLIENT_JSON_PATH`.
        #[arg(long, global = true)]
        admob_oauth_client: Option<PathBuf>,
        /// AdMob account (`pub-…`). Defaults to the only account the user has.
        #[arg(long, global = true)]
        account: Option<String>,
        #[command(subcommand)]
        command: AdmobCommand,
    },
    /// Google Play store listings: text, images, and release notes. Uses a
    /// Play service account, not the App Store Connect key.
    Play {
        /// Path to the Play service-account JSON key. Falls back to
        /// `PLAY_SERVICE_ACCOUNT_JSON_PATH`, then to the key contents in
        /// `PLAY_SERVICE_ACCOUNT_JSON`.
        #[arg(long, global = true)]
        play_service_account: Option<PathBuf>,
        #[command(subcommand)]
        command: PlayCommand,
    },
    /// Amazon Appstore (Fire tablets, Fire TV): edits, APKs and device
    /// targeting. Uses a Login with Amazon Security Profile, not the App
    /// Store Connect key. There is no submit: do that in the console.
    Amazon {
        /// JSON file `{"client_id": …, "client_secret": …}`. Falls back to
        /// `AMAZON_APPSTORE_CREDENTIALS_JSON_PATH`, then to the contents in
        /// `AMAZON_APPSTORE_CREDENTIALS_JSON`.
        #[arg(long, global = true)]
        credentials: Option<PathBuf>,
        #[command(subcommand)]
        command: AmazonCommand,
    },
    /// Microsoft Store listings: text on the app's pending submission. Uses
    /// Partner Center API credentials, not the App Store Connect key.
    Msstore {
        /// Dotenv file with the MSSTORE_* credentials. Falls back to
        /// `MSSTORE_ENV_PATH`, then to the MSSTORE_* variables themselves.
        #[arg(long, global = true)]
        msstore_env: Option<PathBuf>,
        #[command(subcommand)]
        command: MsStoreCommand,
    },
    /// Xiaomi GetApps: order queries and the APK upload address, through the
    /// signed developer interface. Uses the app's App ID and App Secret from
    /// the console, not the App Store Connect key. Listing, upload and
    /// submission are done in the console.
    Xiaomi {
        /// Dotenv file with the XIAOMI_* credentials. Falls back to
        /// `XIAOMI_ENV_PATH`, then to the XIAOMI_* variables themselves.
        #[arg(long, global = true)]
        xiaomi_env: Option<PathBuf>,
        #[command(subcommand)]
        command: XiaomiCommand,
    },
    /// Onde Store Connect: apps, listings, GitHub release imports, submission
    /// and release. Uses an API key from connect.ondestore.com, not the App
    /// Store Connect key.
    OndeStore {
        /// File holding the API key. Falls back to `ONDE_STORE_API_KEY`.
        #[arg(long, global = true)]
        key_file: Option<PathBuf>,
        /// Another host, for testing. Defaults to connect.ondestore.com.
        #[arg(long, global = true)]
        url: Option<String>,
        #[command(subcommand)]
        command: OndeStoreCommand,
    },
    /// Look up apps by bundle ID, or a specific app by its ASC app ID.
    Apps {
        #[command(subcommand)]
        command: AppsCommand,
    },
    /// Team members and invitations. Needs a key with the Admin role.
    Users {
        #[command(subcommand)]
        command: UsersCommand,
    },
    /// Register or look up bundle identifiers.
    BundleIds {
        #[command(subcommand)]
        command: BundleIdsCommand,
    },
    /// Per-platform App Store Version records for an app — create one to
    /// add a new platform (e.g. visionOS) to an existing app.
    AppStoreVersions {
        #[command(subcommand)]
        command: AppStoreVersionsCommand,
    },
    /// The App Review Information of an App Store Version: contact, demo
    /// account and notes for the reviewer.
    AppStoreReviewDetails {
        #[command(subcommand)]
        command: AppStoreReviewDetailsCommand,
    },
    /// Send an App Store Version to App Review, see what's waiting, or
    /// withdraw a submission that hasn't been reviewed yet.
    ReviewSubmissions {
        #[command(subcommand)]
        command: ReviewSubmissionsCommand,
    },
    /// The category ids an app can be listed under.
    AppCategories {
        #[command(subcommand)]
        command: AppCategoriesCommand,
    },
    /// The app-wide record behind a listing: categories and age rating.
    AppInfos {
        #[command(subcommand)]
        command: AppInfosCommand,
    },
    /// Localized name/subtitle for an app's AppInfo.
    AppInfoLocalizations {
        #[command(subcommand)]
        command: AppInfoLocalizationsCommand,
    },
    /// Localized description/keywords/etc for an App Store Version.
    AppStoreVersionLocalizations {
        #[command(subcommand)]
        command: AppStoreVersionLocalizationsCommand,
    },
    /// Per-device-class screenshot buckets on an App Store Version
    /// Localization — create one, then add images to it with
    /// `app-screenshots upload`.
    AppScreenshotSets {
        #[command(subcommand)]
        command: AppScreenshotSetsCommand,
    },
    /// Screenshot image binaries within an AppScreenshotSet.
    AppScreenshots {
        #[command(subcommand)]
        command: AppScreenshotsCommand,
    },
    /// What an app costs, per territory — the manual price a human set
    /// and the automatic ones Apple converted it into.
    AppPrices {
        #[command(subcommand)]
        command: AppPricesCommand,
    },
    /// In-app purchases (one-time products, not subscriptions): create
    /// one, localize it, price it, choose its territories and upload the
    /// App Review screenshot.
    InAppPurchases {
        #[command(subcommand)]
        command: InAppPurchasesCommand,
    },
    /// Auto-renewable subscriptions: list them through their groups, set
    /// their text, price, review note and screenshot, and upload the
    /// promotional image.
    Subscriptions {
        #[command(subcommand)]
        command: SubscriptionsCommand,
    },
    /// Signing certificates: list what the team holds, issue a new one, or
    /// revoke an old one.
    Certificates {
        #[command(subcommand)]
        command: CertificatesCommand,
    },
    /// Provisioning profiles: what a bundle ID is allowed to claim, and
    /// which certificates may sign it. Create a new one after changing an
    /// App ID's capabilities — existing profiles never pick the change up.
    Profiles {
        #[command(subcommand)]
        command: ProfilesCommand,
    },
    /// Download account-level App Store sales reports as JSON.
    SalesReports {
        #[command(subcommand)]
        command: SalesReportsCommand,
    },
    /// Manage TestFlight beta testing: groups, review details, and review submissions.
    Testflight {
        #[command(subcommand)]
        command: TestflightCommand,
    },
    /// Local signing health checks that compare this machine against App
    /// Store Connect. macOS only — they read the login keychain.
    #[cfg(target_os = "macos")]
    Signing {
        #[command(subcommand)]
        command: SigningCommand,
    },
}

async fn run_appgallery(
    service_account: Option<&std::path::Path>,
    client_id: Option<&str>,
    command: AppGalleryCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::appgallery;
    let client = appgallery::appgallery_client(service_account, client_id)
        .map_err(|e| anyhow::anyhow!(e))?;
    let fail = |e: String| anyhow::anyhow!(e);
    let flag = |label: &str, dry: bool| {
        if dry {
            println!("# dry run: nothing was sent; {label}:");
        }
    };
    match command {
        AppGalleryCommand::AppId { package } => print_json(
            &client
                .app_ids_for_packages(&[package.as_str()])
                .await
                .map_err(|e| anyhow::anyhow!(e))?,
        ),
        AppGalleryCommand::Info { command } => match command {
            AppGalleryInfoCommand::Update {
                app,
                privacy_policy,
                default_lang,
                category,
                category_tag,
                publish_country,
                is_free,
                price,
                price_detail,
                tariff_type,
                developer_website,
                privacy_rights_url,
                user_agreement_url,
                device_types,
                forced_update,
                auto_download,
                family_share,
                encrypted,
                net_type,
                web_game,
                publication_number,
                culture_record_number,
                developer_name_cn,
                developer_name_en,
            } => {
                let device_types = device_types
                    .map(|json| serde_json::from_str(&json))
                    .transpose()
                    .context("--device-types must be JSON")?;
                let fields = AppGalleryInfoFields {
                    privacy_policy,
                    default_lang,
                    child_type: category,
                    grand_child_type: category_tag,
                    app_net_type: net_type,
                    is_free,
                    price,
                    price_detail,
                    publish_country,
                    is_app_forced_update: forced_update,
                    hispace_auto_down: auto_download,
                    app_tariff_type: tariff_type,
                    publication_number,
                    culture_record_number,
                    developer_name_cn,
                    developer_name_en,
                    developer_website,
                    family_share_tag: family_share,
                    device_types,
                    web_game_flag: web_game,
                    privacy_rights_url,
                    user_agreement_url,
                    encrypted,
                };
                let result = appgallery::update_basic_info(&client, &app, fields, None, dry_run)
                    .await
                    .map_err(fail)?;
                flag("body that would be sent", result.dry_run);
                print_json(&result)
            }
        },
        AppGalleryCommand::Files { command } => match command {
            AppGalleryFilesCommand::Upload {
                app,
                file_type,
                lang,
                orientation,
                video_orientation,
                sensitive_permission_desc,
                device_type,
                chinese_mainland,
                files,
            } => {
                let options = appgallery::UploadOptions {
                    lang,
                    image_orientation: orientation.map(Into::into),
                    video_orientation: video_orientation.map(Into::into),
                    sensitive_permission_desc,
                    device_type,
                    chinese_mainland,
                };
                let result = appgallery::upload_files(
                    &client,
                    &app,
                    file_type.into(),
                    &files,
                    &options,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                flag("files that would be uploaded", result.dry_run);
                print_json(&result)
            }
        },
        AppGalleryCommand::Packages { command } => match command {
            AppGalleryPackagesCommand::List { app, from, max } => print_json(
                &appgallery::package_list(&client, &app, from, max)
                    .await
                    .map_err(fail)?,
            ),
            AppGalleryPackagesCommand::Status { app, pkg_ids } => print_json(
                &appgallery::package_status(&client, &app, &pkg_ids)
                    .await
                    .map_err(fail)?,
            ),
        },
        AppGalleryCommand::Gms { app, needs_gms } => {
            let result = appgallery::set_gms_dependency(&client, &app, needs_gms, dry_run)
                .await
                .map_err(fail)?;
            flag("body that would be sent", result.dry_run);
            print_json(&result)
        }
        AppGalleryCommand::Submit {
            app,
            release_time,
            remark,
            remark_file,
            phased,
        } => {
            let options = AppGallerySubmit {
                release_time,
                remark: text_arg(remark, remark_file, "--remark-file")?,
                phased: phased.into_release(None),
            };
            let result = appgallery::submit(&client, &app, options, dry_run)
                .await
                .map_err(fail)?;
            flag("submission that would be sent", result.dry_run);
            print_json(&result)
        }
        AppGalleryCommand::PhasedRelease {
            app,
            to_full,
            state,
            phased,
        } => {
            let release = phased.into_release(state).unwrap_or_default();
            let result =
                appgallery::update_phased_release(&client, &app, release, to_full, dry_run)
                    .await
                    .map_err(fail)?;
            flag("body that would be sent", result.dry_run);
            print_json(&result)
        }
        AppGalleryCommand::ReleaseTime {
            app,
            immediately,
            at,
        } => {
            let change = match (immediately, at) {
                (true, _) => AppGalleryReleaseTimeChange::Immediately,
                (false, Some(at)) => AppGalleryReleaseTimeChange::At(at),
                (false, None) => anyhow::bail!("pass --immediately or --at"),
            };
            let result = appgallery::update_release_time(&client, &app, change, dry_run)
                .await
                .map_err(fail)?;
            flag("body that would be sent", result.dry_run);
            print_json(&result)
        }
        AppGalleryCommand::Listings { command } => match command {
            AppGalleryListingsCommand::List { app, lang } => print_json(
                &appgallery::read_listings(&client, &app, lang.as_deref())
                    .await
                    .map_err(fail)?,
            ),
            AppGalleryListingsCommand::Update {
                app,
                lang,
                name,
                name_file,
                description,
                description_file,
                brief,
                brief_file,
                release_notes,
                release_notes_file,
                release_type,
            } => {
                let fields = AppGalleryLanguageFields {
                    lang,
                    app_name: text_arg(name, name_file, "--name-file")?,
                    app_desc: text_arg(description, description_file, "--description-file")?,
                    brief_info: text_arg(brief, brief_file, "--brief-file")?,
                    new_features: text_arg(
                        release_notes,
                        release_notes_file,
                        "--release-notes-file",
                    )?,
                };
                let result =
                    appgallery::update_language(&client, &app, fields, release_type, dry_run)
                        .await
                        .map_err(fail)?;
                flag("body that would be sent", result.dry_run);
                print_json(&result)
            }
            AppGalleryListingsCommand::Delete { app, lang } => {
                let result = appgallery::delete_language(&client, &app, &lang, dry_run)
                    .await
                    .map_err(fail)?;
                print_json(&result)
            }
        },
    }
}

/// One non-empty trimmed line per entry, from a UTF-8 file.
fn lines_arg(file: Option<PathBuf>, flag: &str) -> Result<Option<Vec<String>>> {
    let Some(path) = file else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("{flag}: cannot read {} as UTF-8 text", path.display()))?;
    Ok(Some(
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
    ))
}

async fn run_amazon(
    credentials: Option<&std::path::Path>,
    command: AmazonCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::amazon;
    let client = amazon::amazon_client(credentials).map_err(|e| anyhow::anyhow!(e))?;
    let fail = |e: String| anyhow::anyhow!(e);
    match command {
        AmazonCommand::Edits { command } => match command {
            AmazonEditsCommand::Get { app_id } => {
                print_json(&amazon::edit_get(&client, &app_id).await.map_err(fail)?)
            }
            AmazonEditsCommand::Create { app_id } => print_json(
                &amazon::edit_create(&client, &app_id, dry_run)
                    .await
                    .map_err(fail)?,
            ),
            AmazonEditsCommand::Validate { app_id } => print_json(
                &amazon::edit_validate(&client, &app_id)
                    .await
                    .map_err(fail)?,
            ),
            AmazonEditsCommand::Delete { app_id } => print_json(
                &amazon::edit_delete(&client, &app_id, dry_run)
                    .await
                    .map_err(fail)?,
            ),
        },
        AmazonCommand::Apks { command } => match command {
            AmazonApksCommand::List { app_id } => {
                print_json(&amazon::apk_list(&client, &app_id).await.map_err(fail)?)
            }
            AmazonApksCommand::Upload {
                app_id,
                file,
                apk_id,
            } => print_json(
                &amazon::apk_upload(&client, &app_id, &file, apk_id.as_deref(), dry_run)
                    .await
                    .map_err(fail)?,
            ),
            AmazonApksCommand::Delete { app_id, apk_id } => print_json(
                &amazon::apk_delete(&client, &app_id, &apk_id, dry_run)
                    .await
                    .map_err(fail)?,
            ),
        },
        AmazonCommand::Targeting { command } => match command {
            AmazonTargetingCommand::Get { app_id, apk_id } => print_json(
                &amazon::targeting_get(&client, &app_id, &apk_id)
                    .await
                    .map_err(fail)?,
            ),
            AmazonTargetingCommand::Set {
                app_id,
                apk_id,
                file,
            } => {
                let text = std::fs::read_to_string(&file)
                    .with_context(|| format!("reading {}", file.display()))?;
                let document: serde_json::Value = serde_json::from_str(&text)
                    .with_context(|| format!("{} is not valid JSON", file.display()))?;
                print_json(
                    &amazon::targeting_set(&client, &app_id, &apk_id, document, dry_run)
                        .await
                        .map_err(fail)?,
                )
            }
        },
    }
}

/// The text itself, or what the file holds.
fn text_or_file(text: Option<String>, file: Option<PathBuf>) -> Result<Option<String>> {
    match file {
        Some(path) => Ok(Some(
            std::fs::read_to_string(&path).with_context(|| format!("reading {path:?}"))?,
        )),
        None => Ok(text),
    }
}

fn fields<const N: usize>(
    pairs: [(&str, Option<String>); N],
) -> serde_json::Map<String, serde_json::Value> {
    pairs
        .into_iter()
        .filter_map(|(key, value)| value.map(|v| (key.to_string(), v.into())))
        .collect()
}

async fn run_onde_store(
    key_file: Option<&std::path::Path>,
    url: Option<&str>,
    command: OndeStoreCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::ondestore::{self, Step};
    let client = ondestore::ondestore_client(key_file, url).map_err(|e| anyhow::anyhow!(e))?;
    let value = match command {
        OndeStoreCommand::Me => ondestore::me(&client).await,
        OndeStoreCommand::Releases { app_id } => ondestore::releases(&client, &app_id).await,
        OndeStoreCommand::Apps { command } => match command {
            OndeStoreAppsCommand::List => ondestore::list_apps(&client).await,
            OndeStoreAppsCommand::Get { app_id } => ondestore::get_app(&client, &app_id).await,
            OndeStoreAppsCommand::Create {
                bundle_id,
                name,
                category,
            } => ondestore::create_app(&client, &bundle_id, &name, &category, dry_run).await,
            OndeStoreAppsCommand::Update {
                app_id,
                name,
                subtitle,
                category,
                description,
                description_file,
                keywords,
                support_url,
                privacy_url,
                inference,
                price,
                countries,
            } => {
                let listing = fields([
                    ("name", name),
                    ("subtitle", subtitle),
                    ("category", category),
                    ("description", text_or_file(description, description_file)?),
                    ("keywords", keywords),
                    ("supportUrl", support_url),
                    ("privacyUrl", privacy_url),
                    ("inference", inference),
                ]);
                let mut pricing = serde_json::Map::new();
                if let Some(price) = price {
                    let value = if price == "free" {
                        serde_json::json!({"kind": "free"})
                    } else {
                        serde_json::json!({"kind": "paid", "amount": price})
                    };
                    pricing.insert("price".into(), value);
                }
                if let Some(countries) = countries {
                    let value = if countries == "worldwide" {
                        serde_json::json!({"kind": "worldwide"})
                    } else {
                        let codes: Vec<String> = countries
                            .split(',')
                            .map(|code| code.trim().to_ascii_uppercase())
                            .collect();
                        serde_json::json!({"kind": "countries", "codes": codes})
                    };
                    pricing.insert("availability".into(), value);
                }
                ondestore::update_app(&client, &app_id, listing, pricing, dry_run).await
            }
            OndeStoreAppsCommand::SetSource {
                app_id,
                repo,
                tag_prefix,
            } => ondestore::set_source(&client, &app_id, &repo, &tag_prefix, dry_run).await,
        },
        OndeStoreCommand::Versions { command } => {
            let step = |target: OndeStoreVersion, step: Step| {
                let client = &client;
                async move {
                    ondestore::step_version(
                        client,
                        &target.app_id,
                        &target.channel,
                        &target.version,
                        step,
                        dry_run,
                    )
                    .await
                }
            };
            match command {
                OndeStoreVersionsCommand::Get(t) => {
                    ondestore::get_version(&client, &t.app_id, &t.channel, &t.version).await
                }
                OndeStoreVersionsCommand::Import {
                    app_id,
                    tag,
                    channel,
                } => ondestore::import_version(&client, &app_id, &channel, &tag, dry_run).await,
                OndeStoreVersionsCommand::Update {
                    target,
                    whats_new,
                    whats_new_file,
                    minimum_macos,
                } => {
                    let changes = fields([
                        ("whatsNew", text_or_file(whats_new, whats_new_file)?),
                        ("minimumMacOS", minimum_macos),
                    ]);
                    ondestore::update_version(
                        &client,
                        &target.app_id,
                        &target.channel,
                        &target.version,
                        changes,
                        dry_run,
                    )
                    .await
                }
                OndeStoreVersionsCommand::Submit {
                    target,
                    auto_release,
                } => step(target, Step::Submit { auto_release }).await,
                OndeStoreVersionsCommand::Withdraw(target) => step(target, Step::Withdraw).await,
                OndeStoreVersionsCommand::Release(target) => step(target, Step::Release).await,
            }
        }
    };
    print_json(&value.map_err(|e| anyhow::anyhow!(e))?)
}

async fn run_xiaomi(
    env_path: Option<&std::path::Path>,
    command: XiaomiCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::xiaomi;
    let client = xiaomi::xiaomi_client(env_path).map_err(|e| anyhow::anyhow!(e))?;
    let fail = |e: String| anyhow::anyhow!(e);
    match command {
        XiaomiCommand::Orders {
            packages,
            start,
            end,
            regions,
            pay_status,
            pay_type,
        } => {
            let query = smbcloud_ascapi_xiaomi::OrderQuery {
                pkgs: packages.unwrap_or_else(|| client.package().to_string()),
                regions,
                pay_status,
                pay_type,
                start_timestamp: xiaomi::parse_time(&start).map_err(fail)?,
                end_timestamp: xiaomi::parse_time(&end).map_err(fail)?,
            };
            print_json(
                &xiaomi::orders(&client, &query, dry_run)
                    .await
                    .map_err(fail)?,
            )
        }
        XiaomiCommand::UploadUrl => {
            print_json(&xiaomi::upload_url(&client, dry_run).await.map_err(fail)?)
        }
    }
}

async fn run_msstore(
    env_path: Option<&std::path::Path>,
    command: MsStoreCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::msstore;
    let client = msstore::msstore_client(env_path).map_err(|e| anyhow::anyhow!(e))?;
    let fail = |e: String| anyhow::anyhow!(e);
    match command {
        MsStoreCommand::App { product_id } => print_json(
            &msstore::read_app(&client, product_id.as_deref())
                .await
                .map_err(fail)?,
        ),
        MsStoreCommand::Addons { command } => match command {
            MsStoreAddonsCommand::List { product_id } => print_json(
                &msstore::read_addons(&client, product_id.as_deref())
                    .await
                    .map_err(fail)?,
            ),
            MsStoreAddonsCommand::SetIcon {
                addon,
                file,
                locale,
                product_id,
            } => {
                let result = msstore::set_addon_icon(
                    &client,
                    product_id.as_deref(),
                    &addon,
                    &file,
                    locale.as_deref(),
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was changed:");
                }
                print_json(&result)
            }
        },
        MsStoreCommand::Submissions { command } => match command {
            MsStoreSubmissionsCommand::Status { product_id } => print_json(
                &msstore::submission_status(&client, product_id.as_deref())
                    .await
                    .map_err(fail)?,
            ),
            MsStoreSubmissionsCommand::Commit {
                product_id,
                expect_package_version,
                wait_seconds,
            } => {
                let result = msstore::commit_pending(
                    &client,
                    product_id.as_deref(),
                    expect_package_version.as_deref(),
                    wait_seconds,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was committed; plan:");
                }
                print_json(&result)
            }
            MsStoreSubmissionsCommand::Get {
                product_id,
                submission_id,
            } => print_json(
                &msstore::read_submission(&client, product_id.as_deref(), submission_id.as_deref())
                    .await
                    .map_err(fail)?,
            ),
        },
        MsStoreCommand::Listings { command } => match command {
            MsStoreListingsCommand::Get { product_id, locale } => print_json(
                &msstore::read_listing(&client, product_id.as_deref(), &locale)
                    .await
                    .map_err(fail)?,
            ),
            MsStoreListingsCommand::Update {
                product_id,
                locale,
                title,
                title_file,
                short_description,
                short_description_file,
                description,
                description_file,
                release_notes,
                release_notes_file,
                features_file,
                keywords_file,
            } => {
                let fields = MsStoreListingFields {
                    title: text_arg(title, title_file, "--title-file")?,
                    short_description: text_arg(
                        short_description,
                        short_description_file,
                        "--short-description-file",
                    )?,
                    description: text_arg(description, description_file, "--description-file")?,
                    release_notes: text_arg(
                        release_notes,
                        release_notes_file,
                        "--release-notes-file",
                    )?,
                    features: lines_arg(features_file, "--features-file")?,
                    keywords: lines_arg(keywords_file, "--keywords-file")?,
                };
                let result = msstore::update_listing(
                    &client,
                    product_id.as_deref(),
                    &locale,
                    fields,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                for warning in &result.warnings {
                    eprintln!("warning: {warning}");
                }
                if result.dry_run {
                    println!("# dry run: nothing was written; changes that would be made:");
                }
                print_json(&result)
            }
        },
    }
}

async fn run_admob(
    oauth_client: Option<&std::path::Path>,
    account: Option<&str>,
    command: AdmobCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::admob;
    let fail = |e: String| anyhow::anyhow!(e);
    // Sign-in and the dry run need no API call, so no cached token either.
    if let AdmobCommand::Login = command {
        println!("{}", admob::login(oauth_client).await.map_err(fail)?);
        return Ok(());
    }
    if let AdmobCommand::Adunits {
        command:
            AdmobAdunitsCommand::Create {
                app,
                name,
                format,
                reward_amount,
                reward_item,
            },
    } = &command
    {
        let body =
            admob::plan_create(app, name, format, *reward_amount, reward_item).map_err(fail)?;
        if dry_run {
            println!("# dry run: nothing was sent; body that would be POSTed to adUnits.create:");
            return print_json(&body);
        }
    }
    let client = admob::admob_client(oauth_client).map_err(fail)?;
    match command {
        AdmobCommand::Login => unreachable!("handled above"),
        AdmobCommand::Accounts => print_json(&admob::list_accounts(&client).await.map_err(fail)?),
        AdmobCommand::Apps {
            command: AdmobAppsCommand::List,
        } => print_json(&admob::list_apps(&client, account).await.map_err(fail)?),
        AdmobCommand::Adunits { command } => match command {
            AdmobAdunitsCommand::List { app } => print_json(
                &admob::list_ad_units(&client, account, app.as_deref())
                    .await
                    .map_err(fail)?,
            ),
            AdmobAdunitsCommand::Create {
                app,
                name,
                format,
                reward_amount,
                reward_item,
            } => {
                let body = admob::plan_create(&app, &name, &format, reward_amount, &reward_item)
                    .map_err(fail)?;
                print_json(
                    &admob::create_ad_unit(&client, account, &body)
                        .await
                        .map_err(fail)?,
                )
            }
        },
    }
}

async fn run_play(
    service_account: Option<&std::path::Path>,
    command: PlayCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_frontend::play;
    // A bundle dry run is local: no credentials needed, nothing sent.
    if let PlayCommand::Bundles {
        command:
            PlayBundlesCommand::Upload {
                package,
                file,
                track,
                status,
                mapping_file,
                ack_install_warning,
            },
    } = &command
    {
        if dry_run {
            let plan = play::plan_bundle_upload(
                package,
                track,
                file,
                status,
                mapping_file.as_deref(),
                *ack_install_warning,
            )
            .map_err(|e| anyhow::anyhow!(e))?;
            println!(
                "# dry run: nothing was sent; the version code is assigned by Play on upload:"
            );
            return print_json(&plan);
        }
    }
    let client = play::play_client(service_account).map_err(|e| anyhow::anyhow!(e))?;
    let fail = |e: String| anyhow::anyhow!(e);
    match command {
        PlayCommand::Details { command } => match command {
            PlayDetailsCommand::Get { package } => {
                print_json(&play::read_details(&client, &package).await.map_err(fail)?)
            }
            PlayDetailsCommand::Update {
                package,
                contact_website,
                contact_email,
                contact_phone,
                default_language,
            } => {
                let details = PlayDetails {
                    contact_website,
                    contact_email,
                    contact_phone,
                    default_language,
                };
                let result = play::update_details(&client, &package, details, dry_run)
                    .await
                    .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was committed; body that would be sent:");
                }
                print_json(&result)
            }
        },
        PlayCommand::Listings { command } => match command {
            PlayListingsCommand::List { package } => {
                print_json(&play::read_listings(&client, &package).await.map_err(fail)?)
            }
            PlayListingsCommand::Update {
                package,
                locale,
                title,
                title_file,
                short_description,
                short_description_file,
                full_description,
                full_description_file,
            } => {
                let fields = PlayListingFields {
                    title: text_arg(title, title_file, "--title-file")?,
                    short_description: text_arg(
                        short_description,
                        short_description_file,
                        "--short-description-file",
                    )?,
                    full_description: text_arg(
                        full_description,
                        full_description_file,
                        "--full-description-file",
                    )?,
                };
                let result = play::update_listing(&client, &package, &locale, fields, dry_run)
                    .await
                    .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was committed; body that would be sent:");
                }
                print_json(&result)
            }
        },
        PlayCommand::Images { command } => match command {
            PlayImagesCommand::List {
                package,
                locale,
                image_type,
            } => print_json(
                &play::read_images(&client, &package, &locale, image_type.into())
                    .await
                    .map_err(fail)?,
            ),
            PlayImagesCommand::Replace {
                package,
                locale,
                image_type,
                files,
            } => {
                let result = play::replace_images(
                    &client,
                    &package,
                    &locale,
                    image_type.into(),
                    &files,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was committed; images that would be uploaded:");
                }
                print_json(&result)
            }
        },
        PlayCommand::Tracks { command } => match command {
            PlayTracksCommand::Get { package, track } => print_json(
                &play::read_track(&client, &package, &track)
                    .await
                    .map_err(fail)?,
            ),
            PlayTracksCommand::SetNotes {
                package,
                track,
                version_code,
                locale,
                notes,
                notes_file,
                changes_not_sent_for_review,
            } => {
                let notes = text_arg(notes, notes_file, "--notes-file")?
                    .context("--notes or --notes-file is required")?;
                let result = play::set_track_notes(
                    &client,
                    &package,
                    &track,
                    &version_code,
                    &locale,
                    &notes,
                    changes_not_sent_for_review,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was committed; track as it would be:");
                }
                print_json(&result)
            }
            PlayTracksCommand::Promote {
                package,
                from,
                to,
                version_code,
                user_fraction,
                changes_not_sent_for_review,
            } => {
                let result = play::promote_track(
                    &client,
                    &package,
                    &from,
                    &to,
                    &version_code,
                    user_fraction,
                    changes_not_sent_for_review,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: the edit was deleted; target track as it would be:");
                }
                print_json(&result)
            }
            PlayTracksCommand::Rollout {
                package,
                track,
                version_code,
                fraction,
                complete,
                halt,
                changes_not_sent_for_review,
            } => {
                let action = match (fraction, complete, halt) {
                    (Some(f), false, false) => smbcloud_ascapi_play::RolloutAction::Fraction(f),
                    (None, true, false) => smbcloud_ascapi_play::RolloutAction::Complete,
                    (None, false, true) => smbcloud_ascapi_play::RolloutAction::Halt,
                    _ => anyhow::bail!("pass exactly one of --fraction, --complete, --halt"),
                };
                let result = play::rollout_track(
                    &client,
                    &package,
                    &track,
                    &version_code,
                    action,
                    changes_not_sent_for_review,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: the edit was deleted; track as it would be:");
                }
                print_json(&result)
            }
            PlayTracksCommand::MaxVersionCode { package } => {
                let code = play::max_version_code(&client, &package)
                    .await
                    .map_err(fail)?;
                println!("{code}");
                Ok(())
            }
        },
        PlayCommand::Bundles { command } => match command {
            PlayBundlesCommand::Upload {
                package,
                file,
                track,
                status,
                mapping_file,
                ack_install_warning,
            } => {
                let result = play::upload_bundle(
                    &client,
                    &package,
                    &track,
                    &file,
                    &status,
                    mapping_file.as_deref(),
                    ack_install_warning,
                )
                .await
                .map_err(fail)?;
                print_json(&result)
            }
        },
        PlayCommand::GeneratedApks { command } => match command {
            PlayGeneratedApksCommand::List {
                package,
                version_code,
            } => print_json(
                &play::read_generated_apks(&client, &package, version_code)
                    .await
                    .map_err(fail)?,
            ),
            PlayGeneratedApksCommand::DownloadUniversal {
                package,
                version_code,
                out,
                certificate,
            } => print_json(
                &play::download_universal_apk(
                    &client,
                    &package,
                    version_code,
                    &out,
                    certificate.as_deref(),
                    dry_run,
                )
                .await
                .map_err(fail)?,
            ),
        },
        PlayCommand::Subscriptions { command } => match command {
            PlaySubscriptionsCommand::List { package } => print_json(
                &play::read_subscriptions(&client, &package)
                    .await
                    .map_err(fail)?,
            ),
            PlaySubscriptionsCommand::Get {
                package,
                product_id,
            } => print_json(
                &play::read_subscription(&client, &package, &product_id)
                    .await
                    .map_err(fail)?,
            ),
            PlaySubscriptionsCommand::Create {
                package,
                id,
                title,
                description,
                benefit,
                price,
                currency,
                language,
                base_plan_id,
                billing_period,
                grace_period,
            } => {
                let price = PlayMoney::parse(&currency, &price).map_err(|e| fail(e.to_string()))?;
                let subscription = smbcloud_ascapi_play::NewSubscription {
                    grace_period,
                    package,
                    product_id: id,
                    language,
                    title,
                    description,
                    benefits: benefit,
                    base_plan_id,
                    billing_period,
                };
                let result = play::create_subscription(&client, &subscription, &price, dry_run)
                    .await
                    .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was created; body that would be sent:");
                }
                print_json(&result)
            }
        },
        PlayCommand::Products { command } => match command {
            PlayProductsCommand::List { package } => {
                print_json(&play::read_products(&client, &package).await.map_err(fail)?)
            }
            PlayProductsCommand::Get {
                package,
                product_id,
            } => print_json(
                &play::read_product(&client, &package, &product_id)
                    .await
                    .map_err(fail)?,
            ),
            PlayProductsCommand::Create {
                package,
                id,
                title,
                description,
                price,
                currency,
                language,
                option_id,
            } => {
                let price = PlayMoney::parse(&currency, &price).map_err(|e| fail(e.to_string()))?;
                let product = PlayNewProduct {
                    package,
                    product_id: id,
                    language,
                    title,
                    description,
                    purchase_option_id: option_id,
                };
                let result = play::create_product(&client, &product, &price, dry_run)
                    .await
                    .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was created; body that would be sent:");
                }
                print_json(&result)
            }
            PlayProductsCommand::Update {
                package,
                product_id,
                title,
                description,
                language,
                price,
                currency,
                purchase_option,
            } => {
                let price = price
                    .map(|p| PlayMoney::parse(&currency, &p))
                    .transpose()
                    .map_err(|e| fail(e.to_string()))?;
                let changes = smbcloud_ascapi_play::ProductChanges {
                    title,
                    description,
                    language,
                    price,
                    purchase_option,
                };
                let result =
                    play::update_product(&client, &package, &product_id, &changes, dry_run)
                        .await
                        .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was changed; patch that would be sent:");
                }
                print_json(&result)
            }
            PlayProductsCommand::Activate {
                package,
                product_id,
                purchase_option,
            } => {
                let result = play::set_purchase_option_active(
                    &client,
                    &package,
                    &product_id,
                    purchase_option.as_deref(),
                    true,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was changed:");
                }
                print_json(&result)
            }
            PlayProductsCommand::Deactivate {
                package,
                product_id,
                purchase_option,
            } => {
                let result = play::set_purchase_option_active(
                    &client,
                    &package,
                    &product_id,
                    purchase_option.as_deref(),
                    false,
                    dry_run,
                )
                .await
                .map_err(fail)?;
                if result.dry_run {
                    println!("# dry run: nothing was changed:");
                }
                print_json(&result)
            }
        },
    }
}

/// macOS-only signing diagnostics.
#[cfg(target_os = "macos")]
#[derive(Subcommand)]
enum SigningCommand {
    /// Cross-check the login keychain against Apple's certificates and
    /// report which of Apple's certificates this machine can actually sign
    /// with — i.e. which ones have their private key present locally.
    ///
    /// Read-only: it lists certificates and inspects the keychain, and
    /// never writes or transmits key material.
    Doctor,
}

#[derive(Subcommand)]
enum TestflightCommand {
    /// Manage TestFlight beta groups.
    Groups {
        #[command(subcommand)]
        command: BetaGroupsCommand,
    },
    /// Manage the Beta App Review contact details for an app.
    AppReviewDetail {
        #[command(subcommand)]
        command: BetaAppReviewDetailCommand,
    },
    /// Manage Beta App Review submissions for a build.
    AppReviewSubmissions {
        #[command(subcommand)]
        command: BetaAppReviewSubmissionsCommand,
    },
    /// Manage the per-locale "What to Test" notes testers see on a build.
    BuildLocalizations {
        #[command(subcommand)]
        command: BetaBuildLocalizationsCommand,
    },
}

#[derive(Subcommand)]
enum BetaBuildLocalizationsCommand {
    /// `GET /v1/betaBuildLocalizations?filter[build]={build_id}` — every
    /// locale's note for a build (find the build with `apps builds`).
    List {
        /// The ASC build ID.
        build_id: String,
    },
    /// `POST /v1/betaBuildLocalizations` — add a locale's note to a build.
    /// A build holds one note per locale; use `update` if the locale already
    /// has one.
    #[command(group(clap::ArgGroup::new("text").required(true).args(["whats_new", "whats_new_file"])))]
    Create {
        /// The ASC build ID.
        build_id: String,
        /// BCP 47 locale tag, e.g. `en-US` or `id`.
        #[arg(long)]
        locale: String,
        /// The "What to Test" text (up to 4000 characters).
        #[arg(long)]
        whats_new: Option<String>,
        /// Read the "What to Test" text from a UTF-8 file instead of
        /// `--whats-new`; one trailing newline is dropped.
        #[arg(long)]
        whats_new_file: Option<PathBuf>,
    },
    /// `PATCH /v1/betaBuildLocalizations/{id}` — replace the text of an
    /// existing note (the id comes from `list`).
    #[command(group(clap::ArgGroup::new("text").required(true).args(["whats_new", "whats_new_file"])))]
    Update {
        /// The ASC beta build localization ID.
        id: String,
        /// The "What to Test" text (up to 4000 characters).
        #[arg(long)]
        whats_new: Option<String>,
        /// Read the "What to Test" text from a UTF-8 file instead of
        /// `--whats-new`; one trailing newline is dropped.
        #[arg(long)]
        whats_new_file: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum BetaGroupsCommand {
    /// List all beta groups for an app.
    List {
        /// The ASC app ID to list groups for.
        app_id: String,
    },
    /// Fetch a single beta group by its ASC ID.
    Get {
        /// The ASC beta group ID.
        group_id: String,
    },
    /// Add one or more builds to a beta group.
    ///
    /// Adding a build to an external group may trigger Beta App Review if the
    /// app has not received approval for that group yet. This command is
    /// CLI-only for that reason.
    AddBuild {
        /// The ASC beta group ID.
        group_id: String,
        /// One or more ASC build IDs to add to the group.
        #[arg(long = "build-id", required = true, num_args = 1..)]
        build_ids: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AppStoreReviewDetailsCommand {
    /// Show the review information of a version, or `null` when it has none.
    Get {
        /// The App Store Version id.
        app_store_version_id: String,
    },
    /// Set the review information of a version. Creates it when the version
    /// has none. Only supplied flags are sent. Each `--<field>-file` conflicts
    /// with its inline flag.
    Set(Box<ReviewDetailSetArgs>),
}

#[derive(clap::Args)]
struct ReviewDetailSetArgs {
    /// The App Store Version id.
    app_store_version_id: String,
    #[arg(long)]
    contact_first_name: Option<String>,
    #[arg(long)]
    contact_last_name: Option<String>,
    #[arg(long)]
    contact_phone: Option<String>,
    #[arg(long)]
    contact_email: Option<String>,
    /// Demo account username.
    #[arg(long)]
    demo_account_name: Option<String>,
    /// Demo account password. Prefer `--demo-account-password-file` so it
    /// stays out of shell history.
    #[arg(long, conflicts_with = "demo_account_password_file")]
    demo_account_password: Option<String>,
    #[arg(long)]
    demo_account_password_file: Option<std::path::PathBuf>,
    /// Whether the reviewer needs the demo account to sign in.
    #[arg(long)]
    demo_account_required: Option<bool>,
    /// Notes for the reviewer (max 4000 characters).
    #[arg(long, conflicts_with = "notes_file")]
    notes: Option<String>,
    #[arg(long)]
    notes_file: Option<std::path::PathBuf>,
}

#[derive(Subcommand)]
enum BetaAppReviewDetailCommand {
    /// Fetch the Beta App Review contact details for an app.
    Get {
        /// The ASC app ID.
        app_id: String,
    },
    /// Update the Beta App Review contact and demo-account details for an app.
    ///
    /// Only supplied flags are updated; omitted fields are left unchanged.
    Update {
        /// The ASC app ID.
        app_id: String,
        /// Contact email address for Beta App Review questions.
        #[arg(long)]
        contact_email: Option<String>,
        /// Contact first name.
        #[arg(long)]
        contact_first_name: Option<String>,
        /// Contact last name.
        #[arg(long)]
        contact_last_name: Option<String>,
        /// Contact phone number (international format recommended).
        #[arg(long)]
        contact_phone: Option<String>,
        /// Demo account username (if the app requires login to review).
        #[arg(long)]
        demo_account_name: Option<String>,
        /// Demo account password.
        #[arg(long)]
        demo_account_password: Option<String>,
        /// Whether a demo account is required to review the app.
        #[arg(long)]
        demo_account_required: Option<bool>,
        /// Free-form notes for the reviewer (max 4000 chars).
        #[arg(long)]
        notes: Option<String>,
    },
}

#[derive(Subcommand)]
enum BetaAppReviewSubmissionsCommand {
    /// List Beta App Review submissions for a build.
    List {
        /// The ASC build ID whose submission record to retrieve.
        #[arg(long)]
        build_id: String,
    },
    /// Submit a build to Beta App Review.
    ///
    /// This is irreversible — it immediately sends the build to Apple's
    /// review queue. Use `--dry-run` to confirm which build would be submitted
    /// before committing.
    Submit {
        /// The ASC build ID to submit for review.
        #[arg(long)]
        build_id: String,
    },
}

#[derive(Subcommand)]
enum SalesReportsCommand {
    /// Download, decompress, and convert one Apple sales report to JSON.
    Download {
        /// App Store Connect vendor number, from Payments and Financial
        /// Reports. May also be set through ASC_VENDOR_NUMBER.
        #[arg(long, env = "ASC_VENDOR_NUMBER")]
        vendor_number: String,
        /// Apple report frequency, such as DAILY, WEEKLY, MONTHLY, or YEARLY.
        #[arg(long)]
        frequency: String,
        /// Report date in Apple's required format for the selected frequency.
        #[arg(long)]
        report_date: String,
        /// Apple report type. Defaults to SALES for paid-app and IAP sales.
        #[arg(long, default_value = "SALES")]
        report_type: String,
        /// Apple report subtype. Defaults to SUMMARY.
        #[arg(long, default_value = "SUMMARY")]
        report_subtype: String,
        /// Optional Apple report format version, for report types that use one.
        #[arg(long)]
        version: Option<String>,
        /// Write the JSON array to this file instead of stdout.
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ProfilesCommand {
    /// List the team's profiles, newest expiry last.
    ///
    /// `profileContent` is deliberately not shown; use `download` for the
    /// file itself.
    List {
        /// Only show profiles with this exact name. Apple allows
        /// duplicates, so this can still match several.
        #[arg(long)]
        name: Option<String>,
        /// Only show one type.
        #[arg(long, value_enum)]
        r#type: Option<CliProfileType>,
        /// Add each profile's bundle ID (`bundle_id`, `bundle_identifier`).
        /// One extra request per profile.
        #[arg(long)]
        with_bundle_id: bool,
    },
    /// Create a profile over a bundle ID and one or more certificates.
    ///
    /// This is the only way to pick up a capability added to the App ID
    /// after an existing profile was made: profiles are snapshots, and
    /// Apple keeps serving the stale one as ACTIVE until its certificate
    /// dies. Apple does not treat an equivalent profile as a duplicate, so
    /// repeated runs accumulate profiles rather than replacing one.
    Create {
        /// Label shown in the developer portal.
        #[arg(long)]
        name: String,
        #[arg(long, value_enum)]
        r#type: CliProfileType,
        /// Resource id of the bundle ID (from `bundle-ids list`), not the
        /// reverse-DNS identifier.
        #[arg(long)]
        bundle_id: String,
        /// Certificate resource id (from `certificates list`). Repeat for
        /// several.
        #[arg(long = "certificate", required = true)]
        certificates: Vec<String>,
        /// Device resource id. Only meaningful for development and ad hoc
        /// types; ignored for store profiles, which Apple rejects if sent
        /// devices.
        #[arg(long = "device")]
        devices: Vec<String>,
    },
    /// Write a profile's bytes to a file.
    ///
    /// The output is the binary `.provisionprofile`/`.mobileprovision` a
    /// bundle embeds, not JSON.
    Download {
        id: String,
        /// Where to write the profile.
        #[arg(long)]
        output: PathBuf,
    },
    /// Delete a profile.
    ///
    /// Narrower than revoking a certificate: builds already signed with it
    /// keep working, but new signing against it fails.
    Delete {
        id: String,
        /// Required. Pass the profile id again to confirm.
        #[arg(long)]
        confirm: String,
    },
}

#[derive(Copy, Clone, Debug, ValueEnum)]
enum CliProfileType {
    /// iOS development — device-scoped.
    IosAppDevelopment,
    /// iOS App Store distribution.
    IosAppStore,
    /// iOS ad hoc — device-scoped.
    IosAppAdhoc,
    /// iOS in-house (Enterprise) distribution.
    IosAppInhouse,
    /// macOS development — device-scoped.
    MacAppDevelopment,
    /// Mac App Store distribution — the embedded.provisionprofile a MAS
    /// submission carries.
    MacAppStore,
    /// Developer ID — distribution outside the App Store.
    MacAppDirect,
    /// tvOS development — device-scoped.
    TvosAppDevelopment,
    /// tvOS App Store distribution.
    TvosAppStore,
    /// tvOS ad hoc — device-scoped.
    TvosAppAdhoc,
    /// tvOS in-house (Enterprise) distribution.
    TvosAppInhouse,
    /// Mac Catalyst development — device-scoped.
    MacCatalystAppDevelopment,
    /// Mac Catalyst App Store distribution.
    MacCatalystAppStore,
    /// Mac Catalyst Developer ID distribution.
    MacCatalystAppDirect,
}

impl From<CliProfileType> for ProfileType {
    fn from(value: CliProfileType) -> Self {
        match value {
            CliProfileType::IosAppDevelopment => ProfileType::IosAppDevelopment,
            CliProfileType::IosAppStore => ProfileType::IosAppStore,
            CliProfileType::IosAppAdhoc => ProfileType::IosAppAdHoc,
            CliProfileType::IosAppInhouse => ProfileType::IosAppInHouse,
            CliProfileType::MacAppDevelopment => ProfileType::MacAppDevelopment,
            CliProfileType::MacAppStore => ProfileType::MacAppStore,
            CliProfileType::MacAppDirect => ProfileType::MacAppDirect,
            CliProfileType::TvosAppDevelopment => ProfileType::TvOsAppDevelopment,
            CliProfileType::TvosAppStore => ProfileType::TvOsAppStore,
            CliProfileType::TvosAppAdhoc => ProfileType::TvOsAppAdHoc,
            CliProfileType::TvosAppInhouse => ProfileType::TvOsAppInHouse,
            CliProfileType::MacCatalystAppDevelopment => ProfileType::MacCatalystAppDevelopment,
            CliProfileType::MacCatalystAppStore => ProfileType::MacCatalystAppStore,
            CliProfileType::MacCatalystAppDirect => ProfileType::MacCatalystAppDirect,
        }
    }
}

#[derive(Subcommand)]
enum CertificatesCommand {
    /// List the team's certificates, newest expiry last. Apple returns
    /// expired ones too; `expired` in the output says which.
    List {
        /// Only show one type.
        #[arg(long, value_enum)]
        r#type: Option<CliCertificateType>,
    },
    /// Generate an RSA 2048 key pair, ask Apple to certify it, and write
    /// both halves to disk.
    ///
    /// The private key is written first and is the part that matters:
    /// Apple keeps no copy, so losing it makes the certificate permanently
    /// useless. Back up the whole output directory somewhere encrypted.
    Create {
        #[arg(long, value_enum)]
        r#type: CliCertificateType,
        /// Where to write `<name>.key.pem` and `<name>.cer`.
        #[arg(long, default_value = ".")]
        out_dir: PathBuf,
        /// Subject common name for the CSR. Apple replaces it on the
        /// issued certificate, so this only labels the request itself.
        #[arg(long, default_value = "smbcloud-ascapi")]
        common_name: String,
    },
    /// Revoke a certificate.
    ///
    /// Irreversible, and it breaks every provisioning profile embedding
    /// this certificate for the whole team at once. Use it to free a slot
    /// at Apple's per-type cap, or when a private key is compromised.
    Revoke {
        id: String,
        /// Required. Pass the certificate id again to confirm.
        #[arg(long)]
        confirm: String,
    },
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum CliCertificateType {
    /// Apple Development — all platforms.
    Development,
    /// Apple Distribution — App Store and Ad Hoc, all platforms.
    Distribution,
    /// 3rd Party Mac Developer Application — the .app in a Mac App Store build.
    MacAppDistribution,
    /// 3rd Party Mac Developer Installer — the .pkg `productbuild --sign` needs.
    MacInstallerDistribution,
    /// Developer ID Application — distribution outside the App Store.
    DeveloperIdApplication,
}

impl From<CliCertificateType> for CertificateType {
    fn from(value: CliCertificateType) -> Self {
        match value {
            CliCertificateType::Development => CertificateType::Development,
            CliCertificateType::Distribution => CertificateType::Distribution,
            CliCertificateType::MacAppDistribution => CertificateType::MacAppDistribution,
            CliCertificateType::MacInstallerDistribution => {
                CertificateType::MacInstallerDistribution
            }
            CliCertificateType::DeveloperIdApplication => CertificateType::DeveloperIdApplication,
        }
    }
}

#[derive(Subcommand)]
enum AppPricesCommand {
    /// `GET /v1/appPriceSchedules/{app_id}` — the base territory Apple
    /// converts every other storefront from.
    Schedule { app_id: String },
    /// `GET /v1/appPriceSchedules/{app_id}/manualPrices`, joined against
    /// the price points and territories so the money is actually visible.
    ///
    /// Defaults to the manual prices — what a human set, usually one row
    /// in the base territory. `--automatic` instead lists what Apple
    /// converted that into for all ~178 storefronts, which is where a
    /// scheduled conversion shows up as a near-future `endDate`.
    List {
        app_id: String,
        /// List Apple's converted per-storefront prices rather than the
        /// manually set ones.
        #[arg(long)]
        automatic: bool,
        /// Narrow to one territory code, e.g. IDN. Applied by Apple as
        /// `filter[territory]`, so it is much cheaper than fetching every
        /// storefront.
        #[arg(long)]
        territory: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum CliInAppPurchaseType {
    Consumable,
    NonConsumable,
    NonRenewingSubscription,
}

impl From<CliInAppPurchaseType> for InAppPurchaseType {
    fn from(value: CliInAppPurchaseType) -> Self {
        match value {
            CliInAppPurchaseType::Consumable => InAppPurchaseType::Consumable,
            CliInAppPurchaseType::NonConsumable => InAppPurchaseType::NonConsumable,
            CliInAppPurchaseType::NonRenewingSubscription => {
                InAppPurchaseType::NonRenewingSubscription
            }
        }
    }
}

#[derive(Subcommand)]
enum InAppPurchasesCommand {
    /// Every in-app purchase of an app, with its state.
    List { app_id: String },
    /// One product with everything that decides whether it can be
    /// submitted: localizations, manual price, territories, screenshot.
    Get { id: String },
    /// Create a product. The product id is permanent and can never be
    /// reused by this account, even after the product is deleted.
    Create {
        app_id: String,
        /// The id the app asks the store for, e.g. `onde.unlock`.
        #[arg(long)]
        product_id: String,
        /// Reference name, seen only in App Store Connect (max 64).
        #[arg(long)]
        name: String,
        #[arg(long, value_enum)]
        r#type: CliInAppPurchaseType,
        /// Let Family Sharing members use the purchase. Can only be
        /// turned on later, never off, so it is off unless given.
        #[arg(long)]
        family_sharable: bool,
        #[arg(long, conflicts_with = "review_note_file")]
        review_note: Option<String>,
        #[arg(long)]
        review_note_file: Option<PathBuf>,
    },
    /// Change the reference name or the review note.
    Update {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, conflicts_with = "review_note_file")]
        review_note: Option<String>,
        #[arg(long)]
        review_note_file: Option<PathBuf>,
    },
    /// Set the display name and description for one locale, creating the
    /// localization or updating the one that exists.
    Localize {
        id: String,
        /// e.g. `en-US`.
        #[arg(long)]
        locale: String,
        /// Display name on the purchase sheet (max 30).
        #[arg(long)]
        name: String,
        /// Description on the purchase sheet (max 45).
        #[arg(long)]
        description: Option<String>,
    },
    /// The price points Apple offers in a territory.
    PricePoints {
        id: String,
        #[arg(long, default_value = "USA")]
        territory: String,
    },
    /// Set one manual price in a base territory; Apple derives the rest.
    SetPrice {
        id: String,
        #[arg(long, default_value = "USA")]
        territory: String,
        /// The customer price exactly as Apple writes it, e.g. `4.99`.
        #[arg(long)]
        price: String,
    },
    /// Choose the storefronts the product is sold in. Replaces the set.
    SetAvailability {
        id: String,
        /// Every storefront App Store Connect lists.
        #[arg(
            long,
            conflicts_with = "territory",
            required_unless_present = "territory"
        )]
        all_territories: bool,
        /// One storefront code; repeat for more.
        #[arg(long)]
        territory: Vec<String>,
        /// Don't add storefronts Apple opens later.
        #[arg(long)]
        no_new_territories: bool,
    },
    /// Upload the screenshot App Review asks for (the purchase as it
    /// appears in the app). Replaces an existing one only with --replace.
    ReviewScreenshot {
        id: String,
        path: PathBuf,
        #[arg(long)]
        replace: bool,
    },
    /// Upload the 1024x1024 promotional image the App Store shows for the
    /// product. A product can hold several; --replace deletes the existing
    /// ones first.
    PromotionalImage {
        id: String,
        path: PathBuf,
        #[arg(long)]
        replace: bool,
    },
}

#[derive(Subcommand)]
enum AppsCommand {
    /// `GET /v1/apps`.
    List {
        #[arg(long)]
        bundle_id: Option<String>,
    },
    /// `GET /v1/apps/{id}`.
    Get { app_id: String },
    /// `PATCH /v1/apps/{id}`.
    Update {
        app_id: String,
        #[arg(long)]
        primary_locale: Option<String>,
        /// The content rights declaration. Read back after the write.
        #[arg(long, value_enum)]
        content_rights: Option<CliContentRights>,
    },
    /// `GET /v1/apps/{id}/appInfos`.
    Infos { app_id: String },
    /// `GET /v1/builds?filter[app]={id}` — newest first, so the
    /// most recently uploaded build (e.g. after a fixplist re-upload) is
    /// first. Check `processingState` (VALID/INVALID/PROCESSING/FAILED).
    Builds {
        app_id: String,
        /// `filter[version]` — the build (upload) number, e.g. `42`.
        #[arg(long)]
        version: Option<String>,
        /// `filter[preReleaseVersion.version]` — the marketing version the
        /// build sits under, e.g. `1.1.0`.
        #[arg(long)]
        pre_release_version: Option<String>,
        /// `filter[processingState]` — PROCESSING, FAILED, INVALID, or VALID.
        #[arg(long)]
        processing_state: Option<String>,
    },
    /// `GET /v1/builds/{id}` — a single build by its App Store Connect id.
    Build { id: String },
    /// `PATCH /v1/builds/{id}` `usesNonExemptEncryption` — answer export
    /// compliance for a build that shows "Missing Compliance" (it was uploaded
    /// without `ITSAppUsesNonExemptEncryption` in every bundle's Info.plist).
    /// App Review rejects a version whose build has no answer.
    SetEncryption {
        /// The build's App Store Connect id (from `apps builds`), not its build number.
        build_id: String,
        /// `false`: no encryption beyond what Apple's OS provides (HTTPS via
        /// URLSession or Security.framework counts), i.e. "None of the
        /// algorithms mentioned above". `true`: non-exempt encryption.
        #[arg(long, action = clap::ArgAction::Set)]
        uses_non_exempt_encryption: bool,
    },
    /// `GET /v1/preReleaseVersions?filter[app]={id}` — the marketing version strings
    /// (e.g. `1.1.0`) TestFlight groups builds under.
    PreReleaseVersions {
        app_id: String,
        /// Restrict to one platform.
        #[arg(long, value_enum)]
        platform: Option<CliPlatform>,
    },
    /// Pre-flight an exported `.ipa`/`.pkg` with `xcrun altool --validate-app`:
    /// run App Store Connect's checks without delivering the binary. Catches
    /// most of what a failed upload would, in seconds. Run this before `upload`.
    Validate {
        /// The exported package (`xcodebuild -exportArchive` output).
        package: PathBuf,
    },
    /// Upload an exported `.ipa`/`.pkg` with `xcrun altool --upload-package`,
    /// authenticated with the same key and `.p8` as every other command.
    /// Afterwards, find the build with `apps builds <APP_ID> --version <N>`.
    Upload {
        /// The exported package (`xcodebuild -exportArchive` output).
        package: PathBuf,
        /// Block until App Store Connect finishes processing the build.
        #[arg(long)]
        wait: bool,
    },
    /// Poll `GET /v1/builds?filter[app]={id}` until the newest matching build
    /// finishes processing (VALID) or fails (INVALID/FAILED), or the timeout
    /// elapses. This is the signal that confirms an upload or a
    /// binary-rejection fix worked. Narrow with `--version` /
    /// `--pre-release-version` when more than one upload is in flight.
    AwaitProcessing {
        app_id: String,
        /// `filter[version]` — the build (upload) number, e.g. `42`.
        #[arg(long)]
        version: Option<String>,
        /// `filter[preReleaseVersion.version]` — the marketing version the
        /// build sits under, e.g. `1.1.0`.
        #[arg(long)]
        pre_release_version: Option<String>,
        /// Seconds between polls.
        #[arg(long, default_value_t = 30)]
        interval: u64,
        /// Give up after this many seconds without a terminal state.
        #[arg(long, default_value_t = 30 * 60)]
        timeout: u64,
        /// Once the build is VALID, answer export compliance with this value
        /// if (and only if) the build has no answer yet. `false`: no
        /// encryption beyond what Apple's OS provides. An answer already on
        /// the build is left alone. The build is read back after a write.
        #[arg(long, action = clap::ArgAction::Set)]
        uses_non_exempt_encryption: Option<bool>,
    },
}

#[derive(Subcommand)]
enum UsersCommand {
    /// `GET /v1/users`, with the apps each member can see.
    List,
    /// `GET /v1/userInvitations`, with the apps each invitation grants.
    Invitations,
    /// `POST /v1/userInvitations`. Least privilege by default: name each app
    /// with `--app`; `--all-apps` has to be asked for. Sends an email.
    Invite {
        #[arg(long)]
        email: String,
        #[arg(long)]
        first_name: String,
        #[arg(long)]
        last_name: String,
        /// Repeatable, e.g. `--role developer`.
        #[arg(long = "role", value_enum, required = true)]
        roles: Vec<CliUserRole>,
        /// An app's ASC id (see `asc apps list`). Repeatable.
        #[arg(long = "app")]
        apps: Vec<String>,
        /// Grant every app instead of a list.
        #[arg(long)]
        all_apps: bool,
        /// Also allow certificates, identifiers and profiles (team-wide).
        #[arg(long)]
        provisioning_allowed: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliContentRights {
    DoesNotUseThirdPartyContent,
    UsesThirdPartyContent,
}

impl CliContentRights {
    fn as_api(self) -> &'static str {
        match self {
            CliContentRights::DoesNotUseThirdPartyContent => "DOES_NOT_USE_THIRD_PARTY_CONTENT",
            CliContentRights::UsesThirdPartyContent => "USES_THIRD_PARTY_CONTENT",
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliUserRole {
    Developer,
    AppManager,
    Marketing,
    CustomerSupport,
    Sales,
    Technical,
    ReadOnly,
    Admin,
    Finance,
}

impl From<CliUserRole> for UserRole {
    fn from(value: CliUserRole) -> Self {
        match value {
            CliUserRole::Developer => UserRole::Developer,
            CliUserRole::AppManager => UserRole::AppManager,
            CliUserRole::Marketing => UserRole::Marketing,
            CliUserRole::CustomerSupport => UserRole::CustomerSupport,
            CliUserRole::Sales => UserRole::Sales,
            CliUserRole::Technical => UserRole::Technical,
            CliUserRole::ReadOnly => UserRole::ReadOnly,
            CliUserRole::Admin => UserRole::Admin,
            CliUserRole::Finance => UserRole::Finance,
        }
    }
}

#[derive(Subcommand)]
enum BundleIdsCommand {
    /// `GET /v1/bundleIds`.
    List {
        #[arg(long)]
        identifier: Option<String>,
    },
    /// `POST /v1/bundleIds`.
    Create {
        #[arg(long)]
        identifier: String,
        #[arg(long)]
        name: String,
        #[arg(long, value_enum, default_value_t = CliBundleIdPlatform::Ios)]
        platform: CliBundleIdPlatform,
    },
}

#[derive(Subcommand)]
enum AppStoreVersionsCommand {
    /// `GET /v1/apps/{app_id}/appStoreVersions`.
    List {
        app_id: String,
        #[arg(long, value_enum)]
        platform: Option<CliPlatform>,
    },
    /// `GET /v1/appStoreVersions/{id}`.
    Get { id: String },
    /// `POST /v1/appStoreVersions`.
    Create {
        app_id: String,
        #[arg(long, value_enum)]
        platform: CliPlatform,
        #[arg(long)]
        version_string: String,
        #[arg(long)]
        copyright: Option<String>,
    },
    /// `PATCH /v1/appStoreVersions/{id}` — edit a version's own attributes,
    /// e.g. rename the platform's editable version (`--version-string
    /// 1.1.0`). The version must be in an editable state. Apple has no
    /// separate rename action and such a version can't be deleted once a
    /// build exists, so this is the way to bump its number.
    Update {
        id: String,
        #[arg(long)]
        version_string: Option<String>,
        #[arg(long)]
        copyright: Option<String>,
        /// How the approved version goes live: `manual` waits in
        /// PENDING_DEVELOPER_RELEASE for `app-store-versions release`,
        /// `after-approval` goes live at once, `scheduled` needs
        /// `--earliest-release-date`. Read back after the update.
        #[arg(long, value_enum)]
        release_type: Option<CliReleaseType>,
        /// When a scheduled version may go live, ISO 8601 with an offset,
        /// e.g. 2026-11-10T09:00:00+01:00.
        #[arg(long)]
        earliest_release_date: Option<String>,
    },
    /// `POST /v1/appStoreVersionReleaseRequests` — release an approved
    /// version. Refuses unless the version is PENDING_DEVELOPER_RELEASE
    /// (set `--release-type manual` before submitting), then reads its state
    /// back.
    Release { id: String },
    /// Create, pause, resume or complete a version's phased release
    /// (`appStoreVersionPhasedReleases`), then read it back. `create` makes
    /// it INACTIVE; it turns ACTIVE when the version is released. With
    /// `--dry-run` the current state is read and the body is printed.
    PhasedRelease {
        id: String,
        #[arg(value_enum)]
        action: CliPhasedReleaseAction,
    },
    /// `DELETE /v1/appStoreVersions/{id}`.
    Delete { id: String },
    /// `PATCH /v1/appStoreVersions/{id}` — attach a `Build` (see
    /// `apps builds`) to this version, e.g. after fixing an
    /// `INVALID_BINARY` version with a re-uploaded build.
    SetBuild {
        id: String,
        #[arg(long)]
        build_id: String,
        /// Skip the read-back check that the version now reports this build.
        #[arg(long)]
        no_verify: bool,
    },
    /// `GET /v1/appStoreVersions/{id}/build` — the build attached to this
    /// version, or `null` when there is none. Read-only; run it before
    /// `review-submissions submit`.
    Build { id: String },
}

#[derive(Subcommand)]
enum ReviewSubmissionsCommand {
    /// `GET /v1/reviewSubmissions?filter[app]={app_id}`.
    List {
        app_id: String,
        #[arg(long, value_enum)]
        platform: Option<CliPlatform>,
        /// Only submissions in this state, e.g. READY_FOR_REVIEW,
        /// WAITING_FOR_REVIEW, IN_REVIEW, UNRESOLVED_ISSUES, COMPLETE.
        #[arg(long)]
        state: Option<String>,
    },
    /// Submit an App Store Version for review: reuse the platform's open
    /// submission or create one, add the version to it, then submit.
    /// `--dry-run` reads everything and prints the plan without writing.
    Submit {
        app_id: String,
        /// The App Store Version to submit (see `app-store-versions list`).
        /// It needs a build attached (`app-store-versions set-build`;
        /// check with `app-store-versions build`).
        #[arg(long)]
        version_id: String,
    },
    /// `PATCH /v1/reviewSubmissions/{id}` with `canceled: true` — withdraw
    /// a submission before App Review picks it up.
    Cancel { id: String },
    /// `GET /v1/reviewSubmissions/{id}/items`: what a submission holds (the
    /// version, events, product page versions) and each item's state. Use
    /// it on a submission stuck in UNRESOLVED_ISSUES. The reviewer's message
    /// itself is not in the API; read it in App Store Connect.
    Items { id: String },
}

#[derive(Subcommand)]
enum SubscriptionsCommand {
    /// Every auto-renewable subscription of an app, across its subscription
    /// groups, ordered by group level (1 = highest level of service).
    List { app_id: String },
    /// One subscription with everything that decides whether it can be
    /// submitted: localizations, group localizations, prices, review
    /// screenshot and images.
    Get {
        id: String,
        /// The subscription's group, as `list` prints it.
        #[arg(long)]
        group_id: String,
    },
    /// Set the display name and description for one locale, creating the
    /// localization or updating the one that exists.
    Localize {
        id: String,
        /// e.g. `en-US`.
        #[arg(long)]
        locale: String,
        /// Display name on the purchase sheet (max 30).
        #[arg(long)]
        name: String,
        /// Description on the purchase sheet (max 45).
        #[arg(long)]
        description: Option<String>,
    },
    /// Set a subscription group's display name for one locale. A group needs
    /// one before its subscriptions can be submitted.
    GroupLocalize {
        group_id: String,
        /// e.g. `en-US`.
        #[arg(long)]
        locale: String,
        /// The group's display name.
        #[arg(long)]
        name: String,
        /// Shown instead of the app name on the subscription pages.
        #[arg(long)]
        custom_app_name: Option<String>,
    },
    /// The price points Apple offers in a territory.
    PricePoints {
        id: String,
        #[arg(long, default_value = "USA")]
        territory: String,
    },
    /// Set the price in a base territory and Apple's equalized price in every
    /// other one. Refuses an approved subscription.
    SetPrice {
        id: String,
        #[arg(long, default_value = "USA")]
        territory: String,
        /// The customer price exactly as Apple writes it, e.g. `4.99`.
        #[arg(long)]
        price: String,
    },
    /// Set the note App Review reads for this subscription.
    ReviewNote {
        id: String,
        #[arg(
            long,
            conflicts_with = "note_file",
            required_unless_present = "note_file"
        )]
        note: Option<String>,
        #[arg(long)]
        note_file: Option<PathBuf>,
    },
    /// Upload the screenshot App Review asks for (the purchase as it appears
    /// in the app). Replaces an existing one only with --replace.
    ReviewScreenshot {
        id: String,
        path: PathBuf,
        #[arg(long)]
        replace: bool,
    },
    /// The promotional images a subscription holds.
    Images { id: String },
    /// Upload the 1024x1024 image the App Store shows for the subscription.
    /// A subscription can hold several; --replace deletes the existing ones
    /// first.
    PromotionalImage {
        id: String,
        path: PathBuf,
        #[arg(long)]
        replace: bool,
    },
}

#[derive(clap::Args)]
struct PrivacyArgs {
    /// Privacy Policy URL. App Review requires one.
    #[arg(long)]
    privacy_policy_url: Option<String>,
    /// Privacy Choices URL, where people manage what was collected.
    #[arg(long)]
    privacy_choices_url: Option<String>,
    /// Privacy policy text, shown on Apple TV.
    #[arg(long)]
    privacy_policy_text: Option<String>,
    /// Read `privacyPolicyText` from a UTF-8 file; one trailing newline is dropped.
    #[arg(long, conflicts_with = "privacy_policy_text")]
    privacy_policy_text_file: Option<PathBuf>,
}

#[derive(Subcommand)]
enum AppCategoriesCommand {
    /// Top-level category ids with their subcategories.
    List {
        /// Only the categories offered on this platform.
        #[arg(long, value_enum)]
        platform: Option<CliPlatform>,
    },
}

#[derive(Subcommand)]
enum AgeRatingCommand {
    /// Print the answers as JSON; unanswered questions go to stderr.
    Get { app_info_id: String },
    /// Send the answers in a JSON file, using the field names `get` prints.
    /// Fields left out or `null` are not sent. These are declarations to
    /// Apple, so write each one yourself.
    Set {
        app_info_id: String,
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand)]
enum AppInfosCommand {
    /// The age rating questionnaire.
    AgeRating {
        #[command(subcommand)]
        command: AgeRatingCommand,
    },
    /// The categories set on an AppInfo (find the id with `apps infos`).
    Categories { app_info_id: String },
    /// Set categories by id (see `app-categories list`). Only the flags given
    /// are sent, and they are read back.
    SetCategories {
        app_info_id: String,
        #[arg(long)]
        primary: Option<String>,
        /// Repeatable, at most twice.
        #[arg(long = "primary-subcategory")]
        primary_subcategories: Vec<String>,
        #[arg(long)]
        secondary: Option<String>,
        /// Repeatable, at most twice.
        #[arg(long = "secondary-subcategory")]
        secondary_subcategories: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AppInfoLocalizationsCommand {
    List {
        app_info_id: String,
    },
    Create {
        app_info_id: String,
        #[arg(long)]
        locale: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        subtitle: Option<String>,
        #[command(flatten)]
        privacy: PrivacyArgs,
        /// Skip reading the localization back after writing it.
        #[arg(long)]
        no_verify: bool,
    },
    /// Only the flags given are sent. The localization is read back and the
    /// command fails if a sent field is not stored exactly.
    Update {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        subtitle: Option<String>,
        #[command(flatten)]
        privacy: PrivacyArgs,
        /// Skip reading the localization back after writing it.
        #[arg(long)]
        no_verify: bool,
    },
    Delete {
        id: String,
    },
}

#[derive(Subcommand)]
enum AppStoreVersionLocalizationsCommand {
    List {
        app_store_version_id: String,
    },
    Create {
        app_store_version_id: String,
        #[arg(long)]
        locale: String,
        #[arg(long)]
        description: Option<String>,
        /// Read `description` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "description")]
        description_file: Option<PathBuf>,
        #[arg(long)]
        keywords: Option<String>,
        /// Read `keywords` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "keywords")]
        keywords_file: Option<PathBuf>,
        #[arg(long)]
        whats_new: Option<String>,
        /// Read `whatsNew` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "whats_new")]
        whats_new_file: Option<PathBuf>,
        #[arg(long)]
        promotional_text: Option<String>,
        /// Read `promotionalText` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "promotional_text")]
        promotional_text_file: Option<PathBuf>,
        #[arg(long)]
        marketing_url: Option<String>,
        #[arg(long)]
        support_url: Option<String>,
        /// Skip the read-back check that compares the stored values with
        /// what was sent.
        #[arg(long)]
        no_verify: bool,
    },
    Update {
        id: String,
        #[arg(long)]
        description: Option<String>,
        /// Read `description` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "description")]
        description_file: Option<PathBuf>,
        #[arg(long)]
        keywords: Option<String>,
        /// Read `keywords` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "keywords")]
        keywords_file: Option<PathBuf>,
        #[arg(long)]
        whats_new: Option<String>,
        /// Read `whatsNew` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "whats_new")]
        whats_new_file: Option<PathBuf>,
        #[arg(long)]
        promotional_text: Option<String>,
        /// Read `promotionalText` from a UTF-8 file; one trailing newline is dropped.
        #[arg(long, conflicts_with = "promotional_text")]
        promotional_text_file: Option<PathBuf>,
        #[arg(long)]
        marketing_url: Option<String>,
        #[arg(long)]
        support_url: Option<String>,
        /// Skip the read-back check that compares the stored values with
        /// what was sent.
        #[arg(long)]
        no_verify: bool,
    },
    Delete {
        id: String,
    },
}

#[derive(Subcommand)]
enum AppScreenshotSetsCommand {
    /// `GET /v1/appStoreVersionLocalizations/{id}/appScreenshotSets`.
    List {
        app_store_version_localization_id: String,
    },
    /// `POST /v1/appScreenshotSets`.
    Create {
        app_store_version_localization_id: String,
        #[arg(long, value_enum)]
        display_type: CliScreenshotDisplayType,
    },
    /// `DELETE /v1/appScreenshotSets/{id}`.
    Delete { id: String },
}

#[derive(Subcommand)]
enum AppScreenshotsCommand {
    /// `GET /v1/appScreenshotSets/{id}/appScreenshots`.
    List { app_screenshot_set_id: String },
    /// Reserve, PUT, and commit an image file in one call — the full
    /// `POST /v1/appScreenshots` → upload → `PATCH …uploaded:true` flow.
    Upload {
        app_screenshot_set_id: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// `DELETE /v1/appScreenshots/{id}`.
    Delete { id: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliScreenshotDisplayType {
    AppleVisionPro,
    Iphone67,
    Iphone65,
    Iphone61,
    Iphone58,
    Iphone55,
    Iphone47,
    Iphone40,
    Iphone35,
    IpadPro3Gen129,
    IpadPro3Gen11,
    IpadPro129,
    Ipad105,
    Ipad97,
    Desktop,
    AppleTv,
    WatchUltra,
    WatchSeries10,
    WatchSeries7,
    WatchSeries4,
    WatchSeries3,
}

impl From<CliScreenshotDisplayType> for ScreenshotDisplayType {
    fn from(value: CliScreenshotDisplayType) -> Self {
        match value {
            CliScreenshotDisplayType::AppleVisionPro => ScreenshotDisplayType::AppleVisionPro,
            CliScreenshotDisplayType::Iphone67 => ScreenshotDisplayType::Iphone67,
            CliScreenshotDisplayType::Iphone65 => ScreenshotDisplayType::Iphone65,
            CliScreenshotDisplayType::Iphone61 => ScreenshotDisplayType::Iphone61,
            CliScreenshotDisplayType::Iphone58 => ScreenshotDisplayType::Iphone58,
            CliScreenshotDisplayType::Iphone55 => ScreenshotDisplayType::Iphone55,
            CliScreenshotDisplayType::Iphone47 => ScreenshotDisplayType::Iphone47,
            CliScreenshotDisplayType::Iphone40 => ScreenshotDisplayType::Iphone40,
            CliScreenshotDisplayType::Iphone35 => ScreenshotDisplayType::Iphone35,
            CliScreenshotDisplayType::IpadPro3Gen129 => ScreenshotDisplayType::IpadPro3Gen129,
            CliScreenshotDisplayType::IpadPro3Gen11 => ScreenshotDisplayType::IpadPro3Gen11,
            CliScreenshotDisplayType::IpadPro129 => ScreenshotDisplayType::IpadPro129,
            CliScreenshotDisplayType::Ipad105 => ScreenshotDisplayType::Ipad105,
            CliScreenshotDisplayType::Ipad97 => ScreenshotDisplayType::Ipad97,
            CliScreenshotDisplayType::Desktop => ScreenshotDisplayType::Desktop,
            CliScreenshotDisplayType::AppleTv => ScreenshotDisplayType::AppleTv,
            CliScreenshotDisplayType::WatchUltra => ScreenshotDisplayType::WatchUltra,
            CliScreenshotDisplayType::WatchSeries10 => ScreenshotDisplayType::WatchSeries10,
            CliScreenshotDisplayType::WatchSeries7 => ScreenshotDisplayType::WatchSeries7,
            CliScreenshotDisplayType::WatchSeries4 => ScreenshotDisplayType::WatchSeries4,
            CliScreenshotDisplayType::WatchSeries3 => ScreenshotDisplayType::WatchSeries3,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliPlatform {
    Ios,
    MacOs,
    TvOs,
    VisionOs,
}

impl From<CliPlatform> for Platform {
    fn from(value: CliPlatform) -> Self {
        match value {
            CliPlatform::Ios => Platform::Ios,
            CliPlatform::MacOs => Platform::MacOs,
            CliPlatform::TvOs => Platform::TvOs,
            CliPlatform::VisionOs => Platform::VisionOs,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliReleaseType {
    Manual,
    AfterApproval,
    Scheduled,
}

impl From<CliReleaseType> for ReleaseType {
    fn from(value: CliReleaseType) -> Self {
        match value {
            CliReleaseType::Manual => ReleaseType::Manual,
            CliReleaseType::AfterApproval => ReleaseType::AfterApproval,
            CliReleaseType::Scheduled => ReleaseType::Scheduled,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliPhasedReleaseAction {
    Create,
    Pause,
    Resume,
    Complete,
}

impl From<CliPhasedReleaseAction> for PhasedReleaseAction {
    fn from(value: CliPhasedReleaseAction) -> Self {
        match value {
            CliPhasedReleaseAction::Create => PhasedReleaseAction::Create,
            CliPhasedReleaseAction::Pause => PhasedReleaseAction::Pause,
            CliPhasedReleaseAction::Resume => PhasedReleaseAction::Resume,
            CliPhasedReleaseAction::Complete => PhasedReleaseAction::Complete,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliBundleIdPlatform {
    Ios,
    MacOs,
    Universal,
}

impl From<CliBundleIdPlatform> for BundleIdPlatform {
    fn from(value: CliBundleIdPlatform) -> Self {
        match value {
            CliBundleIdPlatform::Ios => BundleIdPlatform::Ios,
            CliBundleIdPlatform::MacOs => BundleIdPlatform::MacOs,
            CliBundleIdPlatform::Universal => BundleIdPlatform::Universal,
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// Print `value` and return without sending anything, when `--dry-run` is
/// set. Every mutating command checks this before touching the network.
fn dry_run_guard(dry_run: bool, value: &impl serde::Serialize) -> Result<bool> {
    if dry_run {
        println!("# dry run — request body that would be sent:");
        print_json(value)?;
    }
    Ok(dry_run)
}

/// Resolve a text option given either inline or as a file. The file is read
/// as UTF-8 and one trailing newline (`\n` or `\r\n`) is dropped, the way
/// `$(cat file)` does, so file-backed and inline values behave the same.
fn text_arg(inline: Option<String>, file: Option<PathBuf>, flag: &str) -> Result<Option<String>> {
    let Some(path) = file else {
        return Ok(inline);
    };
    let mut text = std::fs::read_to_string(&path)
        .with_context(|| format!("{flag}: cannot read {} as UTF-8 text", path.display()))?;
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    Ok(Some(text))
}

/// Run the shared length lint: warnings go to stderr, a violation aborts
/// with the field's message rewritten to name the CLI flag.
fn lint_localization_fields(fields: &AppStoreVersionLocalizationFields) -> Result<()> {
    match fields.validate() {
        Ok(warnings) => {
            for warning in warnings {
                eprintln!("warning: {warning}");
            }
            Ok(())
        }
        Err(message) => {
            let (field, rest) = message.split_once(' ').unwrap_or((&message, ""));
            let mut flag = String::from("--");
            for c in field.chars() {
                if c.is_ascii_uppercase() {
                    flag.push('-');
                    flag.push(c.to_ascii_lowercase());
                } else {
                    flag.push(c);
                }
            }
            anyhow::bail!("{flag} {rest}. Shorten the text and try again.")
        }
    }
}

/// Names of the fields in `sent` whose stored value is not an exact match,
/// with the index of the first differing character (a missing value counts
/// as the empty string).
fn diff_fields(
    sent: &AppStoreVersionLocalizationFields,
    stored: &AppStoreVersionLocalizationAttributes,
) -> Vec<&'static str> {
    [
        ("description", &sent.description, &stored.description),
        ("keywords", &sent.keywords, &stored.keywords),
        ("marketingUrl", &sent.marketing_url, &stored.marketing_url),
        (
            "promotionalText",
            &sent.promotional_text,
            &stored.promotional_text,
        ),
        ("supportUrl", &sent.support_url, &stored.support_url),
        ("whatsNew", &sent.whats_new, &stored.whats_new),
    ]
    .into_iter()
    .filter(|(_, sent, stored)| match sent {
        Some(sent) => stored.as_deref() != Some(sent.as_str()),
        None => false,
    })
    .map(|(name, _, _)| name)
    .collect()
}

fn first_diff_index(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .position(|(x, y)| x != y)
        .unwrap_or_else(|| a.chars().count().min(b.chars().count()))
}

/// Read the localization back and fail if any field that was sent is not
/// stored byte for byte.
async fn verify_localization(
    client: &Client,
    id: &str,
    sent: &AppStoreVersionLocalizationFields,
    no_verify: bool,
) -> Result<()> {
    if no_verify {
        return Ok(());
    }
    let stored = client.get_app_store_version_localization(id).await?;
    let mismatched = diff_fields(sent, &stored.attributes);
    if mismatched.is_empty() {
        return Ok(());
    }
    let details = mismatched
        .iter()
        .map(|name| {
            let (sent, stored) = match *name {
                "description" => (&sent.description, &stored.attributes.description),
                "keywords" => (&sent.keywords, &stored.attributes.keywords),
                "marketingUrl" => (&sent.marketing_url, &stored.attributes.marketing_url),
                "promotionalText" => (&sent.promotional_text, &stored.attributes.promotional_text),
                "supportUrl" => (&sent.support_url, &stored.attributes.support_url),
                _ => (&sent.whats_new, &stored.attributes.whats_new),
            };
            let at = first_diff_index(
                sent.as_deref().unwrap_or(""),
                stored.as_deref().unwrap_or(""),
            );
            format!("{name} (first difference at char {at})")
        })
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::bail!("read-back mismatch on {id}: {details}")
}

/// Read the app info localization back and fail if a sent field differs.
async fn verify_app_info_localization(
    client: &Client,
    id: &str,
    sent: &AppInfoLocalizationUpdateAttributes,
    no_verify: bool,
) -> Result<()> {
    if no_verify {
        return Ok(());
    }
    let stored = client.get_app_info_localization(id).await?;
    let mismatched = app_info_localization::mismatched_fields(sent, &stored.attributes);
    if mismatched.is_empty() {
        return Ok(());
    }
    anyhow::bail!("read-back mismatch on {id}: {}", mismatched.join(", "))
}

/// Validate a `--version-string` before sending it. Apple takes one to
/// three period-separated integers (`1.1` and `1.1.0` are both fine) and
/// answers anything else with an opaque error, so the shape is checked
/// here where the message can name the offending flag. Shared by create
/// and update because both write the same attribute.
fn validate_version_string(version_string: &str) -> Result<()> {
    let parts = version_string.split('.').collect::<Vec<_>>();
    let well_formed = parts.len() <= 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if !well_formed {
        anyhow::bail!(
            "invalid --version-string `{version_string}`: expected one to three \
             period-separated numbers, e.g. `1.1.0`"
        );
    }
    Ok(())
}

use smbcloud_ascapi_aso::app_store_version_localization::WHATS_NEW_MAX_LEN;

/// Validate a `--whats-new` text before sending it. App Store Connect caps
/// the field at [`WHATS_NEW_MAX_LEN`] characters and answers with an opaque
/// error otherwise, so the length is checked here where the message can
/// name the offending flag. Shared by `build-localizations create` and
/// `update` because both write the same attribute, and called before the
/// dry-run print so `--dry-run` catches the limit too.
fn validate_whats_new(whats_new: &str) -> Result<()> {
    let len = whats_new.chars().count();
    if len > WHATS_NEW_MAX_LEN {
        anyhow::bail!(
            "--whats-new is {len} characters; App Store Connect accepts at most \
             {WHATS_NEW_MAX_LEN}. Shorten the note and try again."
        );
    }
    Ok(())
}

/// Convert Apple's gzip-compressed TSV report to JSON without normalizing
/// columns: report layouts vary by report type and Apple can add columns.
fn sales_report_as_json(gzip: &[u8]) -> Result<Vec<serde_json::Value>> {
    use flate2::read::GzDecoder;
    use serde_json::{Map, Value};

    let decoder = GzDecoder::new(gzip);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .has_headers(true)
        .flexible(true)
        .from_reader(decoder);

    let raw_headers = reader
        .headers()
        .context("reading the TSV header from Apple's sales report")?
        .iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if raw_headers.is_empty() {
        anyhow::bail!("Apple's sales report has no TSV headers")
    }

    // Apple may add blank or repeated columns. JSON objects require unique,
    // non-empty keys, so retain valid headers and assign stable fallbacks to
    // the rest instead of discarding an otherwise usable report.
    let mut used_headers = HashSet::new();
    let headers = raw_headers
        .into_iter()
        .enumerate()
        .map(|(index, header)| {
            let base = if header.is_empty() {
                format!("column_{}", index + 1)
            } else {
                header
            };
            let mut name = base.clone();
            let mut suffix = 2;
            while !used_headers.insert(name.clone()) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            name
        })
        .collect::<Vec<_>>();

    let mut rows = Vec::new();
    for (index, record) in reader.records().enumerate() {
        let record = record.with_context(|| format!("parsing TSV row {}", index + 2))?;
        let mut row_headers = headers.clone();
        let mut used_row_headers = row_headers.iter().cloned().collect::<HashSet<_>>();
        for column in row_headers.len()..record.len() {
            let base = format!("extra_column_{}", column + 1);
            let mut name = base.clone();
            let mut suffix = 2;
            while !used_row_headers.insert(name.clone()) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            row_headers.push(name);
        }
        let object = row_headers
            .iter()
            .zip(record.iter())
            .map(|(header, value)| (header.clone(), Value::String(value.to_owned())))
            .collect::<Map<_, _>>();
        rows.push(Value::Object(object));
    }
    Ok(rows)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    if cli.mcp {
        return smbcloud_ascapi_mcp::serve().await;
    }

    if let Some(Command::AppGallery {
        service_account,
        client_id,
        command,
    }) = cli.command
    {
        return run_appgallery(
            service_account.as_deref(),
            client_id.as_deref(),
            command,
            cli.dry_run,
        )
        .await;
    }

    if let Some(Command::Admob {
        admob_oauth_client,
        account,
        command,
    }) = cli.command
    {
        return run_admob(
            admob_oauth_client.as_deref(),
            account.as_deref(),
            command,
            cli.dry_run,
        )
        .await;
    }

    if let Some(Command::Play {
        play_service_account,
        command,
    }) = cli.command
    {
        return run_play(play_service_account.as_deref(), command, cli.dry_run).await;
    }

    if let Some(Command::Amazon {
        credentials,
        command,
    }) = cli.command
    {
        return run_amazon(credentials.as_deref(), command, cli.dry_run).await;
    }

    if let Some(Command::Msstore {
        msstore_env,
        command,
    }) = cli.command
    {
        return run_msstore(msstore_env.as_deref(), command, cli.dry_run).await;
    }

    if let Some(Command::OndeStore {
        key_file,
        url,
        command,
    }) = cli.command
    {
        return run_onde_store(key_file.as_deref(), url.as_deref(), command, cli.dry_run).await;
    }

    if let Some(Command::Xiaomi {
        xiaomi_env,
        command,
    }) = cli.command
    {
        return run_xiaomi(xiaomi_env.as_deref(), command, cli.dry_run).await;
    }

    let key_id = cli
        .key_id
        .clone()
        .context("--key-id is required (or set ASC_API_KEY)")?;
    let issuer_id = cli
        .issuer_id
        .clone()
        .context("--issuer-id is required (or set ASC_ISSUER_ID)")?;

    let private_key_path = cli.private_key_path.clone().unwrap_or_else(|| {
        let mut path = dirs_home();
        path.push(".appstoreconnect");
        path.push("private_keys");
        path.push(format!("AuthKey_{key_id}.p8"));
        path
    });

    let altool_auth = AltoolAuth {
        key_id: key_id.clone(),
        issuer_id: issuer_id.clone(),
        private_key_path: private_key_path.clone(),
    };
    let api_key = ApiKey::from_p8_file(&key_id, &issuer_id, &private_key_path)
        .with_context(|| format!("loading App Store Connect API key from {private_key_path:?}"))?;
    let client = Client::new(api_key);

    let Some(command) = cli.command else {
        anyhow::bail!("no subcommand given; run `asc --help`, or `asc --mcp` for the MCP server")
    };

    match command {
        Command::AppGallery { .. }
        | Command::Amazon { .. }
        | Command::Msstore { .. }
        | Command::Xiaomi { .. }
        | Command::OndeStore { .. }
        | Command::Play { .. }
        | Command::Admob { .. } => {
            unreachable!("handled before App Store Connect credentials")
        }
        Command::Apps { command } => run_apps(&client, &altool_auth, command, cli.dry_run).await,
        Command::Users { command } => run_users(&client, command, cli.dry_run).await,
        Command::BundleIds { command } => run_bundle_ids(&client, command, cli.dry_run).await,
        Command::AppStoreVersions { command } => {
            run_app_store_versions(&client, command, cli.dry_run).await
        }
        Command::AppStoreReviewDetails { command } => {
            run_app_store_review_details(&client, command, cli.dry_run).await
        }
        Command::AppCategories { command } => run_app_categories(&client, command).await,
        Command::AppInfos { command } => run_app_infos(&client, command, cli.dry_run).await,
        Command::AppInfoLocalizations { command } => {
            run_app_info_localizations(&client, command, cli.dry_run).await
        }
        Command::AppStoreVersionLocalizations { command } => {
            run_app_store_version_localizations(&client, command, cli.dry_run).await
        }
        Command::AppScreenshotSets { command } => {
            run_app_screenshot_sets(&client, command, cli.dry_run).await
        }
        Command::AppScreenshots { command } => {
            run_app_screenshots(&client, command, cli.dry_run).await
        }
        Command::AppPrices { command } => run_app_prices(&client, command).await,
        Command::InAppPurchases { command } => {
            run_in_app_purchases(&client, command, cli.dry_run).await
        }
        Command::Subscriptions { command } => {
            run_subscriptions(&client, command, cli.dry_run).await
        }
        Command::Certificates { command } => run_certificates(&client, command, cli.dry_run).await,
        Command::Profiles { command } => run_profiles(&client, command, cli.dry_run).await,
        Command::ReviewSubmissions { command } => {
            run_review_submissions(&client, command, cli.dry_run).await
        }
        Command::SalesReports { command } => run_sales_reports(&client, command).await,
        Command::Testflight { command } => run_testflight(&client, command, cli.dry_run).await,
        #[cfg(target_os = "macos")]
        Command::Signing { command } => run_signing(&client, command).await,
    }
}

/// macOS-only signing diagnostics. Kept out of MCP: a tool call doesn't
/// need to inspect the operator's login keychain.
#[cfg(target_os = "macos")]
async fn run_signing(client: &Client, command: SigningCommand) -> Result<()> {
    match command {
        SigningCommand::Doctor => {
            let report = smbcloud_ascapi_frontend::run_doctor(client)
                .await
                .map_err(|error| anyhow::anyhow!(error))?;
            print_json(&report)
        }
    }
}

fn dirs_home() -> PathBuf {
    // Avoids pulling in the `dirs` crate for a single lookup; $HOME is set
    // on every platform this CLI targets (macOS/Linux CI runners).
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

async fn run_sales_reports(client: &Client, command: SalesReportsCommand) -> Result<()> {
    match command {
        SalesReportsCommand::Download {
            vendor_number,
            frequency,
            report_date,
            report_type,
            report_subtype,
            version,
            output,
        } => {
            let report = client
                .download_sales_report(&SalesReportRequest {
                    vendor_number,
                    frequency,
                    report_date,
                    report_type,
                    report_subtype,
                    version,
                })
                .await?;
            let rows = sales_report_as_json(&report)?;
            if let Some(path) = output {
                let json = serde_json::to_vec_pretty(&rows)?;
                std::fs::write(&path, json)
                    .with_context(|| format!("writing sales report JSON to {}", path.display()))?;
            } else {
                print_json(&rows)?;
            }
            Ok(())
        }
    }
}

async fn run_testflight(client: &Client, command: TestflightCommand, dry_run: bool) -> Result<()> {
    match command {
        TestflightCommand::Groups { command } => match command {
            BetaGroupsCommand::List { app_id } => {
                let groups = client.list_beta_groups(&app_id).await?;
                print_json(&groups)
            }
            BetaGroupsCommand::Get { group_id } => {
                let group = client.get_beta_group(&group_id).await?;
                print_json(&group)
            }
            BetaGroupsCommand::AddBuild {
                group_id,
                build_ids,
            } => {
                if dry_run {
                    println!(
                        "[dry-run] would add {} build(s) to beta group {group_id}: {}",
                        build_ids.len(),
                        build_ids.join(", ")
                    );
                    return Ok(());
                }
                let ids: Vec<&str> = build_ids.iter().map(String::as_str).collect();
                client.add_builds_to_beta_group(&group_id, &ids).await?;
                println!("Added {} build(s) to group {group_id}.", build_ids.len());
                Ok(())
            }
        },
        TestflightCommand::AppReviewDetail { command } => match command {
            BetaAppReviewDetailCommand::Get { app_id } => {
                let detail = client.get_beta_app_review_detail(&app_id).await?;
                print_json(&detail)
            }
            BetaAppReviewDetailCommand::Update {
                app_id,
                contact_email,
                contact_first_name,
                contact_last_name,
                contact_phone,
                demo_account_name,
                demo_account_password,
                demo_account_required,
                notes,
            } => {
                let update = BetaAppReviewDetailUpdate {
                    contact_email,
                    contact_first_name,
                    contact_last_name,
                    contact_phone,
                    demo_account_name,
                    demo_account_password,
                    demo_account_required,
                    notes,
                };
                if dry_run {
                    println!("[dry-run] would update Beta App Review detail for app {app_id}:");
                    print_json(&update)?;
                    return Ok(());
                }
                let detail = client
                    .update_beta_app_review_detail(&app_id, update)
                    .await?;
                print_json(&detail)
            }
        },
        TestflightCommand::AppReviewSubmissions { command } => match command {
            BetaAppReviewSubmissionsCommand::List { build_id } => {
                let submissions = client.list_beta_app_review_submissions(&build_id).await?;
                print_json(&submissions)
            }
            BetaAppReviewSubmissionsCommand::Submit { build_id } => {
                if dry_run {
                    println!("[dry-run] would submit build {build_id} to Beta App Review.");
                    return Ok(());
                }
                let submission = client.submit_build_for_beta_review(&build_id).await?;
                print_json(&submission)
            }
        },
        TestflightCommand::BuildLocalizations { command } => match command {
            BetaBuildLocalizationsCommand::List { build_id } => {
                print_json(&client.list_beta_build_localizations(&build_id).await?)
            }
            BetaBuildLocalizationsCommand::Create {
                build_id,
                locale,
                whats_new,
                whats_new_file,
            } => {
                let whats_new = text_arg(whats_new, whats_new_file, "--whats-new-file")?
                    .context("one of --whats-new or --whats-new-file is required")?;
                validate_whats_new(&whats_new)?;
                if dry_run {
                    println!(
                        "[dry-run] would create the {locale} \"What to Test\" note on build {build_id}:"
                    );
                    return print_json(&serde_json::json!({ "whatsNew": whats_new }));
                }
                let created = client
                    .create_beta_build_localization(&build_id, &locale, Some(&whats_new))
                    .await?;
                print_json(&created)
            }
            BetaBuildLocalizationsCommand::Update {
                id,
                whats_new,
                whats_new_file,
            } => {
                let whats_new = text_arg(whats_new, whats_new_file, "--whats-new-file")?
                    .context("one of --whats-new or --whats-new-file is required")?;
                validate_whats_new(&whats_new)?;
                if dry_run {
                    println!("[dry-run] would update \"What to Test\" note {id}:");
                    return print_json(&serde_json::json!({ "whatsNew": whats_new }));
                }
                print_json(
                    &client
                        .update_beta_build_localization(&id, &whats_new)
                        .await?,
                )
            }
        },
    }
}

async fn run_apps(
    client: &Client,
    altool_auth: &AltoolAuth,
    command: AppsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppsCommand::List { bundle_id } => {
            let apps = client.list_apps(bundle_id.as_deref()).await?;
            print_json(&apps)
        }
        AppsCommand::Get { app_id } => print_json(&client.get_app(&app_id).await?),
        AppsCommand::Update {
            app_id,
            primary_locale,
            content_rights,
        } => {
            let attributes = AppUpdateAttributes {
                primary_locale,
                content_rights_declaration: content_rights
                    .map(|rights| rights.as_api().to_string()),
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            let sent = attributes.content_rights_declaration.clone();
            print_json(&client.update_app(&app_id, attributes).await?)?;
            if let Some(sent) = sent {
                let stored = client.get_app(&app_id).await?;
                if stored.attributes.content_rights_declaration.as_deref() != Some(sent.as_str()) {
                    anyhow::bail!("read-back mismatch on {app_id}: contentRightsDeclaration");
                }
            }
            Ok(())
        }
        AppsCommand::Infos { app_id } => print_json(&client.list_app_infos(&app_id).await?),
        AppsCommand::Builds {
            app_id,
            version,
            pre_release_version,
            processing_state,
        } => {
            let filter = BuildFilter {
                version,
                pre_release_version,
                processing_state,
            };
            print_json(&client.list_builds(&app_id, &filter).await?)
        }
        AppsCommand::Build { id } => print_json(&client.get_build(&id).await?),
        AppsCommand::SetEncryption {
            build_id,
            uses_non_exempt_encryption,
        } => {
            let attributes = BuildUpdateAttributes {
                uses_non_exempt_encryption: Some(uses_non_exempt_encryption),
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            print_json(&client.update_build(&build_id, attributes).await?)
        }
        AppsCommand::PreReleaseVersions { app_id, platform } => {
            let platform = platform.map(Platform::from);
            print_json(&client.list_pre_release_versions(&app_id, platform).await?)
        }
        AppsCommand::Validate { package } => {
            if dry_run {
                let mut argv = vec!["xcrun".to_string()];
                argv.extend(
                    upload::altool_args(&package, altool_auth, AltoolOp::Validate, false)
                        .iter()
                        .map(|arg| arg.to_string_lossy().into_owned()),
                );
                return print_json(&serde_json::json!({ "dry_run": true, "command": argv }));
            }
            let auth = altool_auth.clone();
            let outcome = tokio::task::spawn_blocking(move || validate_app(&package, &auth))
                .await?
                .map_err(anyhow::Error::msg)?;
            print_json(&outcome)?;
            match outcome.exit_code {
                _ if outcome.success => {}
                Some(code) => anyhow::bail!("altool validation failed with exit code {code}"),
                None => anyhow::bail!("altool validation was killed by a signal"),
            }
            Ok(())
        }
        AppsCommand::Upload { package, wait } => {
            if dry_run {
                let mut argv = vec!["xcrun".to_string()];
                argv.extend(
                    upload::altool_args(&package, altool_auth, AltoolOp::Upload, wait)
                        .iter()
                        .map(|arg| arg.to_string_lossy().into_owned()),
                );
                return print_json(&serde_json::json!({ "dry_run": true, "command": argv }));
            }
            let auth = altool_auth.clone();
            let outcome =
                tokio::task::spawn_blocking(move || upload_package(&package, &auth, wait))
                    .await?
                    .map_err(anyhow::Error::msg)?;
            print_json(&outcome)?;
            match outcome.exit_code {
                _ if outcome.success => {}
                Some(code) => anyhow::bail!("altool upload failed with exit code {code}"),
                None => anyhow::bail!("altool upload was killed by a signal"),
            }
            Ok(())
        }
        AppsCommand::AwaitProcessing {
            app_id,
            version,
            pre_release_version,
            interval,
            timeout,
            uses_non_exempt_encryption,
        } => {
            let filter = BuildFilter {
                version,
                pre_release_version,
                processing_state: None,
            };
            let config = AwaitConfig {
                interval: Duration::from_secs(interval),
                timeout: Duration::from_secs(timeout),
            };
            let outcome = await_processing(client, &app_id, &filter, config)
                .await
                .map_err(anyhow::Error::msg)?;
            match uses_non_exempt_encryption {
                Some(answer) if outcome.valid => {
                    let compliance =
                        answer_missing_compliance(client, &outcome.build_id, answer, dry_run)
                            .await
                            .map_err(anyhow::Error::msg)?;
                    print_json(&serde_json::json!({
                        "build": outcome,
                        "compliance": compliance,
                    }))?;
                }
                _ => print_json(&outcome)?,
            }
            if outcome.timed_out {
                anyhow::bail!(
                    "timed out after {}s waiting for processing",
                    outcome.waited_secs
                );
            }
            if !outcome.valid {
                anyhow::bail!(
                    "build finished processing but is not valid (state: {})",
                    outcome.processing_state.as_deref().unwrap_or("unknown")
                );
            }
            Ok(())
        }
    }
}

async fn run_users(client: &Client, command: UsersCommand, dry_run: bool) -> Result<()> {
    match command {
        UsersCommand::List => {
            let mut rows = Vec::new();
            for user in client.list_users().await? {
                let apps = client.user_visible_app_ids(&user.id).await?;
                rows.push(serde_json::json!({ "user": user, "visibleApps": apps }));
            }
            print_json(&rows)
        }
        UsersCommand::Invitations => {
            let mut rows = Vec::new();
            for invitation in client.list_user_invitations().await? {
                let apps = client.invitation_visible_app_ids(&invitation.id).await?;
                rows.push(serde_json::json!({ "invitation": invitation, "visibleApps": apps }));
            }
            print_json(&rows)
        }
        UsersCommand::Invite {
            email,
            first_name,
            last_name,
            roles,
            apps,
            all_apps,
            provisioning_allowed,
        } => {
            let body = InviteRequest {
                email,
                first_name,
                last_name,
                roles: roles.into_iter().map(UserRole::from).collect(),
                app_ids: apps,
                all_apps,
                provisioning_allowed,
            }
            .into_body()?;
            if dry_run_guard(dry_run, &body)? {
                return Ok(());
            }
            let invitation = client.invite_user(&body).await?;
            // Read it back: what Apple stored is what the invitee will get.
            // Apple answers 404 for a second or two after creating it, so retry.
            let mut attempt = 0;
            let granted = loop {
                match client.invitation_visible_app_ids(&invitation.id).await {
                    Err(smbcloud_ascapi_core::Error::Api { status: 404, .. }) if attempt < 5 => {
                        attempt += 1;
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                    other => break other?,
                }
            };
            print_json(&serde_json::json!({ "invitation": invitation, "visibleApps": granted }))
        }
    }
}

async fn run_bundle_ids(client: &Client, command: BundleIdsCommand, dry_run: bool) -> Result<()> {
    match command {
        BundleIdsCommand::List { identifier } => {
            print_json(&client.list_bundle_ids(identifier.as_deref()).await?)
        }
        BundleIdsCommand::Create {
            identifier,
            name,
            platform,
        } => {
            let attributes = BundleIdCreateAttributes {
                identifier,
                name,
                platform: platform.into(),
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            print_json(&client.create_bundle_id(attributes).await?)
        }
    }
}

async fn run_app_store_review_details(
    client: &Client,
    command: AppStoreReviewDetailsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppStoreReviewDetailsCommand::Get {
            app_store_version_id,
        } => {
            let detail = client
                .get_app_store_review_detail(&app_store_version_id)
                .await?;
            print_json(&detail)
        }
        AppStoreReviewDetailsCommand::Set(args) => {
            let ReviewDetailSetArgs {
                app_store_version_id,
                contact_first_name,
                contact_last_name,
                contact_phone,
                contact_email,
                demo_account_name,
                demo_account_password,
                demo_account_password_file,
                demo_account_required,
                notes,
                notes_file,
            } = *args;
            let write = AppStoreReviewDetailWrite {
                contact_first_name,
                contact_last_name,
                contact_phone,
                contact_email,
                demo_account_name,
                demo_account_password: text_arg(
                    demo_account_password,
                    demo_account_password_file,
                    "--demo-account-password-file",
                )?,
                demo_account_required,
                notes: text_arg(notes, notes_file, "--notes-file")?,
            };
            if let Some(notes) = &write.notes {
                if notes.chars().count() > NOTES_MAX_LEN {
                    anyhow::bail!("notes are over {NOTES_MAX_LEN} characters");
                }
            }
            let existing = client
                .get_app_store_review_detail(&app_store_version_id)
                .await?;
            if dry_run {
                let mut shown = serde_json::to_value(&write)?;
                // The password is never printed.
                if shown.get("demoAccountPassword").is_some() {
                    shown["demoAccountPassword"] = "<hidden>".into();
                }
                println!(
                    "[dry-run] would {} the review information of version {app_store_version_id}:",
                    if existing.is_some() {
                        "update"
                    } else {
                        "create"
                    }
                );
                return print_json(&shown);
            }
            let saved = match existing {
                Some(detail) => {
                    client
                        .update_app_store_review_detail(&detail.id, write)
                        .await?
                }
                None => {
                    client
                        .create_app_store_review_detail(&app_store_version_id, write)
                        .await?
                }
            };
            print_json(&saved)
        }
    }
}

async fn run_app_store_versions(
    client: &Client,
    command: AppStoreVersionsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppStoreVersionsCommand::List { app_id, platform } => {
            let versions = client
                .list_app_store_versions(&app_id, platform.map(Into::into))
                .await?;
            print_json(&versions)
        }
        AppStoreVersionsCommand::Get { id } => {
            print_json(&client.get_app_store_version(&id).await?)
        }
        AppStoreVersionsCommand::Create {
            app_id,
            platform,
            version_string,
            copyright,
        } => {
            validate_version_string(&version_string)?;
            let attributes = AppStoreVersionCreateAttributes {
                platform: platform.into(),
                version_string,
                copyright,
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            print_json(&client.create_app_store_version(&app_id, attributes).await?)
        }
        AppStoreVersionsCommand::Update {
            id,
            version_string,
            copyright,
            release_type,
            earliest_release_date,
        } => {
            if version_string.is_none()
                && copyright.is_none()
                && release_type.is_none()
                && earliest_release_date.is_none()
            {
                anyhow::bail!(
                    "nothing to update: pass --version-string, --copyright, --release-type and/or --earliest-release-date"
                );
            }
            let release_type = release_type.map(ReleaseType::from);
            release_controls::validate_release_controls(
                release_type,
                earliest_release_date.as_deref(),
            )
            .map_err(anyhow::Error::msg)?;
            if let Some(version_string) = version_string.as_deref() {
                validate_version_string(version_string)?;
            }
            let fields = AppStoreVersionUpdateFields {
                version_string,
                copyright,
                release_type,
                earliest_release_date,
            };
            if dry_run_guard(dry_run, &fields)? {
                return Ok(());
            }
            // The version read back after the update, which is what proves
            // the release type took.
            print_json(
                &release_controls::update_release_controls(client, &id, fields)
                    .await
                    .map_err(anyhow::Error::msg)?,
            )
        }
        AppStoreVersionsCommand::Release { id } => {
            let outcome = release_controls::release_version(client, &id, dry_run)
                .await
                .map_err(anyhow::Error::msg)?;
            if outcome.dry_run {
                println!("# dry run — request body that would be sent:");
            }
            print_json(&outcome)
        }
        AppStoreVersionsCommand::PhasedRelease { id, action } => {
            let outcome = release_controls::phased_release(client, &id, action.into(), dry_run)
                .await
                .map_err(anyhow::Error::msg)?;
            if outcome.dry_run {
                println!("# dry run — request body that would be sent:");
            }
            print_json(&outcome)
        }
        AppStoreVersionsCommand::Delete { id } => {
            if dry_run {
                println!("# dry run — would DELETE /v1/appStoreVersions/{id}");
                return Ok(());
            }
            client.delete_app_store_version(&id).await?;
            println!("deleted {id}");
            Ok(())
        }
        AppStoreVersionsCommand::Build { id } => {
            let build = client.get_app_store_version_build(&id).await?;
            if build.is_none() {
                eprintln!("no build attached");
            }
            print_json(&build)
        }
        AppStoreVersionsCommand::SetBuild {
            id,
            build_id,
            no_verify,
        } => {
            if dry_run {
                println!(
                    "# dry run — would PATCH /v1/appStoreVersions/{id} relationships.build → {build_id}"
                );
                return Ok(());
            }
            let attached = attach_build(client, &id, &build_id, !no_verify)
                .await
                .map_err(anyhow::Error::msg)?;
            print_json(&attached)
        }
    }
}

async fn run_review_submissions(
    client: &Client,
    command: ReviewSubmissionsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        ReviewSubmissionsCommand::List {
            app_id,
            platform,
            state,
        } => {
            let states: Vec<&str> = state.as_deref().into_iter().collect();
            let submissions = client
                .list_review_submissions(&app_id, platform.map(Into::into), &states)
                .await?;
            print_json(&submissions)
        }
        ReviewSubmissionsCommand::Submit { app_id, version_id } => {
            let plan = review::plan_submission(client, &app_id, &version_id)
                .await
                .map_err(anyhow::Error::msg)?;
            if dry_run {
                match &plan.blocked {
                    Some(reason) => println!("# dry run — would not submit: {reason}"),
                    None => println!("# dry run — would submit this plan for review:"),
                }
                return print_json(&plan);
            }
            let submitted = review::submit_for_review(client, plan)
                .await
                .map_err(anyhow::Error::msg)?;
            print_json(&submitted)
        }
        ReviewSubmissionsCommand::Cancel { id } => {
            if dry_run {
                println!("# dry run — would PATCH /v1/reviewSubmissions/{id} canceled: true");
                return Ok(());
            }
            print_json(&client.cancel_review_submission(&id).await?)
        }
        ReviewSubmissionsCommand::Items { id } => {
            print_json(&client.list_review_submission_items(&id).await?)
        }
    }
}

async fn run_subscriptions(
    client: &Client,
    command: SubscriptionsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        SubscriptionsCommand::List { app_id } => {
            print_json(&client.list_app_subscriptions(&app_id).await?)
        }
        SubscriptionsCommand::Get { id, group_id } => {
            let subscription = client.get_subscription(&id).await?;
            let localizations = client.list_subscription_localizations(&id).await?;
            let group_localizations = client.list_group_localizations(&group_id).await?;
            let prices = client.list_subscription_prices(&id).await?;
            let screenshot = client.get_subscription_review_screenshot(&id).await?;
            let images = client.list_subscription_images(&id).await?;
            print_json(&serde_json::json!({
                "subscription": subscription,
                "localizations": localizations,
                "groupLocalizations": group_localizations,
                "prices": prices,
                "reviewScreenshot": screenshot,
                "promotionalImages": images,
            }))
        }
        SubscriptionsCommand::Localize {
            id,
            locale,
            name,
            description,
        } => {
            use smbcloud_ascapi_iap::subscription_metadata::{
                localization_create_body, DESCRIPTION_MAX_LEN, NAME_MAX_LEN,
            };
            check_len("--name", &name, NAME_MAX_LEN)?;
            if let Some(d) = &description {
                check_len("--description", d, DESCRIPTION_MAX_LEN)?;
            }
            let existing = client
                .list_subscription_localizations(&id)
                .await?
                .into_iter()
                .find(|l| l.attributes.locale.as_deref() == Some(locale.as_str()));
            if dry_run {
                println!(
                    "# dry run: would {} this localization of subscription {id}:",
                    if existing.is_some() {
                        "update"
                    } else {
                        "create"
                    }
                );
                return print_json(&localization_create_body(
                    &id,
                    &locale,
                    &name,
                    description.as_deref(),
                ));
            }
            let written = match existing {
                Some(found) => {
                    client
                        .update_subscription_localization(&found.id, &name, description.as_deref())
                        .await?
                }
                None => {
                    client
                        .create_subscription_localization(
                            &id,
                            &locale,
                            &name,
                            description.as_deref(),
                        )
                        .await?
                }
            };
            let back = client
                .list_subscription_localizations(&id)
                .await?
                .into_iter()
                .find(|l| l.id == written.id)
                .context("the localization was written but is missing when read back")?;
            if back.attributes.name.as_deref() != Some(name.as_str())
                || description.is_some() && back.attributes.description != description
            {
                anyhow::bail!(
                    "localization {} reads back differently from what was sent",
                    back.id
                );
            }
            print_json(&back)
        }
        SubscriptionsCommand::GroupLocalize {
            group_id,
            locale,
            name,
            custom_app_name,
        } => {
            use smbcloud_ascapi_iap::subscription_metadata::group_localization_create_body;
            let existing = client
                .list_group_localizations(&group_id)
                .await?
                .into_iter()
                .find(|l| l.attributes.locale.as_deref() == Some(locale.as_str()));
            if dry_run {
                println!(
                    "# dry run: would {} this localization of group {group_id}:",
                    if existing.is_some() {
                        "update"
                    } else {
                        "create"
                    }
                );
                return print_json(&group_localization_create_body(
                    &group_id,
                    &locale,
                    &name,
                    custom_app_name.as_deref(),
                ));
            }
            let written = match existing {
                Some(found) => {
                    client
                        .update_group_localization(&found.id, &name, custom_app_name.as_deref())
                        .await?
                }
                None => {
                    client
                        .create_group_localization(
                            &group_id,
                            &locale,
                            &name,
                            custom_app_name.as_deref(),
                        )
                        .await?
                }
            };
            let back = client
                .list_group_localizations(&group_id)
                .await?
                .into_iter()
                .find(|l| l.id == written.id)
                .context("the localization was written but is missing when read back")?;
            if back.attributes.name.as_deref() != Some(name.as_str()) {
                anyhow::bail!(
                    "localization {} reads back differently from what was sent",
                    back.id
                );
            }
            print_json(&back)
        }
        SubscriptionsCommand::PricePoints { id, territory } => {
            let territory = territory.to_uppercase();
            let points = client
                .list_subscription_price_points(&id, &territory)
                .await?;
            let rows: Vec<_> = points
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "id": p.id,
                        "customerPrice": p.attributes.customer_price,
                        "proceeds": p.attributes.proceeds,
                    })
                })
                .collect();
            print_json(&rows)
        }
        SubscriptionsCommand::SetPrice {
            id,
            territory,
            price: amount,
        } => {
            let territory = territory.to_uppercase();
            let subscription = client.get_subscription(&id).await?;
            if subscription.attributes.state.as_deref() == Some("APPROVED") {
                anyhow::bail!(
                    "{id} is approved and may have subscribers; change its price in App Store \
                     Connect, which asks what happens to them"
                );
            }
            let Some(points) = client
                .equalized_subscription_points(&id, &territory, &amount)
                .await?
            else {
                anyhow::bail!(
                    "{amount} is not one of Apple's price points in {territory}; \
                     `asc subscriptions price-points {id} --territory {territory}` lists them"
                );
            };
            if dry_run {
                println!(
                    "# dry run: would set {} territory prices on subscription {id}:",
                    points.len()
                );
                return print_json(&points);
            }
            client.set_subscription_prices(&id, &points).await?;
            let back = client.list_subscription_prices(&id).await?;
            let missing: Vec<&str> = points
                .iter()
                .filter(|want| {
                    !back.iter().any(|have| {
                        have.territory == want.territory
                            && have.customer_price == want.customer_price
                    })
                })
                .map(|p| p.territory.as_str())
                .collect();
            if !missing.is_empty() {
                anyhow::bail!(
                    "the prices were sent but read back differently in: {}",
                    missing.join(", ")
                );
            }
            print_json(&back)
        }
        SubscriptionsCommand::ReviewNote {
            id,
            note,
            note_file,
        } => {
            let note = text_arg(note, note_file, "--note-file")?.context("pass --note")?;
            check_len(
                "--note",
                &note,
                smbcloud_ascapi_iap::in_app_purchase::REVIEW_NOTE_MAX_LEN,
            )?;
            if dry_run_guard(dry_run, &serde_json::json!({ "reviewNote": note }))? {
                return Ok(());
            }
            client.set_subscription_review_note(&id, &note).await?;
            let back = client.get_subscription(&id).await?;
            if back.attributes.review_note.as_deref() != Some(note.as_str()) {
                anyhow::bail!("the review note reads back differently from what was sent");
            }
            print_json(&back)
        }
        SubscriptionsCommand::ReviewScreenshot { id, path, replace } => {
            let bytes =
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("the image path has no file name")?
                .to_string();
            let existing = client.get_subscription_review_screenshot(&id).await?;
            if existing.is_some() && !replace {
                anyhow::bail!("{id} already has a review screenshot; pass --replace");
            }
            if dry_run {
                println!(
                    "# dry run: would {}upload {file_name} ({} bytes) as the review screenshot of {id}",
                    if existing.is_some() { "delete the current one and " } else { "" },
                    bytes.len()
                );
                return Ok(());
            }
            if let Some(old) = existing {
                client
                    .delete_subscription_review_screenshot(&old.id)
                    .await?;
            }
            let uploaded = client
                .upload_subscription_review_screenshot(&id, file_name, bytes)
                .await?;
            let back = client
                .get_subscription_review_screenshot(&id)
                .await?
                .filter(|s| s.id == uploaded.id)
                .context("the screenshot was committed but does not read back")?;
            print_json(&back)
        }
        SubscriptionsCommand::Images { id } => {
            print_json(&client.list_subscription_images(&id).await?)
        }
        SubscriptionsCommand::PromotionalImage { id, path, replace } => {
            let bytes =
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("the image path has no file name")?
                .to_string();
            let existing = client.list_subscription_images(&id).await?;
            if !existing.is_empty() && !replace {
                anyhow::bail!(
                    "{id} already has {} promotional image(s); pass --replace",
                    existing.len()
                );
            }
            if dry_run {
                println!(
                    "# dry run: would {}upload {file_name} ({} bytes) as the image of subscription {id}",
                    if existing.is_empty() { "" } else { "delete the current images and " },
                    bytes.len()
                );
                return Ok(());
            }
            for old in &existing {
                client.delete_subscription_image(&old.id).await?;
            }
            let uploaded = client
                .upload_subscription_image(&id, file_name, bytes)
                .await?;
            let back = client.list_subscription_images(&id).await?;
            if !back.iter().any(|i| i.id == uploaded.id) {
                anyhow::bail!(
                    "the image was committed but {} does not list it ({})",
                    id,
                    uploaded.id
                );
            }
            print_json(&back)
        }
    }
}

async fn run_app_categories(client: &Client, command: AppCategoriesCommand) -> Result<()> {
    match command {
        AppCategoriesCommand::List { platform } => print_json(
            &client
                .list_app_categories(platform.map(Platform::from))
                .await?,
        ),
    }
}

async fn run_app_infos(client: &Client, command: AppInfosCommand, dry_run: bool) -> Result<()> {
    match command {
        AppInfosCommand::AgeRating { command } => run_age_rating(client, command, dry_run).await,
        AppInfosCommand::Categories { app_info_id } => {
            print_json(&client.get_app_info_categories(&app_info_id).await?)
        }
        AppInfosCommand::SetCategories {
            app_info_id,
            primary,
            primary_subcategories,
            secondary,
            secondary_subcategories,
        } => {
            let categories = AppInfoCategories::new(
                primary,
                primary_subcategories,
                secondary,
                secondary_subcategories,
            )
            .map_err(anyhow::Error::msg)?;
            if categories.is_empty() {
                anyhow::bail!("nothing to set: pass --primary, --secondary or a subcategory");
            }
            if dry_run_guard(dry_run, &categories.relationships())? {
                return Ok(());
            }
            client
                .set_app_info_categories(&app_info_id, &categories)
                .await?;
            let stored = client.get_app_info_categories(&app_info_id).await?;
            print_json(&stored)?;
            let mismatched = categories.mismatched(&stored);
            if !mismatched.is_empty() {
                anyhow::bail!(
                    "read-back mismatch on {app_info_id}: {}",
                    mismatched.join(", ")
                );
            }
            Ok(())
        }
    }
}

async fn run_age_rating(client: &Client, command: AgeRatingCommand, dry_run: bool) -> Result<()> {
    match command {
        AgeRatingCommand::Get { app_info_id } => {
            let declaration = client.get_age_rating(&app_info_id).await?;
            print_json(&declaration.answers)?;
            warn_unanswered(&declaration.answers);
            Ok(())
        }
        AgeRatingCommand::Set { app_info_id, file } => {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("--file: cannot read {}", file.display()))?;
            let value = serde_json::from_str(&text)
                .with_context(|| format!("--file: {} is not JSON", file.display()))?;
            let answers = age_rating::parse_answers(value).map_err(anyhow::Error::msg)?;
            if dry_run_guard(dry_run, &answers)? {
                return Ok(());
            }
            let declaration = client.get_age_rating(&app_info_id).await?;
            client.update_age_rating(&declaration.id, &answers).await?;
            let stored = client.get_age_rating(&app_info_id).await?.answers;
            print_json(&stored)?;
            let mismatched = age_rating::mismatched(&answers, &stored);
            if !mismatched.is_empty() {
                anyhow::bail!(
                    "read-back mismatch on {app_info_id}: {}",
                    mismatched.join(", ")
                );
            }
            warn_unanswered(&stored);
            let app_info = client.get_app_info(&app_info_id).await?;
            eprintln!(
                "App Store age rating: {}",
                app_info
                    .attributes
                    .app_store_age_rating
                    .as_deref()
                    .unwrap_or("not rated yet")
            );
            Ok(())
        }
    }
}

fn warn_unanswered(answers: &age_rating::AgeRatingAnswers) {
    let missing = age_rating::unanswered(answers);
    if !missing.is_empty() {
        eprintln!(
            "warning: not answered: {} (Apple asks some only depending on other answers)",
            missing.join(", ")
        );
    }
}

async fn run_app_info_localizations(
    client: &Client,
    command: AppInfoLocalizationsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppInfoLocalizationsCommand::List { app_info_id } => {
            print_json(&client.list_app_info_localizations(&app_info_id).await?)
        }
        AppInfoLocalizationsCommand::Create {
            app_info_id,
            locale,
            name,
            subtitle,
            privacy,
            no_verify,
        } => {
            let privacy_policy_text = text_arg(
                privacy.privacy_policy_text,
                privacy.privacy_policy_text_file,
                "--privacy-policy-text-file",
            )?;
            let attributes = AppInfoLocalizationCreateAttributes {
                locale,
                name,
                subtitle,
                privacy_policy_url: privacy.privacy_policy_url,
                privacy_choices_url: privacy.privacy_choices_url,
                privacy_policy_text,
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            let sent = AppInfoLocalizationUpdateAttributes {
                name: Some(attributes.name.clone()),
                subtitle: attributes.subtitle.clone(),
                privacy_policy_url: attributes.privacy_policy_url.clone(),
                privacy_choices_url: attributes.privacy_choices_url.clone(),
                privacy_policy_text: attributes.privacy_policy_text.clone(),
            };
            let created = client
                .create_app_info_localization(&app_info_id, attributes)
                .await?;
            print_json(&created)?;
            verify_app_info_localization(client, &created.id, &sent, no_verify).await
        }
        AppInfoLocalizationsCommand::Update {
            id,
            name,
            subtitle,
            privacy,
            no_verify,
        } => {
            let privacy_policy_text = text_arg(
                privacy.privacy_policy_text,
                privacy.privacy_policy_text_file,
                "--privacy-policy-text-file",
            )?;
            let attributes = AppInfoLocalizationUpdateAttributes {
                name,
                subtitle,
                privacy_policy_url: privacy.privacy_policy_url,
                privacy_choices_url: privacy.privacy_choices_url,
                privacy_policy_text,
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            let sent = attributes.clone();
            let updated = client.update_app_info_localization(&id, attributes).await?;
            print_json(&updated)?;
            verify_app_info_localization(client, &updated.id, &sent, no_verify).await
        }
        AppInfoLocalizationsCommand::Delete { id } => {
            if dry_run {
                println!("# dry run — would DELETE /v1/appInfoLocalizations/{id}");
                return Ok(());
            }
            client.delete_app_info_localization(&id).await?;
            println!("deleted {id}");
            Ok(())
        }
    }
}

async fn run_app_store_version_localizations(
    client: &Client,
    command: AppStoreVersionLocalizationsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppStoreVersionLocalizationsCommand::List {
            app_store_version_id,
        } => print_json(
            &client
                .list_app_store_version_localizations(&app_store_version_id)
                .await?,
        ),
        AppStoreVersionLocalizationsCommand::Create {
            app_store_version_id,
            locale,
            description,
            description_file,
            keywords,
            keywords_file,
            whats_new,
            whats_new_file,
            promotional_text,
            promotional_text_file,
            marketing_url,
            support_url,
            no_verify,
        } => {
            let fields = AppStoreVersionLocalizationFields {
                description: text_arg(description, description_file, "--description-file")?,
                keywords: text_arg(keywords, keywords_file, "--keywords-file")?,
                whats_new: text_arg(whats_new, whats_new_file, "--whats-new-file")?,
                promotional_text: text_arg(
                    promotional_text,
                    promotional_text_file,
                    "--promotional-text-file",
                )?,
                marketing_url,
                support_url,
            };
            lint_localization_fields(&fields)?;
            let attributes = AppStoreVersionLocalizationCreateAttributes {
                locale,
                fields: fields.clone(),
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            let created = client
                .create_app_store_version_localization(&app_store_version_id, attributes)
                .await?;
            verify_localization(client, &created.id, &fields, no_verify).await?;
            print_json(&created)
        }
        AppStoreVersionLocalizationsCommand::Update {
            id,
            description,
            description_file,
            keywords,
            keywords_file,
            whats_new,
            whats_new_file,
            promotional_text,
            promotional_text_file,
            marketing_url,
            support_url,
            no_verify,
        } => {
            let fields = AppStoreVersionLocalizationFields {
                description: text_arg(description, description_file, "--description-file")?,
                keywords: text_arg(keywords, keywords_file, "--keywords-file")?,
                whats_new: text_arg(whats_new, whats_new_file, "--whats-new-file")?,
                promotional_text: text_arg(
                    promotional_text,
                    promotional_text_file,
                    "--promotional-text-file",
                )?,
                marketing_url,
                support_url,
            };
            lint_localization_fields(&fields)?;
            if dry_run_guard(dry_run, &fields)? {
                return Ok(());
            }
            let updated = client
                .update_app_store_version_localization(&id, fields.clone())
                .await?;
            verify_localization(client, &updated.id, &fields, no_verify).await?;
            print_json(&updated)
        }
        AppStoreVersionLocalizationsCommand::Delete { id } => {
            if dry_run {
                println!("# dry run — would DELETE /v1/appStoreVersionLocalizations/{id}");
                return Ok(());
            }
            client.delete_app_store_version_localization(&id).await?;
            println!("deleted {id}");
            Ok(())
        }
    }
}

async fn run_app_screenshot_sets(
    client: &Client,
    command: AppScreenshotSetsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppScreenshotSetsCommand::List {
            app_store_version_localization_id,
        } => print_json(
            &client
                .list_app_screenshot_sets(&app_store_version_localization_id)
                .await?,
        ),
        AppScreenshotSetsCommand::Create {
            app_store_version_localization_id,
            display_type,
        } => {
            let attributes = AppScreenshotSetCreateAttributes {
                screenshot_display_type: display_type.into(),
            };
            if dry_run_guard(dry_run, &attributes)? {
                return Ok(());
            }
            print_json(
                &client
                    .create_app_screenshot_set(&app_store_version_localization_id, attributes)
                    .await?,
            )
        }
        AppScreenshotSetsCommand::Delete { id } => {
            if dry_run {
                println!("# dry run — would DELETE /v1/appScreenshotSets/{id}");
                return Ok(());
            }
            client.delete_app_screenshot_set(&id).await?;
            println!("deleted {id}");
            Ok(())
        }
    }
}

async fn run_app_screenshots(
    client: &Client,
    command: AppScreenshotsCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        AppScreenshotsCommand::List {
            app_screenshot_set_id,
        } => print_json(&client.list_app_screenshots(&app_screenshot_set_id).await?),
        AppScreenshotsCommand::Upload {
            app_screenshot_set_id,
            file,
        } => {
            let file_name = file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .with_context(|| format!("{file:?} has no file name"))?;
            let bytes = std::fs::read(&file)
                .with_context(|| format!("reading screenshot file {file:?}"))?;

            if dry_run {
                println!(
                    "# dry run — would upload {file_name} ({} bytes) to appScreenshotSet {app_screenshot_set_id}",
                    bytes.len()
                );
                return Ok(());
            }

            print_json(
                &client
                    .upload_app_screenshot(&app_screenshot_set_id, file_name, bytes)
                    .await?,
            )
        }
        AppScreenshotsCommand::Delete { id } => {
            if dry_run {
                println!("# dry run — would DELETE /v1/appScreenshots/{id}");
                return Ok(());
            }
            client.delete_app_screenshot(&id).await?;
            println!("deleted {id}");
            Ok(())
        }
    }
}

/// Human-readable summary of a certificate, with the fields that decide
/// whether it is usable pulled to the top. Deliberately omits
/// `certificateContent`: it is large, and printing it invites pasting
/// certificate bodies into places they should not go.
#[derive(serde::Serialize)]
struct CertificateSummary {
    id: String,
    name: Option<String>,
    r#type: Option<String>,
    serial_number: Option<String>,
    expiration_date: Option<String>,
    /// Computed here rather than by Apple, which offers no such filter.
    expired: Option<bool>,
}

fn summarize(
    certificate: &smbcloud_ascapi_signing::certificate::Certificate,
) -> CertificateSummary {
    let expiration_date = certificate.attributes.expiration_date.clone();
    // Lexicographic comparison is sound for ISO-8601 UTC timestamps, which
    // is what Apple returns, and avoids a date-parsing dependency for a
    // field that is only ever displayed.
    let now = now_iso8601();
    let expired = expiration_date
        .as_ref()
        .map(|at| at.as_str() < now.as_str());

    CertificateSummary {
        id: certificate.id.clone(),
        name: certificate.attributes.name.clone(),
        r#type: certificate
            .attributes
            .certificate_type
            .map(|t| t.as_api_str().to_string()),
        serial_number: certificate.attributes.serial_number.clone(),
        expiration_date,
        expired,
    }
}

/// Current UTC time as `YYYY-MM-DDTHH:MM:SS`, for comparing against
/// Apple's ISO-8601 expiry strings without pulling in a date library.
fn now_iso8601() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    // Days since the epoch to a civil date, per Howard Hinnant's
    // days_from_civil inverse. Shifting the era to March makes the leap
    // day the last day of the year, which removes every special case.
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        y,
        m,
        d,
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60
    )
}

/// Read-only throughout, so unlike its siblings it takes no `dry_run`:
/// there is no request body to preview.
async fn run_app_prices(client: &Client, command: AppPricesCommand) -> Result<()> {
    match command {
        AppPricesCommand::Schedule { app_id } => {
            print_json(&client.get_app_price_schedule(&app_id).await?)
        }
        AppPricesCommand::List {
            app_id,
            automatic,
            territory,
        } => {
            let kind = if automatic {
                PriceKind::Automatic
            } else {
                PriceKind::Manual
            };
            let prices = client
                .list_app_prices(&app_id, kind, territory.as_deref())
                .await?;
            print_json(&prices)
        }
    }
}

fn check_len(field: &str, value: &str, max: usize) -> Result<()> {
    let len = value.chars().count();
    if len > max {
        anyhow::bail!("{field} is {len} characters; App Store Connect allows {max}");
    }
    Ok(())
}

async fn run_in_app_purchases(
    client: &Client,
    command: InAppPurchasesCommand,
    dry_run: bool,
) -> Result<()> {
    use smbcloud_ascapi_iap::{availability, in_app_purchase, localization, price};
    match command {
        InAppPurchasesCommand::List { app_id } => {
            print_json(&client.list_in_app_purchases(&app_id).await?)
        }
        InAppPurchasesCommand::Get { id } => {
            let product = client.get_in_app_purchase(&id).await?;
            let localizations = client.list_in_app_purchase_localizations(&id).await?;
            let manual_prices = client.list_manual_prices(&id).await?;
            let availability = client.get_in_app_purchase_availability(&id).await?;
            let screenshot = client.get_review_screenshot(&id).await?;
            let images = client.list_promotional_images(&id).await?;
            print_json(&serde_json::json!({
                "product": product,
                "localizations": localizations,
                "manualPrices": manual_prices,
                "availability": availability,
                "reviewScreenshot": screenshot,
                "promotionalImages": images,
            }))
        }
        InAppPurchasesCommand::Create {
            app_id,
            product_id,
            name,
            r#type,
            family_sharable,
            review_note,
            review_note_file,
        } => {
            check_len("--name", &name, in_app_purchase::NAME_MAX_LEN)?;
            let review_note = text_arg(review_note, review_note_file, "--review-note-file")?;
            if let Some(note) = &review_note {
                check_len("--review-note", note, in_app_purchase::REVIEW_NOTE_MAX_LEN)?;
            }
            let existing = client.list_in_app_purchases(&app_id).await?;
            if let Some(found) = existing
                .iter()
                .find(|p| p.attributes.product_id.as_deref() == Some(product_id.as_str()))
            {
                anyhow::bail!(
                    "{product_id} already exists on this app (id {}); use `update`",
                    found.id
                );
            }
            let attributes = InAppPurchaseCreateAttributes {
                name,
                product_id,
                in_app_purchase_type: r#type.into(),
                review_note,
                family_sharable: Some(family_sharable),
            };
            let body = in_app_purchase::create_body(&app_id, attributes.clone());
            if dry_run_guard(dry_run, &body)? {
                return Ok(());
            }
            let created = client
                .create_in_app_purchase(&app_id, attributes.clone())
                .await?;
            let back = client.get_in_app_purchase(&created.id).await?;
            if back.attributes.product_id.as_deref() != Some(attributes.product_id.as_str()) {
                anyhow::bail!(
                    "created {} but reading it back shows a different product id",
                    created.id
                );
            }
            print_json(&back)
        }
        InAppPurchasesCommand::Update {
            id,
            name,
            review_note,
            review_note_file,
        } => {
            let review_note = text_arg(review_note, review_note_file, "--review-note-file")?;
            if let Some(name) = &name {
                check_len("--name", name, in_app_purchase::NAME_MAX_LEN)?;
            }
            if let Some(note) = &review_note {
                check_len("--review-note", note, in_app_purchase::REVIEW_NOTE_MAX_LEN)?;
            }
            if name.is_none() && review_note.is_none() {
                anyhow::bail!("nothing to change: pass --name or --review-note");
            }
            let update = InAppPurchaseUpdateAttributes {
                name,
                review_note,
                family_sharable: None,
            };
            let body = in_app_purchase::update_body(&id, update.clone());
            if dry_run_guard(dry_run, &body)? {
                return Ok(());
            }
            client.update_in_app_purchase(&id, update.clone()).await?;
            let back = client.get_in_app_purchase(&id).await?;
            if update.name.is_some() && back.attributes.name != update.name
                || update.review_note.is_some() && back.attributes.review_note != update.review_note
            {
                anyhow::bail!("updated {id} but reading it back does not match what was sent");
            }
            print_json(&back)
        }
        InAppPurchasesCommand::Localize {
            id,
            locale,
            name,
            description,
        } => {
            check_len("--name", &name, localization::NAME_MAX_LEN)?;
            if let Some(d) = &description {
                check_len("--description", d, localization::DESCRIPTION_MAX_LEN)?;
            }
            let existing = client
                .list_in_app_purchase_localizations(&id)
                .await?
                .into_iter()
                .find(|l| l.attributes.locale.as_deref() == Some(locale.as_str()));
            let written = match existing {
                Some(found) => {
                    let update = LocalizationUpdate {
                        name: Some(name.clone()),
                        description: description.clone(),
                    };
                    if dry_run_guard(
                        dry_run,
                        &localization::update_body(&found.id, update.clone()),
                    )? {
                        return Ok(());
                    }
                    client
                        .update_in_app_purchase_localization(&found.id, update)
                        .await?
                }
                None => {
                    let body =
                        localization::create_body(&id, &locale, &name, description.as_deref());
                    if dry_run_guard(dry_run, &body)? {
                        return Ok(());
                    }
                    client
                        .create_in_app_purchase_localization(
                            &id,
                            &locale,
                            &name,
                            description.as_deref(),
                        )
                        .await?
                }
            };
            let back = client
                .list_in_app_purchase_localizations(&id)
                .await?
                .into_iter()
                .find(|l| l.id == written.id)
                .context("the localization was written but is missing when read back")?;
            if back.attributes.name.as_deref() != Some(name.as_str())
                || description.is_some() && back.attributes.description != description
            {
                anyhow::bail!(
                    "localization {} reads back differently from what was sent",
                    back.id
                );
            }
            print_json(&back)
        }
        InAppPurchasesCommand::PricePoints { id, territory } => {
            let territory = territory.to_uppercase();
            let points = client.list_price_points(&id, &territory).await?;
            let rows: Vec<_> = points
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "id": p.id,
                        "customerPrice": p.attributes.customer_price,
                        "proceeds": p.attributes.proceeds,
                    })
                })
                .collect();
            print_json(&rows)
        }
        InAppPurchasesCommand::SetPrice {
            id,
            territory,
            price: amount,
        } => {
            let territory = territory.to_uppercase();
            let Some(point) = client.find_price_point(&id, &territory, &amount).await? else {
                anyhow::bail!(
                    "{amount} is not one of Apple's price points in {territory}; \
                     `asc in-app-purchases price-points {id} --territory {territory}` lists them"
                );
            };
            let body = price::schedule_body(&id, &territory, &point.id);
            if dry_run_guard(dry_run, &body)? {
                return Ok(());
            }
            client
                .set_price_schedule(&id, &territory, &point.id)
                .await?;
            let prices = client.list_manual_prices(&id).await?;
            let matches = prices.iter().any(|p| {
                p.territory.as_deref() == Some(territory.as_str())
                    && p.customer_price.as_deref() == Some(amount.as_str())
            });
            if !matches {
                anyhow::bail!(
                    "the price schedule was posted but reads back without {amount} in {territory}"
                );
            }
            print_json(&prices)
        }
        InAppPurchasesCommand::SetAvailability {
            id,
            all_territories,
            territory,
            no_new_territories,
        } => {
            let mut codes: Vec<String> = if all_territories {
                client
                    .list_territories()
                    .await?
                    .into_iter()
                    .map(|t| t.id)
                    .collect()
            } else {
                territory.iter().map(|t| t.to_uppercase()).collect()
            };
            codes.sort();
            codes.dedup();
            let body = availability::availability_body(&id, &codes, !no_new_territories);
            if dry_run_guard(dry_run, &body)? {
                return Ok(());
            }
            client
                .set_in_app_purchase_availability(&id, &codes, !no_new_territories)
                .await?;
            let back = client
                .get_in_app_purchase_availability(&id)
                .await?
                .context("availability was posted but reads back as unset")?;
            if back.available_in_new_territories != Some(!no_new_territories) {
                anyhow::bail!(
                    "availability reads back with availableInNewTerritories = {:?}, {} was sent",
                    back.available_in_new_territories,
                    !no_new_territories
                );
            }
            if back.territories != codes {
                anyhow::bail!(
                    "availability reads back with {} territories, {} were sent",
                    back.territories.len(),
                    codes.len()
                );
            }
            print_json(&back)
        }
        InAppPurchasesCommand::ReviewScreenshot { id, path, replace } => {
            let bytes =
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("the screenshot path has no file name")?
                .to_string();
            let existing = client.get_review_screenshot(&id).await?;
            if let (Some(old), false) = (&existing, replace) {
                anyhow::bail!(
                    "{id} already has a review screenshot ({}); pass --replace",
                    old.id
                );
            }
            if dry_run {
                println!(
                    "# dry run: would {}upload {file_name} ({} bytes) as the review screenshot of {id}",
                    if existing.is_some() { "delete the current screenshot and " } else { "" },
                    bytes.len()
                );
                return Ok(());
            }
            if let Some(old) = existing {
                client.delete_review_screenshot(&old.id).await?;
            }
            let uploaded = client
                .upload_review_screenshot(&id, file_name, bytes)
                .await?;
            let back = client
                .get_review_screenshot(&id)
                .await?
                .context("the screenshot was committed but reads back as missing")?;
            if back.id != uploaded.id {
                anyhow::bail!(
                    "a different screenshot reads back ({}) than the one uploaded ({})",
                    back.id,
                    uploaded.id
                );
            }
            print_json(&back)
        }
        InAppPurchasesCommand::PromotionalImage { id, path, replace } => {
            let bytes =
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("the image path has no file name")?
                .to_string();
            let existing = client.list_promotional_images(&id).await?;
            if !existing.is_empty() && !replace {
                anyhow::bail!(
                    "{id} already has {} promotional image(s); pass --replace",
                    existing.len()
                );
            }
            if dry_run {
                println!(
                    "# dry run: would {}upload {file_name} ({} bytes) as a promotional image of {id}",
                    if existing.is_empty() { "" } else { "delete the current images and " },
                    bytes.len()
                );
                return Ok(());
            }
            for old in &existing {
                client.delete_promotional_image(&old.id).await?;
            }
            let uploaded = client
                .upload_promotional_image(&id, file_name, bytes)
                .await?;
            let back = client.list_promotional_images(&id).await?;
            if !back.iter().any(|i| i.id == uploaded.id) {
                anyhow::bail!(
                    "the image was committed but {} does not list it ({})",
                    id,
                    uploaded.id
                );
            }
            print_json(&back)
        }
    }
}

async fn run_certificates(
    client: &Client,
    command: CertificatesCommand,
    dry_run: bool,
) -> Result<()> {
    match command {
        CertificatesCommand::List { r#type } => {
            let mut certificates = client.list_certificates(r#type.map(Into::into)).await?;
            certificates.sort_by(|a, b| {
                a.attributes
                    .expiration_date
                    .cmp(&b.attributes.expiration_date)
            });
            let summaries: Vec<_> = certificates.iter().map(summarize).collect();
            print_json(&summaries)
        }

        CertificatesCommand::Create {
            r#type,
            out_dir,
            common_name,
        } => {
            let certificate_type: CertificateType = r#type.into();

            if dry_run {
                // Stop before generating a key: an unused RSA key pair on
                // disk is a small liability, and a dry run should have no
                // side effects at all.
                println!("# dry run — would generate an RSA 2048 key pair and request:");
                print_json(&serde_json::json!({
                    "certificateType": certificate_type.as_api_str(),
                    "commonName": common_name,
                    "outDir": out_dir,
                }))?;
                return Ok(());
            }

            let request = generate_certificate_request(&common_name)
                .context("generating the RSA 2048 key pair and CSR")?;

            std::fs::create_dir_all(&out_dir)
                .with_context(|| format!("creating {}", out_dir.display()))?;

            // Write the private key BEFORE calling Apple. If the request
            // fails we are left with an unused key, which is harmless; the
            // other order risks Apple issuing a certificate whose key we
            // then fail to persist, which is unrecoverable.
            let stem = certificate_type.as_api_str().to_lowercase();
            let key_path = out_dir.join(format!("{stem}.key.pem"));
            write_private_key(&key_path, request.private_key_pem())
                .with_context(|| format!("writing the private key to {}", key_path.display()))?;

            let attributes = CertificateCreateAttributes {
                csr_content: request.csr_pem().to_string(),
                certificate_type,
            };
            let certificate = client.create_certificate(attributes).await?;

            let cer_path = out_dir.join(format!("{stem}.cer"));
            if let Some(content) = certificate.attributes.certificate_content.as_deref() {
                let der =
                    base64_decode(content).context("decoding the certificate Apple returned")?;
                std::fs::write(&cer_path, der)
                    .with_context(|| format!("writing {}", cer_path.display()))?;
            }

            print_json(&serde_json::json!({
                "certificate": summarize(&certificate),
                "privateKey": key_path,
                "certificatePath": cer_path,
                "nextSteps": [
                    format!(
                        "openssl pkcs12 -export -inkey {} -in {} -out {}.p12",
                        key_path.display(), cer_path.display(), stem
                    ),
                    format!("security import {stem}.p12 -k ~/Library/Keychains/login.keychain-db -T /usr/bin/codesign"),
                    "security find-identity -v -p codesigning".to_string(),
                ],
            }))
        }

        CertificatesCommand::Revoke { id, confirm } => {
            if confirm != id {
                anyhow::bail!(
                    "refusing to revoke: pass --confirm {id} to acknowledge that this breaks \
                     every provisioning profile embedding this certificate, for the whole team"
                );
            }
            if dry_run {
                println!("# dry run — would revoke certificate {id}");
                return Ok(());
            }
            client.revoke_certificate(&id).await?;
            print_json(&serde_json::json!({ "revoked": id }))
        }
    }
}

async fn run_profiles(client: &Client, command: ProfilesCommand, dry_run: bool) -> Result<()> {
    use smbcloud_ascapi_frontend::profiles::{download_profile, ProfileSummary};
    use smbcloud_ascapi_frontend::time::now_iso8601;

    match command {
        ProfilesCommand::List {
            name,
            r#type,
            with_bundle_id,
        } => {
            let mut profiles = client
                .list_profiles(name.as_deref(), r#type.map(Into::into))
                .await?;
            profiles.sort_by(|a, b| {
                a.attributes
                    .expiration_date
                    .cmp(&b.attributes.expiration_date)
            });
            let now = now_iso8601();
            let mut summaries: Vec<_> = profiles
                .iter()
                .map(|profile| ProfileSummary::from_resource(profile, &now))
                .collect();
            if with_bundle_id {
                for summary in &mut summaries {
                    let bundle = client.get_profile_bundle_id(&summary.id).await?;
                    summary.bundle_identifier = bundle.attributes.identifier;
                    summary.bundle_id = Some(bundle.id);
                }
            }
            print_json(&summaries)
        }

        ProfilesCommand::Create {
            name,
            r#type,
            bundle_id,
            certificates,
            devices,
        } => {
            let profile_type: ProfileType = r#type.into();

            // Say so rather than dropping them silently: a caller who
            // passed devices to a store profile has misunderstood
            // something, and the created profile will not be what they
            // expect.
            if !devices.is_empty() && !profile_type.takes_devices() {
                eprintln!(
                    "note: {} does not take devices; ignoring the {} passed",
                    profile_type.as_api_str(),
                    devices.len()
                );
            }

            let relationships =
                ProfileCreateRelationships::new(profile_type, &bundle_id, &certificates, &devices);
            let attributes = ProfileCreateAttributes {
                name: name.clone(),
                profile_type,
            };

            if dry_run {
                print_json(&serde_json::json!({
                    "data": {
                        "type": "profiles",
                        "attributes": attributes,
                        "relationships": relationships,
                    }
                }))?;
                return Ok(());
            }

            let profile = client.create_profile(attributes, relationships).await?;
            print_json(&ProfileSummary::from_resource(&profile, &now_iso8601()))
        }

        ProfilesCommand::Download { id, output } => {
            if dry_run {
                println!(
                    "# dry run — would write profile {id} to {}",
                    output.display()
                );
                return Ok(());
            }
            let downloaded = download_profile(client, &id, &output)
                .await
                .map_err(anyhow::Error::msg)?;
            print_json(&downloaded)
        }

        ProfilesCommand::Delete { id, confirm } => {
            if confirm != id {
                anyhow::bail!(
                    "refusing to delete: pass --confirm {id} to acknowledge that signing \
                     against this profile stops working until a replacement exists"
                );
            }
            if dry_run {
                println!("# dry run — would delete profile {id}");
                return Ok(());
            }
            client.delete_profile(&id).await?;
            print_json(&serde_json::json!({ "deleted": id }))
        }
    }
}

/// Write a private key with owner-only permissions, set at creation time
/// rather than chmod'ed afterwards so the key is never briefly readable.
fn write_private_key(path: &std::path::Path, pem: &str) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(pem.as_bytes())?;
    file.sync_all()
}

fn base64_decode(input: &str) -> Result<Vec<u8>> {
    use base64::Engine;
    Ok(base64::engine::general_purpose::STANDARD.decode(input.trim())?)
}

#[cfg(test)]
mod tests {
    use super::sales_report_as_json;
    use super::validate_version_string;
    use super::validate_whats_new;
    use super::WHATS_NEW_MAX_LEN;
    use super::{diff_fields, lint_localization_fields, text_arg, Cli};
    use clap::Parser;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use smbcloud_ascapi_aso::app_store_version_localization::{
        AppStoreVersionLocalizationAttributes, AppStoreVersionLocalizationFields,
    };
    use std::io::Write;

    fn temp_file(name: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("asc-test-{}-{name}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    #[test]
    fn text_arg_strips_one_trailing_newline_and_keeps_the_rest() {
        let path = temp_file("strip", "a & b\n\nline two\n");
        let text = text_arg(None, Some(path.clone()), "--description-file").unwrap();
        assert_eq!(text.as_deref(), Some("a & b\n\nline two"));
        std::fs::write(&path, "crlf\r\n").unwrap();
        let text = text_arg(None, Some(path.clone()), "--description-file").unwrap();
        assert_eq!(text.as_deref(), Some("crlf"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn text_arg_passes_inline_through_and_names_flag_on_error() {
        assert_eq!(
            text_arg(Some("x\n".into()), None, "--f")
                .unwrap()
                .as_deref(),
            Some("x\n")
        );
        let error = text_arg(None, Some("/nonexistent/asc.txt".into()), "--keywords-file")
            .unwrap_err()
            .to_string();
        assert!(error.contains("--keywords-file") && error.contains("/nonexistent/asc.txt"));
    }

    #[test]
    fn file_and_inline_flags_conflict() {
        let result = Cli::try_parse_from([
            "asc",
            "app-store-version-localizations",
            "update",
            "id",
            "--description",
            "a",
            "--description-file",
            "b.txt",
        ]);
        assert!(result.is_err());
        let result =
            Cli::try_parse_from(["asc", "testflight", "build-localizations", "update", "id"]);
        assert!(
            result.is_err(),
            "one of the two whats-new flags is required"
        );
        let result = Cli::try_parse_from([
            "asc",
            "testflight",
            "build-localizations",
            "update",
            "id",
            "--whats-new",
            "a",
            "--whats-new-file",
            "b.txt",
        ]);
        assert!(result.is_err());
    }

    #[test]
    fn lint_names_the_flag() {
        let fields = AppStoreVersionLocalizationFields {
            promotional_text: Some("a".repeat(171)),
            ..Default::default()
        };
        let error = lint_localization_fields(&fields).unwrap_err().to_string();
        assert!(error.starts_with("--promotional-text is 171"), "{error}");
    }

    fn stored(description: Option<&str>) -> AppStoreVersionLocalizationAttributes {
        AppStoreVersionLocalizationAttributes {
            locale: "en-US".into(),
            description: description.map(Into::into),
            keywords: None,
            marketing_url: None,
            promotional_text: None,
            support_url: None,
            whats_new: None,
        }
    }

    #[test]
    fn diff_fields_matches_and_mismatches() {
        let sent = AppStoreVersionLocalizationFields {
            description: Some("abc".into()),
            ..Default::default()
        };
        assert!(diff_fields(&sent, &stored(Some("abc"))).is_empty());
        assert_eq!(
            diff_fields(&sent, &stored(Some("abd"))),
            vec!["description"]
        );
        assert_eq!(diff_fields(&sent, &stored(None)), vec!["description"]);
        // Fields that were not sent are never compared.
        assert!(diff_fields(
            &AppStoreVersionLocalizationFields::default(),
            &stored(Some("x"))
        )
        .is_empty());
    }

    fn gzip(tsv: &str) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(tsv.as_bytes()).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn sales_report_preserves_headers_and_string_values() {
        let rows = sales_report_as_json(&gzip(
            "Provider Country\tUnits\tTitle\nUS\t12\t\"An app\twith tab\"\n",
        ))
        .unwrap();

        assert_eq!(
            rows,
            vec![serde_json::json!({
                "Provider Country": "US",
                "Units": "12",
                "Title": "An app\twith tab",
            })]
        );
    }

    #[test]
    fn sales_report_accepts_rows_with_missing_or_extra_fields() {
        let rows = sales_report_as_json(&gzip("Country\tUnits\nUS\nCA\t3\textra\n")).unwrap();

        assert_eq!(
            rows,
            vec![
                serde_json::json!({ "Country": "US" }),
                serde_json::json!({
                    "Country": "CA",
                    "Units": "3",
                    "extra_column_3": "extra",
                }),
            ]
        );
    }

    #[test]
    fn sales_report_rejects_invalid_gzip() {
        let error = sales_report_as_json(b"not a gzip file").unwrap_err();
        assert!(error
            .to_string()
            .contains("reading the TSV header from Apple's sales report"));
    }

    #[test]
    fn version_string_accepts_one_to_three_numbers() {
        for version_string in ["1", "1.1", "1.1.0", "12.345.6789"] {
            assert!(
                validate_version_string(version_string).is_ok(),
                "{version_string} should be accepted"
            );
        }
    }

    #[test]
    fn version_string_rejects_non_numeric_or_too_many_parts() {
        for version_string in [
            "", "1.1.0.0", "1..0", "1.1.", ".1", "v1.1", "1.1-beta", "1,1",
        ] {
            let error = validate_version_string(version_string)
                .expect_err(&format!("{version_string} should be rejected"));
            assert!(
                error.to_string().starts_with("invalid --version-string"),
                "{error}"
            );
        }
    }

    #[test]
    fn sales_report_disambiguates_blank_and_duplicate_headers() {
        let rows = sales_report_as_json(&gzip("Country\t\tCountry\nUS\t3\tCA\n")).unwrap();

        assert_eq!(
            rows,
            vec![serde_json::json!({
                "Country": "US",
                "column_2": "3",
                "Country_2": "CA",
            })]
        );
    }

    #[test]
    fn whats_new_accepts_empty_and_up_to_the_limit() {
        // Apple accepts the field at create time as null/empty, and a
        // note exactly at the cap is the boundary that must pass.
        assert!(validate_whats_new("").is_ok());
        let at_limit = "a".repeat(WHATS_NEW_MAX_LEN);
        assert!(validate_whats_new(&at_limit).is_ok(), "at-limit must pass");
    }

    #[test]
    fn whats_new_rejects_one_char_over_the_limit() {
        let too_long = "a".repeat(WHATS_NEW_MAX_LEN + 1);
        let error = validate_whats_new(&too_long).expect_err("over-limit must be rejected");
        let message = error.to_string();
        assert!(
            message.contains("--whats-new"),
            "should name the flag: {message}"
        );
        assert!(
            message.contains(&WHATS_NEW_MAX_LEN.to_string()),
            "should quote the limit: {message}"
        );
    }

    #[test]
    fn whats_new_counts_characters_not_bytes() {
        // "あ" is 3 bytes in UTF-8 but 1 character, so 4000 of them fits
        // the character-based limit even though it would blow a byte
        // budget. Make sure the validator agrees with ASC's character
        // semantics.
        let multibyte = "あ".repeat(WHATS_NEW_MAX_LEN);
        assert!(
            validate_whats_new(&multibyte).is_ok(),
            "char count, not byte count"
        );
    }
}
