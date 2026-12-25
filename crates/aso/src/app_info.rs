//! An `AppInfo` is the platform-independent, category/age-rating side of an
//! app's metadata; its localized name/subtitle live on
//! [`crate::app_info_localization`]. App Store Connect creates and manages
//! `AppInfo` rows itself (there is no create/delete endpoint) — this module
//! reads them and sets their categories.

use async_trait::async_trait;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::{
    Document, Resource, ResourceId, ToOne, UpdateRelationshipsBody, UpdateRelationshipsData,
};
use smbcloud_ascapi_core::Client;
use smbcloud_ascapi_core::Result;

pub const RESOURCE_TYPE: &str = "appInfos";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoAttributes {
    pub app_store_state: Option<String>,
    pub app_store_age_rating: Option<String>,
    pub brazil_age_rating: Option<String>,
    pub kids_age_band: Option<String>,
}

pub type AppInfo = Resource<AppInfoAttributes>;

/// The six category slots of an `AppInfo`, by category id (`FINANCE`,
/// `GAMES_ACTION`). `None` means unset when read, and untouched when written.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoCategories {
    pub primary_category: Option<String>,
    pub primary_subcategory_one: Option<String>,
    pub primary_subcategory_two: Option<String>,
    pub secondary_category: Option<String>,
    pub secondary_subcategory_one: Option<String>,
    pub secondary_subcategory_two: Option<String>,
}

impl AppInfoCategories {
    /// Build a selection from a category and up to two subcategories for
    /// each of primary and secondary.
    pub fn new(
        primary: Option<String>,
        primary_subcategories: Vec<String>,
        secondary: Option<String>,
        secondary_subcategories: Vec<String>,
    ) -> std::result::Result<Self, String> {
        if primary_subcategories.len() > 2 || secondary_subcategories.len() > 2 {
            return Err("a category takes at most two subcategories".to_string());
        }
        let mut primary_subcategories = primary_subcategories.into_iter();
        let mut secondary_subcategories = secondary_subcategories.into_iter();
        Ok(AppInfoCategories {
            primary_category: primary,
            primary_subcategory_one: primary_subcategories.next(),
            primary_subcategory_two: primary_subcategories.next(),
            secondary_category: secondary,
            secondary_subcategory_one: secondary_subcategories.next(),
            secondary_subcategory_two: secondary_subcategories.next(),
        })
    }

    /// The slots by the relationship names the API uses.
    fn slots(&self) -> [(&'static str, &Option<String>); 6] {
        [
            ("primaryCategory", &self.primary_category),
            ("primarySubcategoryOne", &self.primary_subcategory_one),
            ("primarySubcategoryTwo", &self.primary_subcategory_two),
            ("secondaryCategory", &self.secondary_category),
            ("secondarySubcategoryOne", &self.secondary_subcategory_one),
            ("secondarySubcategoryTwo", &self.secondary_subcategory_two),
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.slots().iter().all(|(_, id)| id.is_none())
    }

    /// Names of the slots set in `self` that `stored` does not match.
    pub fn mismatched(&self, stored: &AppInfoCategories) -> Vec<&'static str> {
        self.slots()
            .into_iter()
            .zip(stored.slots())
            .filter(|((_, sent), (_, stored))| sent.is_some() && sent != stored)
            .map(|((name, _), _)| name)
            .collect()
    }

    /// The `relationships` object of the `PATCH`, set slots only.
    pub fn relationships(&self) -> std::collections::BTreeMap<&'static str, ToOne> {
        self.slots()
            .into_iter()
            .filter_map(|(name, id)| {
                let data = ResourceId {
                    resource_type: crate::app_category::RESOURCE_TYPE,
                    id: id.clone()?,
                };
                Some((name, ToOne { data }))
            })
            .collect()
    }

    fn from_relationships(relationships: Option<&serde_json::Value>) -> Self {
        let id = |name: &str| {
            relationships
                .and_then(|r| r[name]["data"]["id"].as_str())
                .map(str::to_string)
        };
        AppInfoCategories {
            primary_category: id("primaryCategory"),
            primary_subcategory_one: id("primarySubcategoryOne"),
            primary_subcategory_two: id("primarySubcategoryTwo"),
            secondary_category: id("secondaryCategory"),
            secondary_subcategory_one: id("secondarySubcategoryOne"),
            secondary_subcategory_two: id("secondarySubcategoryTwo"),
        }
    }
}

/// AppInfos: the container for localized names and subtitles.
///
/// An extension trait rather than inherent methods, because `Client`
/// lives in the core crate and Rust only allows inherent impls in the
/// crate that defines the type. Import it, or the crate's `prelude`,
/// to call these on a `Client`.
#[async_trait]
pub trait AppInfosApi {
    /// `GET /v1/apps/{app_id}/appInfos`. An app usually has one current
    /// `AppInfo` (plus, briefly, a second pending one while an edit awaits
    /// review) — this is the parent resource `AppInfoLocalization`s hang
    /// off of, and the id you need for `create_app_info_localization`.
    async fn list_app_infos(&self, app_id: &str) -> Result<Vec<AppInfo>>;

    async fn get_app_info(&self, id: &str) -> Result<AppInfo>;

    /// `GET /v1/appInfos/{id}` with the category relationships included.
    async fn get_app_info_categories(&self, id: &str) -> Result<AppInfoCategories>;

    /// `PATCH /v1/appInfos/{id}`, category relationships only.
    async fn set_app_info_categories(
        &self,
        id: &str,
        categories: &AppInfoCategories,
    ) -> Result<AppInfo>;
}

#[async_trait]
impl AppInfosApi for Client {
    async fn list_app_infos(&self, app_id: &str) -> Result<Vec<AppInfo>> {
        let path = format!("/v1/apps/{app_id}/appInfos");
        self.list_all::<AppInfoAttributes>(&path, &[]).await
    }

    async fn get_app_info(&self, id: &str) -> Result<AppInfo> {
        let path = format!("/v1/appInfos/{id}");
        let doc: Document<AppInfoAttributes> =
            self.request(Method::GET, &path, &[], None::<&()>).await?;
        Ok(doc.data)
    }

    async fn get_app_info_categories(&self, id: &str) -> Result<AppInfoCategories> {
        let path = format!("/v1/appInfos/{id}");
        let include = "primaryCategory,primarySubcategoryOne,primarySubcategoryTwo,\
                       secondaryCategory,secondarySubcategoryOne,secondarySubcategoryTwo";
        let doc: Document<AppInfoAttributes> = self
            .request(Method::GET, &path, &[("include", include)], None::<&()>)
            .await?;
        Ok(AppInfoCategories::from_relationships(
            doc.data.relationships.as_ref(),
        ))
    }

    async fn set_app_info_categories(
        &self,
        id: &str,
        categories: &AppInfoCategories,
    ) -> Result<AppInfo> {
        let path = format!("/v1/appInfos/{id}");
        let body = UpdateRelationshipsBody {
            data: UpdateRelationshipsData {
                resource_type: RESOURCE_TYPE,
                id: id.to_string(),
                relationships: categories.relationships(),
            },
        };
        let doc: Document<AppInfoAttributes> =
            self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(doc.data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_given_slots_are_sent() {
        let categories = AppInfoCategories::new(
            Some("GAMES".into()),
            vec!["GAMES_ACTION".into()],
            None,
            vec![],
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(categories.relationships()).unwrap(),
            serde_json::json!({
                "primaryCategory": { "data": { "type": "appCategories", "id": "GAMES" } },
                "primarySubcategoryOne": {
                    "data": { "type": "appCategories", "id": "GAMES_ACTION" }
                }
            })
        );
    }

    #[test]
    fn a_third_subcategory_is_refused() {
        let three = vec!["A".into(), "B".into(), "C".into()];
        assert!(AppInfoCategories::new(None, three, None, vec![]).is_err());
    }

    #[test]
    fn a_read_back_names_the_slot_that_differs() {
        let stored = AppInfoCategories::from_relationships(Some(&serde_json::json!({
            "primaryCategory": { "data": { "type": "appCategories", "id": "UTILITIES" } },
            "secondaryCategory": { "data": null }
        })));
        let sent = AppInfoCategories {
            primary_category: Some("FINANCE".into()),
            ..Default::default()
        };
        assert_eq!(sent.mismatched(&stored), ["primaryCategory"]);
        assert!(stored.secondary_category.is_none());
    }
}
