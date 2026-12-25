//! Tool parameter types.
//!
//! Every field carries a doc comment, because rustdoc comments become the
//! JSON Schema `description` a model reads when deciding how to call a
//! tool, and a parameter without one is a guess waiting to happen. The
//! contract test in [`crate::server`] fails the build if any is missing.

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct AppListRequest {
    /// Only return the app with this bundle identifier, e.g.
    /// xyz.smbcloud.mailx. Omit to list every app on the account.
    #[serde(default)]
    pub bundle_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppIdRequest {
    /// App Store Connect app id, the numeric string from the app's URL in
    /// App Store Connect. Not the bundle identifier; use app_list to
    /// translate one into the other.
    pub app_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppUpdateRequest {
    /// App Store Connect app id.
    pub app_id: String,
    /// BCP-47 locale to make the app's primary language, e.g. en-US.
    #[serde(default)]
    pub primary_locale: Option<String>,
    /// Content rights declaration, e.g. DOES_NOT_USE_THIRD_PARTY_CONTENT
    /// or USES_THIRD_PARTY_CONTENT.
    #[serde(default)]
    pub content_rights_declaration: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct BundleIdListRequest {
    /// Only return the bundle ID matching this identifier exactly. Omit to
    /// list every registered identifier.
    #[serde(default)]
    pub identifier: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct BundleIdCreateRequest {
    /// The reverse-DNS identifier to register, e.g. xyz.smbcloud.mailx.
    pub identifier: String,
    /// Human-readable name shown in the developer portal.
    pub name: String,
    /// Platform namespace: ios, mac_os, or universal. visionOS apps
    /// register as ios, because visionOS shares the iOS namespace.
    pub platform: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppStoreVersionListRequest {
    /// App Store Connect app id whose versions to list.
    pub app_id: String,
    /// Only return versions for this platform: ios, mac_os, tv_os, or
    /// vision_os. Omit to list every platform's versions.
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct BuildListRequest {
    /// App Store Connect app id whose builds to list.
    pub app_id: String,
    /// Only return builds with this build number (CFBundleVersion), e.g.
    /// 42. Not the marketing version; use pre_release_version for that.
    #[serde(default)]
    pub version: Option<String>,
    /// Only return builds under this marketing version
    /// (CFBundleShortVersionString), e.g. 1.1.0.
    #[serde(default)]
    pub pre_release_version: Option<String>,
    /// Only return builds in this processing state: PROCESSING, FAILED,
    /// INVALID, or VALID.
    #[serde(default)]
    pub processing_state: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct IdRequest {
    /// App Store Connect resource id.
    pub id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppStoreVersionCreateRequest {
    /// App Store Connect app id to add the version to.
    pub app_id: String,
    /// Platform for this version: ios, mac_os, tv_os, or vision_os. Adding
    /// a platform to an existing app means creating a version for it here.
    pub platform: String,
    /// Marketing version string, e.g. 1.2.0.
    pub version_string: String,
    /// Copyright line, e.g. "2026 PT Sigit Mitra Bangun". Optional.
    #[serde(default)]
    pub copyright: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct SetBuildRequest {
    /// App Store Version id to attach the build to.
    pub version_id: String,
    /// Build id to attach. Use build_list to find one for the app.
    pub build_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppInfoLocalizationListRequest {
    /// AppInfo id whose localizations to list. Use app_info_list to find
    /// the AppInfo for an app.
    pub app_info_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppInfoLocalizationCreateRequest {
    /// AppInfo id to add the localization to.
    pub app_info_id: String,
    /// BCP-47 locale, e.g. sv-SE or id-ID.
    pub locale: String,
    /// Localized app name shown on the product page.
    pub name: String,
    /// Localized subtitle, up to 30 characters.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Localized privacy policy URL.
    #[serde(default)]
    pub privacy_policy_url: Option<String>,
    /// Localized privacy choices URL, where people manage collected data.
    #[serde(default)]
    pub privacy_choices_url: Option<String>,
    /// Localized privacy policy text, shown on Apple TV.
    #[serde(default)]
    pub privacy_policy_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppInfoLocalizationUpdateRequest {
    /// AppInfoLocalization id to update.
    pub id: String,
    /// New localized app name. Omit to leave unchanged.
    #[serde(default)]
    pub name: Option<String>,
    /// New localized subtitle. Omit to leave unchanged.
    #[serde(default)]
    pub subtitle: Option<String>,
    /// New privacy policy URL. Omit to leave unchanged.
    #[serde(default)]
    pub privacy_policy_url: Option<String>,
    /// New privacy choices URL, where people manage collected data. Omit to leave unchanged.
    #[serde(default)]
    pub privacy_choices_url: Option<String>,
    /// New privacy policy text, shown on Apple TV. Omit to leave unchanged.
    #[serde(default)]
    pub privacy_policy_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct VersionLocalizationListRequest {
    /// App Store Version id whose localizations to list.
    pub version_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct VersionLocalizationCreateRequest {
    /// App Store Version id to add the localization to.
    pub version_id: String,
    /// BCP-47 locale, e.g. sv-SE or id-ID.
    pub locale: String,
    /// Long description shown on the product page, up to 4000 characters.
    #[serde(default)]
    pub description: Option<String>,
    /// Comma-separated keyword field, up to 100 characters. Apple indexes
    /// it for search and never shows it.
    #[serde(default)]
    pub keywords: Option<String>,
    /// Marketing URL.
    #[serde(default)]
    pub marketing_url: Option<String>,
    /// Promotional text, up to 170 characters. Editable without a new
    /// build, unlike the description.
    #[serde(default)]
    pub promotional_text: Option<String>,
    /// Support URL.
    #[serde(default)]
    pub support_url: Option<String>,
    /// Release notes for this version.
    #[serde(default)]
    pub whats_new: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct VersionLocalizationUpdateRequest {
    /// AppStoreVersionLocalization id to update.
    pub id: String,
    /// New description. Omit to leave unchanged.
    #[serde(default)]
    pub description: Option<String>,
    /// New keyword field. Omit to leave unchanged.
    #[serde(default)]
    pub keywords: Option<String>,
    /// New marketing URL. Omit to leave unchanged.
    #[serde(default)]
    pub marketing_url: Option<String>,
    /// New promotional text. Omit to leave unchanged.
    #[serde(default)]
    pub promotional_text: Option<String>,
    /// New support URL. Omit to leave unchanged.
    #[serde(default)]
    pub support_url: Option<String>,
    /// New release notes. Omit to leave unchanged.
    #[serde(default)]
    pub whats_new: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScreenshotSetListRequest {
    /// AppStoreVersionLocalization id whose screenshot sets to list.
    pub localization_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScreenshotSetCreateRequest {
    /// AppStoreVersionLocalization id to create the set under.
    pub localization_id: String,
    /// Device class for this set, e.g. APP_IPHONE_67, APP_IPAD_PRO_129,
    /// APP_APPLE_VISION_PRO, or APP_DESKTOP.
    pub display_type: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScreenshotListRequest {
    /// AppScreenshotSet id whose screenshots to list.
    pub screenshot_set_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScreenshotUploadRequest {
    /// AppScreenshotSet id to upload into.
    pub screenshot_set_id: String,
    /// Path to the image file on this machine. Read from disk by the
    /// server, so it must be a path this process can open.
    pub file_path: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct CertificateListRequest {
    /// Only list certificates of this type. One of development,
    /// distribution, mac_app_distribution, mac_installer_distribution,
    /// developer_id_application. Omit to list every type.
    #[serde(default)]
    pub certificate_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct CertificateCreateRequest {
    /// The kind of certificate to issue. One of development,
    /// distribution, mac_app_distribution, mac_installer_distribution,
    /// developer_id_application.
    pub certificate_type: String,
    /// Directory to write the private key and issued certificate into. It
    /// is created if missing; the key is written with owner-only
    /// permissions.
    pub out_dir: String,
    /// Subject common name for the signing request. Apple replaces the
    /// subject on the certificate it issues, so this only labels the
    /// request itself. Defaults to smbcloud-ascapi.
    #[serde(default)]
    pub common_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct BetaGroupListRequest {
    /// App Store Connect app id whose beta groups to list.
    pub app_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct BetaAppReviewDetailGetRequest {
    /// App Store Connect app id whose beta app review contact detail to
    /// retrieve.
    pub app_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AdmobAppsListRequest {
    /// AdMob account, `pub-…`. Defaults to the only account the user has.
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AdmobAdunitsListRequest {
    /// AdMob account, `pub-…`. Defaults to the only account the user has.
    #[serde(default)]
    pub account: Option<String>,
    /// Only units of this app ID, `ca-app-pub-…~…`.
    #[serde(default)]
    pub app: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PlayPackageRequest {
    /// Android application id, e.g. xyz.smbcloud.SiGit.
    pub package_name: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PlayImagesListRequest {
    /// Android application id, e.g. xyz.smbcloud.SiGit.
    pub package_name: String,
    /// Listing locale, e.g. en-US or id.
    pub locale: String,
    /// Image bucket: phone-screenshots, seven-inch-screenshots,
    /// ten-inch-screenshots, feature-graphic or icon.
    pub image_type: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PlayTrackGetRequest {
    /// Android application id, e.g. xyz.smbcloud.SiGit.
    pub package_name: String,
    /// Track name: internal, alpha, beta or production.
    pub track: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppGalleryAppInfoRequest {
    /// AppGallery app id (digits) or Android package name.
    pub app: String,
    /// Language code such as en-US; every language when omitted.
    #[serde(default)]
    pub lang: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppGalleryPackageListRequest {
    /// AppGallery app id (digits) or Android package name.
    pub app: String,
    /// First record, from 1.
    #[serde(default)]
    pub from: Option<u32>,
    /// Number of packages, up to 100 (default 10).
    #[serde(default)]
    pub max: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppGalleryPackageStatusRequest {
    /// AppGallery app id (digits) or Android package name.
    pub app: String,
    /// Package ids (pkgVersion) from appgallery_package_list.
    pub pkg_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct MsStoreProductRequest {
    /// Microsoft Store product id, e.g. 9P69PH1K7NXX. Defaults to
    /// MSSTORE_PRODUCT_ID.
    #[serde(default)]
    pub product_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct MsStoreListingGetRequest {
    /// Microsoft Store product id. Defaults to MSSTORE_PRODUCT_ID.
    #[serde(default)]
    pub product_id: Option<String>,
    /// Listing locale, e.g. en-us.
    pub locale: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AmazonAppRequest {
    /// Amazon Appstore app id, e.g. `amzn1.devportal.mobileapp.<hex>`.
    pub app_id: String,
}

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
pub struct AppCategoryListRequest {
    /// Only categories offered on this platform: ios, mac_os, tv_os or
    /// vision_os. Omit for all of them.
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppInfoCategoriesRequest {
    /// AppInfo id whose categories to read. Use app_info_list to find it.
    pub app_info_id: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AppInfoCategoriesSetRequest {
    /// AppInfo id to set categories on.
    pub app_info_id: String,
    /// Primary category id, e.g. FINANCE. Omit to leave unchanged.
    #[serde(default)]
    pub primary_category: Option<String>,
    /// Up to two subcategory ids of the primary category.
    #[serde(default)]
    pub primary_subcategories: Vec<String>,
    /// Secondary category id. Omit to leave unchanged.
    #[serde(default)]
    pub secondary_category: Option<String>,
    /// Up to two subcategory ids of the secondary category.
    #[serde(default)]
    pub secondary_subcategories: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct AgeRatingGetRequest {
    /// AppInfo id whose age rating answers to read. Use app_info_list to find it.
    pub app_info_id: String,
}
