//! What a subscription needs before it can be submitted, besides its price:
//! its own localizations, its group's localizations, the App Review note and
//! the App Review screenshot.

use async_trait::async_trait;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::{
    CreateBody, CreateData, Document, OptionalDocument, Resource, ResourceId, ToOne, UpdateBody,
    UpdateData,
};
use smbcloud_ascapi_core::{Client, Result};

use crate::review_screenshot::{upload_operations, ReviewScreenshot, ReviewScreenshotAttributes};
use crate::subscription::{
    Subscription, SubscriptionAttributes, GROUP_RESOURCE_TYPE, RESOURCE_TYPE,
};

pub const LOCALIZATION_TYPE: &str = "subscriptionLocalizations";
pub const GROUP_LOCALIZATION_TYPE: &str = "subscriptionGroupLocalizations";
pub const SCREENSHOT_TYPE: &str = "subscriptionAppStoreReviewScreenshots";

/// Apple's limits, in characters.
pub const NAME_MAX_LEN: usize = 30;
pub const DESCRIPTION_MAX_LEN: usize = 45;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionLocalizationAttributes {
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

pub type SubscriptionLocalization = Resource<SubscriptionLocalizationAttributes>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupLocalizationAttributes {
    #[serde(default)]
    pub locale: Option<String>,
    /// The group's display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Shown instead of the app name on the subscription pages.
    #[serde(default)]
    pub custom_app_name: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

pub type GroupLocalization = Resource<GroupLocalizationAttributes>;

#[derive(Debug, Clone, Serialize)]
struct LocalizationCreate {
    locale: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalizationPatch {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct SubscriptionRel {
    subscription: ToOne,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupRel {
    subscription_group: ToOne,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupLocalizationCreate {
    locale: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_app_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupLocalizationPatch {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_app_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReviewNotePatch {
    review_note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenshotCreate {
    file_name: String,
    file_size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScreenshotCommit {
    uploaded: bool,
    source_file_checksum: String,
}

fn to_one(resource_type: &'static str, id: &str) -> ToOne {
    ToOne {
        data: ResourceId {
            resource_type,
            id: id.to_string(),
        },
    }
}

/// The `POST /v1/subscriptionLocalizations` body.
pub fn localization_create_body(
    subscription_id: &str,
    locale: &str,
    name: &str,
    description: Option<&str>,
) -> impl Serialize + Send + Sync {
    CreateBody {
        data: CreateData {
            resource_type: LOCALIZATION_TYPE,
            attributes: LocalizationCreate {
                locale: locale.to_string(),
                name: name.to_string(),
                description: description.map(str::to_string),
            },
            relationships: Some(SubscriptionRel {
                subscription: to_one(RESOURCE_TYPE, subscription_id),
            }),
        },
    }
}

/// The `POST /v1/subscriptionGroupLocalizations` body.
pub fn group_localization_create_body(
    group_id: &str,
    locale: &str,
    name: &str,
    custom_app_name: Option<&str>,
) -> impl Serialize + Send + Sync {
    CreateBody {
        data: CreateData {
            resource_type: GROUP_LOCALIZATION_TYPE,
            attributes: GroupLocalizationCreate {
                locale: locale.to_string(),
                name: name.to_string(),
                custom_app_name: custom_app_name.map(str::to_string),
            },
            relationships: Some(GroupRel {
                subscription_group: to_one(GROUP_RESOURCE_TYPE, group_id),
            }),
        },
    }
}

#[async_trait]
pub trait SubscriptionMetadataApi {
    /// `GET /v1/subscriptions/{id}`.
    async fn get_subscription(&self, id: &str) -> Result<Subscription>;

    /// `PATCH /v1/subscriptions/{id}` with a new App Review note.
    async fn set_subscription_review_note(&self, id: &str, note: &str) -> Result<Subscription>;

    /// `GET /v1/subscriptions/{id}/subscriptionLocalizations`.
    async fn list_subscription_localizations(
        &self,
        subscription_id: &str,
    ) -> Result<Vec<SubscriptionLocalization>>;

    /// `POST /v1/subscriptionLocalizations`.
    async fn create_subscription_localization(
        &self,
        subscription_id: &str,
        locale: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<SubscriptionLocalization>;

    /// `PATCH /v1/subscriptionLocalizations/{id}`.
    async fn update_subscription_localization(
        &self,
        id: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<SubscriptionLocalization>;

    /// `GET /v1/subscriptionGroups/{id}/subscriptionGroupLocalizations`.
    async fn list_group_localizations(&self, group_id: &str) -> Result<Vec<GroupLocalization>>;

    /// `POST /v1/subscriptionGroupLocalizations`.
    async fn create_group_localization(
        &self,
        group_id: &str,
        locale: &str,
        name: &str,
        custom_app_name: Option<&str>,
    ) -> Result<GroupLocalization>;

    /// `PATCH /v1/subscriptionGroupLocalizations/{id}`.
    async fn update_group_localization(
        &self,
        id: &str,
        name: &str,
        custom_app_name: Option<&str>,
    ) -> Result<GroupLocalization>;

    /// `GET /v1/subscriptions/{id}/appStoreReviewScreenshot`.
    async fn get_subscription_review_screenshot(
        &self,
        subscription_id: &str,
    ) -> Result<Option<ReviewScreenshot>>;

    /// `DELETE /v1/subscriptionAppStoreReviewScreenshots/{id}`.
    async fn delete_subscription_review_screenshot(&self, id: &str) -> Result<()>;

    /// Reserve, upload and commit `bytes` as the subscription's review
    /// screenshot. A subscription holds one; delete the old one first.
    async fn upload_subscription_review_screenshot(
        &self,
        subscription_id: &str,
        file_name: String,
        bytes: Vec<u8>,
    ) -> Result<ReviewScreenshot>;
}

#[async_trait]
impl SubscriptionMetadataApi for Client {
    async fn get_subscription(&self, id: &str) -> Result<Subscription> {
        let path = format!("/v1/subscriptions/{id}");
        let doc: Document<SubscriptionAttributes> =
            self.request(Method::GET, &path, &[], None::<&()>).await?;
        Ok(doc.data)
    }

    async fn set_subscription_review_note(&self, id: &str, note: &str) -> Result<Subscription> {
        let path = format!("/v1/subscriptions/{id}");
        let body = UpdateBody {
            data: UpdateData {
                resource_type: RESOURCE_TYPE,
                id: id.to_string(),
                attributes: ReviewNotePatch {
                    review_note: note.to_string(),
                },
            },
        };
        let doc: Document<SubscriptionAttributes> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(doc.data)
    }

    async fn list_subscription_localizations(
        &self,
        subscription_id: &str,
    ) -> Result<Vec<SubscriptionLocalization>> {
        let path = format!("/v1/subscriptions/{subscription_id}/subscriptionLocalizations");
        self.list_all::<SubscriptionLocalizationAttributes>(&path, &[("limit", "200")])
            .await
    }

    async fn create_subscription_localization(
        &self,
        subscription_id: &str,
        locale: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<SubscriptionLocalization> {
        let body = localization_create_body(subscription_id, locale, name, description);
        let doc: Document<SubscriptionLocalizationAttributes> = self
            .request(
                Method::POST,
                "/v1/subscriptionLocalizations",
                &[],
                Some(&body),
            )
            .await?;
        Ok(doc.data)
    }

    async fn update_subscription_localization(
        &self,
        id: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<SubscriptionLocalization> {
        let path = format!("/v1/subscriptionLocalizations/{id}");
        let body = UpdateBody {
            data: UpdateData {
                resource_type: LOCALIZATION_TYPE,
                id: id.to_string(),
                attributes: LocalizationPatch {
                    name: name.to_string(),
                    description: description.map(str::to_string),
                },
            },
        };
        let doc: Document<SubscriptionLocalizationAttributes> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(doc.data)
    }

    async fn list_group_localizations(&self, group_id: &str) -> Result<Vec<GroupLocalization>> {
        let path = format!("/v1/subscriptionGroups/{group_id}/subscriptionGroupLocalizations");
        self.list_all::<GroupLocalizationAttributes>(&path, &[("limit", "200")])
            .await
    }

    async fn create_group_localization(
        &self,
        group_id: &str,
        locale: &str,
        name: &str,
        custom_app_name: Option<&str>,
    ) -> Result<GroupLocalization> {
        let body = group_localization_create_body(group_id, locale, name, custom_app_name);
        let doc: Document<GroupLocalizationAttributes> = self
            .request(
                Method::POST,
                "/v1/subscriptionGroupLocalizations",
                &[],
                Some(&body),
            )
            .await?;
        Ok(doc.data)
    }

    async fn update_group_localization(
        &self,
        id: &str,
        name: &str,
        custom_app_name: Option<&str>,
    ) -> Result<GroupLocalization> {
        let path = format!("/v1/subscriptionGroupLocalizations/{id}");
        let body = UpdateBody {
            data: UpdateData {
                resource_type: GROUP_LOCALIZATION_TYPE,
                id: id.to_string(),
                attributes: GroupLocalizationPatch {
                    name: name.to_string(),
                    custom_app_name: custom_app_name.map(str::to_string),
                },
            },
        };
        let doc: Document<GroupLocalizationAttributes> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(doc.data)
    }

    async fn get_subscription_review_screenshot(
        &self,
        subscription_id: &str,
    ) -> Result<Option<ReviewScreenshot>> {
        let path = format!("/v1/subscriptions/{subscription_id}/appStoreReviewScreenshot");
        let doc: OptionalDocument<ReviewScreenshotAttributes> =
            self.request(Method::GET, &path, &[], None::<&()>).await?;
        Ok(doc.data)
    }

    async fn delete_subscription_review_screenshot(&self, id: &str) -> Result<()> {
        let path = format!("/v1/subscriptionAppStoreReviewScreenshots/{id}");
        self.request_no_content::<()>(Method::DELETE, &path, &[], None)
            .await
    }

    async fn upload_subscription_review_screenshot(
        &self,
        subscription_id: &str,
        file_name: String,
        bytes: Vec<u8>,
    ) -> Result<ReviewScreenshot> {
        let checksum = format!("{:x}", md5::compute(&bytes));
        let body = CreateBody {
            data: CreateData {
                resource_type: SCREENSHOT_TYPE,
                attributes: ScreenshotCreate {
                    file_name,
                    file_size: bytes.len() as u64,
                },
                relationships: Some(SubscriptionRel {
                    subscription: to_one(RESOURCE_TYPE, subscription_id),
                }),
            },
        };
        let reserved: Document<ReviewScreenshotAttributes> = self
            .request(
                Method::POST,
                "/v1/subscriptionAppStoreReviewScreenshots",
                &[],
                Some(&body),
            )
            .await?;
        let reserved = reserved.data;

        upload_operations(self, &reserved.attributes.upload_operations, &bytes).await?;

        let path = format!("/v1/subscriptionAppStoreReviewScreenshots/{}", reserved.id);
        let commit = UpdateBody {
            data: UpdateData {
                resource_type: SCREENSHOT_TYPE,
                id: reserved.id.clone(),
                attributes: ScreenshotCommit {
                    uploaded: true,
                    source_file_checksum: checksum,
                },
            },
        };
        let doc: Document<ReviewScreenshotAttributes> = self
            .request(Method::PATCH, &path, &[], Some(&commit))
            .await?;
        Ok(doc.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_localization_body_names_the_subscription() {
        let v = serde_json::to_value(localization_create_body(
            "SUB1",
            "sv",
            "Pro",
            Some("Molnsvar"),
        ))
        .unwrap();
        assert_eq!(v["data"]["type"], "subscriptionLocalizations");
        assert_eq!(v["data"]["attributes"]["locale"], "sv");
        assert_eq!(v["data"]["attributes"]["description"], "Molnsvar");
        let rel = &v["data"]["relationships"]["subscription"]["data"];
        assert_eq!(rel["type"], "subscriptions");
        assert_eq!(rel["id"], "SUB1");
    }

    #[test]
    fn a_group_localization_body_names_the_group_and_leaves_out_no_app_name() {
        let v = serde_json::to_value(group_localization_create_body("G1", "en-US", "Pro", None))
            .unwrap();
        assert_eq!(v["data"]["type"], "subscriptionGroupLocalizations");
        assert!(v["data"]["attributes"].get("customAppName").is_none());
        let rel = &v["data"]["relationships"]["subscriptionGroup"]["data"];
        assert_eq!(rel["type"], "subscriptionGroups");
        assert_eq!(rel["id"], "G1");
    }
}
