//! `GET /v1/appCategories` — the categories an app can be listed under.
//! Setting them is done on the app's `AppInfo`, see [`crate::app_info`].

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::Resource;
use smbcloud_ascapi_core::Client;
use smbcloud_ascapi_core::Result;

use crate::app_store_version::Platform;

pub const RESOURCE_TYPE: &str = "appCategories";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCategoryAttributes {
    #[serde(default)]
    pub platforms: Vec<String>,
}

/// A top-level category and the subcategories it offers. The id is what
/// Apple calls the category, e.g. `FINANCE` or `GAMES`.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppCategory {
    pub id: String,
    pub platforms: Vec<String>,
    pub subcategories: Vec<String>,
}

impl From<Resource<AppCategoryAttributes>> for AppCategory {
    fn from(resource: Resource<AppCategoryAttributes>) -> Self {
        let subcategories = resource
            .relationships
            .as_ref()
            .and_then(|r| r["subcategories"]["data"].as_array())
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        AppCategory {
            id: resource.id,
            platforms: resource.attributes.platforms,
            subcategories,
        }
    }
}

#[async_trait]
pub trait AppCategoriesApi {
    /// Top-level categories with their subcategories, optionally only those
    /// offered on `platform`.
    async fn list_app_categories(&self, platform: Option<Platform>) -> Result<Vec<AppCategory>>;
}

#[async_trait]
impl AppCategoriesApi for Client {
    async fn list_app_categories(&self, platform: Option<Platform>) -> Result<Vec<AppCategory>> {
        let platform = platform.map(platform_filter);
        let mut query = vec![
            ("exists[parent]", "false"),
            ("include", "subcategories"),
            ("limit[subcategories]", "50"),
        ];
        if let Some(platform) = platform.as_deref() {
            query.push(("filter[platforms]", platform));
        }
        let rows = self
            .list_all::<AppCategoryAttributes>("/v1/appCategories", &query)
            .await?;
        Ok(rows.into_iter().map(AppCategory::from).collect())
    }
}

/// The API's spelling of a platform, e.g. `MAC_OS`.
fn platform_filter(platform: Platform) -> String {
    serde_json::to_value(platform)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use smbcloud_ascapi_core::jsonapi::ListDocument;

    #[test]
    fn a_category_keeps_the_ids_of_its_subcategories() {
        let doc: ListDocument<AppCategoryAttributes> = serde_json::from_value(serde_json::json!({
            "data": [{
                "id": "GAMES", "type": "appCategories",
                "attributes": { "platforms": ["IOS", "MAC_OS"] },
                "relationships": { "subcategories": { "data": [
                    { "type": "appCategories", "id": "GAMES_ACTION" }
                ] } }
            }, {
                "id": "FINANCE", "type": "appCategories",
                "attributes": { "platforms": ["IOS"] }
            }]
        }))
        .unwrap();
        let categories: Vec<AppCategory> = doc.data.into_iter().map(AppCategory::from).collect();
        assert_eq!(categories[0].subcategories, ["GAMES_ACTION"]);
        assert!(categories[1].subcategories.is_empty());
    }

    #[test]
    fn a_platform_is_filtered_with_apples_spelling() {
        assert_eq!(platform_filter(Platform::MacOs), "MAC_OS");
        assert_eq!(platform_filter(Platform::VisionOs), "VISION_OS");
    }
}
