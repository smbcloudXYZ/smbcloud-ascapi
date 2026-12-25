use async_trait::async_trait;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::{
    CreateBody, CreateData, Document, Resource, ResourceId, ToOne, UpdateBody, UpdateData,
};
use smbcloud_ascapi_core::Client;
use smbcloud_ascapi_core::Result;

pub const RESOURCE_TYPE: &str = "appInfoLocalizations";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoLocalizationAttributes {
    pub locale: String,
    pub name: Option<String>,
    pub subtitle: Option<String>,
    pub privacy_policy_url: Option<String>,
    pub privacy_choices_url: Option<String>,
    pub privacy_policy_text: Option<String>,
}

pub type AppInfoLocalization = Resource<AppInfoLocalizationAttributes>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoLocalizationCreateAttributes {
    pub locale: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_policy_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_choices_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_policy_text: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoLocalizationUpdateAttributes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_policy_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_choices_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub privacy_policy_text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoLocalizationRelationships {
    pub app_info: ToOne,
}

/// Per-locale app name, subtitle, and privacy policy URL.
///
/// An extension trait rather than inherent methods, because `Client`
/// lives in the core crate and Rust only allows inherent impls in the
/// crate that defines the type. Import it, or the crate's `prelude`,
/// to call these on a `Client`.
#[async_trait]
pub trait AppInfoLocalizationsApi {
    async fn list_app_info_localizations(
        &self,
        app_info_id: &str,
    ) -> Result<Vec<AppInfoLocalization>>;

    /// `GET /v1/appInfoLocalizations/{id}`.
    async fn get_app_info_localization(&self, id: &str) -> Result<AppInfoLocalization>;

    /// `POST /v1/appInfoLocalizations` — adds a locale's name/subtitle to an
    /// `AppInfo`.
    async fn create_app_info_localization(
        &self,
        app_info_id: &str,
        attributes: AppInfoLocalizationCreateAttributes,
    ) -> Result<AppInfoLocalization>;

    async fn update_app_info_localization(
        &self,
        id: &str,
        attributes: AppInfoLocalizationUpdateAttributes,
    ) -> Result<AppInfoLocalization>;

    async fn delete_app_info_localization(&self, id: &str) -> Result<()>;
}

#[async_trait]
impl AppInfoLocalizationsApi for Client {
    async fn list_app_info_localizations(
        &self,
        app_info_id: &str,
    ) -> Result<Vec<AppInfoLocalization>> {
        let path = format!("/v1/appInfos/{app_info_id}/appInfoLocalizations");
        self.list_all::<AppInfoLocalizationAttributes>(&path, &[])
            .await
    }

    async fn get_app_info_localization(&self, id: &str) -> Result<AppInfoLocalization> {
        let path = format!("/v1/appInfoLocalizations/{id}");
        let doc: Document<AppInfoLocalizationAttributes> =
            self.request(Method::GET, &path, &[], None::<&()>).await?;
        Ok(doc.data)
    }

    async fn create_app_info_localization(
        &self,
        app_info_id: &str,
        attributes: AppInfoLocalizationCreateAttributes,
    ) -> Result<AppInfoLocalization> {
        let body = CreateBody {
            data: CreateData {
                resource_type: RESOURCE_TYPE,
                attributes,
                relationships: Some(AppInfoLocalizationRelationships {
                    app_info: ToOne {
                        data: ResourceId {
                            resource_type: crate::app_info::RESOURCE_TYPE,
                            id: app_info_id.to_string(),
                        },
                    },
                }),
            },
        };
        let doc: Document<AppInfoLocalizationAttributes> = self
            .request(Method::POST, "/v1/appInfoLocalizations", &[], Some(&body))
            .await?;
        Ok(doc.data)
    }

    async fn update_app_info_localization(
        &self,
        id: &str,
        attributes: AppInfoLocalizationUpdateAttributes,
    ) -> Result<AppInfoLocalization> {
        let path = format!("/v1/appInfoLocalizations/{id}");
        let body = UpdateBody {
            data: UpdateData {
                resource_type: RESOURCE_TYPE,
                id: id.to_string(),
                attributes,
            },
        };
        let doc: Document<AppInfoLocalizationAttributes> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(doc.data)
    }

    async fn delete_app_info_localization(&self, id: &str) -> Result<()> {
        let path = format!("/v1/appInfoLocalizations/{id}");
        self.request_no_content::<()>(Method::DELETE, &path, &[], None)
            .await
    }
}

/// Names of the fields in `sent` that `stored` does not hold exactly.
pub fn mismatched_fields(
    sent: &AppInfoLocalizationUpdateAttributes,
    stored: &AppInfoLocalizationAttributes,
) -> Vec<&'static str> {
    [
        ("name", &sent.name, &stored.name),
        ("subtitle", &sent.subtitle, &stored.subtitle),
        (
            "privacyPolicyUrl",
            &sent.privacy_policy_url,
            &stored.privacy_policy_url,
        ),
        (
            "privacyChoicesUrl",
            &sent.privacy_choices_url,
            &stored.privacy_choices_url,
        ),
        (
            "privacyPolicyText",
            &sent.privacy_policy_text,
            &stored.privacy_policy_text,
        ),
    ]
    .into_iter()
    .filter(|(_, sent, stored)| sent.is_some() && sent != stored)
    .map(|(name, _, _)| name)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_fields_use_apples_names_and_unset_ones_are_left_out() {
        let update = AppInfoLocalizationUpdateAttributes {
            privacy_policy_url: Some("https://example.com/privacy".into()),
            privacy_choices_url: Some("https://example.com/choices".into()),
            privacy_policy_text: Some("We collect nothing.".into()),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(&update).unwrap(),
            serde_json::json!({
                "privacyPolicyUrl": "https://example.com/privacy",
                "privacyChoicesUrl": "https://example.com/choices",
                "privacyPolicyText": "We collect nothing."
            })
        );
    }

    #[test]
    fn a_read_back_names_only_the_sent_fields_that_differ() {
        let sent = AppInfoLocalizationUpdateAttributes {
            name: Some("App".into()),
            privacy_policy_url: Some("https://example.com/privacy".into()),
            ..Default::default()
        };
        let stored: AppInfoLocalizationAttributes = serde_json::from_value(serde_json::json!({
            "locale": "en-US", "name": "App", "subtitle": "Kept",
            "privacyPolicyUrl": null
        }))
        .unwrap();
        assert_eq!(mismatched_fields(&sent, &stored), ["privacyPolicyUrl"]);
    }
}
