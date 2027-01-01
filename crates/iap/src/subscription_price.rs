//! What a subscription costs.
//!
//! Unlike a one-time product, Apple does not derive a subscription's other
//! storefront prices by itself. The caller picks a price point in a base
//! territory, asks Apple for that point's equalizations, and sets one price
//! per territory. All of them go in one `PATCH /v1/subscriptions/{id}` with
//! the prices inline, so a failure changes nothing.

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use smbcloud_ascapi_core::jsonapi::{path_and_query, Links, Resource};
use smbcloud_ascapi_core::{Client, Result};

use crate::price::{pick_price_point, PricePoint, PricePointAttributes};
use crate::subscription::RESOURCE_TYPE;

pub const PRICE_TYPE: &str = "subscriptionPrices";
pub const PRICE_POINT_TYPE: &str = "subscriptionPricePoints";

/// The price point to charge in one territory.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerritoryPoint {
    pub territory: String,
    pub price_point_id: String,
    pub customer_price: Option<String>,
    pub proceeds: Option<String>,
}

fn territory_of(relationships: Option<&serde_json::Value>) -> Option<String> {
    relationships?["territory"]["data"]["id"]
        .as_str()
        .map(str::to_string)
}

fn territory_point(point: &PricePoint, territory: String) -> TerritoryPoint {
    TerritoryPoint {
        territory,
        price_point_id: point.id.clone(),
        customer_price: point.attributes.customer_price.clone(),
        proceeds: point.attributes.proceeds.clone(),
    }
}

/// The `PATCH /v1/subscriptions/{id}` body that sets `points` as the starting
/// prices.
pub fn prices_body(subscription_id: &str, points: &[TerritoryPoint]) -> serde_json::Value {
    let local_id = |p: &TerritoryPoint| format!("${{price-{}}}", p.territory);
    let data: Vec<_> = points
        .iter()
        .map(|p| serde_json::json!({ "type": PRICE_TYPE, "id": local_id(p) }))
        .collect();
    let included: Vec<_> = points
        .iter()
        .map(|p| {
            serde_json::json!({
                "type": PRICE_TYPE,
                "id": local_id(p),
                "attributes": { "startDate": null },
                "relationships": {
                    "subscription": { "data": { "type": RESOURCE_TYPE, "id": subscription_id } },
                    "territory": { "data": { "type": "territories", "id": p.territory } },
                    "subscriptionPricePoint": {
                        "data": { "type": PRICE_POINT_TYPE, "id": p.price_point_id }
                    }
                }
            })
        })
        .collect();
    serde_json::json!({
        "data": {
            "type": RESOURCE_TYPE,
            "id": subscription_id,
            "relationships": { "prices": { "data": data } }
        },
        "included": included
    })
}

#[derive(Debug, Deserialize)]
struct PricesDocument {
    data: Vec<PriceRow>,
    #[serde(default)]
    included: Vec<serde_json::Value>,
    #[serde(default)]
    links: Option<Links>,
}

#[derive(Debug, Deserialize)]
struct PriceRow {
    #[serde(default)]
    relationships: Option<serde_json::Value>,
}

fn join(doc: &PricesDocument) -> Vec<TerritoryPoint> {
    let points: HashMap<&str, PricePointAttributes> = doc
        .included
        .iter()
        .filter(|r| r["type"] == PRICE_POINT_TYPE)
        .filter_map(|r| {
            let id = r["id"].as_str()?;
            let attrs = serde_json::from_value(r["attributes"].clone()).ok()?;
            Some((id, attrs))
        })
        .collect();
    doc.data
        .iter()
        .filter_map(|row| {
            let relationships = row.relationships.as_ref()?;
            let id = relationships["subscriptionPricePoint"]["data"]["id"].as_str()?;
            let point = points.get(id);
            Some(TerritoryPoint {
                territory: territory_of(Some(relationships))?,
                price_point_id: id.to_string(),
                customer_price: point.and_then(|p| p.customer_price.clone()),
                proceeds: point.and_then(|p| p.proceeds.clone()),
            })
        })
        .collect()
}

#[async_trait]
pub trait SubscriptionPricesApi {
    /// `GET /v1/subscriptions/{id}/pricePoints?filter[territory]=…`.
    async fn list_subscription_price_points(
        &self,
        subscription_id: &str,
        territory: &str,
    ) -> Result<Vec<PricePoint>>;

    /// The base territory's point charging exactly `customer_price`, followed
    /// by Apple's equalized point in every other territory. `None` when that
    /// amount is not one of Apple's points in `territory`.
    async fn equalized_subscription_points(
        &self,
        subscription_id: &str,
        territory: &str,
        customer_price: &str,
    ) -> Result<Option<Vec<TerritoryPoint>>>;

    /// Set every territory's starting price in one request.
    async fn set_subscription_prices(
        &self,
        subscription_id: &str,
        points: &[TerritoryPoint],
    ) -> Result<()>;

    /// `GET /v1/subscriptions/{id}/prices`, with the point and territory
    /// joined in.
    async fn list_subscription_prices(&self, subscription_id: &str) -> Result<Vec<TerritoryPoint>>;
}

#[async_trait]
impl SubscriptionPricesApi for Client {
    async fn list_subscription_price_points(
        &self,
        subscription_id: &str,
        territory: &str,
    ) -> Result<Vec<PricePoint>> {
        let path = format!("/v1/subscriptions/{subscription_id}/pricePoints");
        self.list_all::<PricePointAttributes>(
            &path,
            &[("filter[territory]", territory), ("limit", "200")],
        )
        .await
    }

    async fn equalized_subscription_points(
        &self,
        subscription_id: &str,
        territory: &str,
        customer_price: &str,
    ) -> Result<Option<Vec<TerritoryPoint>>> {
        let points = self
            .list_subscription_price_points(subscription_id, territory)
            .await?;
        let Some(base) = pick_price_point(&points, customer_price) else {
            return Ok(None);
        };
        let path = format!("/v1/subscriptionPricePoints/{}/equalizations", base.id);
        let others: Vec<Resource<PricePointAttributes>> = self
            .list_all::<PricePointAttributes>(&path, &[("include", "territory"), ("limit", "200")])
            .await?;
        let mut all = vec![territory_point(base, territory.to_string())];
        all.extend(others.iter().filter_map(|point| {
            let other = territory_of(point.relationships.as_ref())?;
            (other != territory).then(|| territory_point(point, other))
        }));
        Ok(Some(all))
    }

    async fn set_subscription_prices(
        &self,
        subscription_id: &str,
        points: &[TerritoryPoint],
    ) -> Result<()> {
        let path = format!("/v1/subscriptions/{subscription_id}");
        let body = prices_body(subscription_id, points);
        let _: serde_json::Value = self.request(Method::PATCH, &path, &[], Some(&body)).await?;
        Ok(())
    }

    async fn list_subscription_prices(&self, subscription_id: &str) -> Result<Vec<TerritoryPoint>> {
        let query = [
            ("include", "subscriptionPricePoint,territory"),
            ("limit", "200"),
        ];
        let mut path = format!("/v1/subscriptions/{subscription_id}/prices");
        let mut page_query: &[(&str, &str)] = &query;
        let mut prices = Vec::new();
        loop {
            let doc: PricesDocument = self
                .request(Method::GET, &path, page_query, None::<&()>)
                .await?;
            prices.extend(join(&doc));
            let Some(next) = doc
                .links
                .and_then(|l| l.next)
                .and_then(|n| path_and_query(&n))
            else {
                break;
            };
            path = next;
            page_query = &[];
        }
        Ok(prices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(territory: &str, id: &str) -> TerritoryPoint {
        TerritoryPoint {
            territory: territory.into(),
            price_point_id: id.into(),
            customer_price: None,
            proceeds: None,
        }
    }

    #[test]
    fn every_price_is_inline_and_referenced() {
        let v = prices_body("SUB1", &[point("USA", "A"), point("SWE", "B")]);
        assert_eq!(v["data"]["id"], "SUB1");
        let data = v["data"]["relationships"]["prices"]["data"]
            .as_array()
            .unwrap();
        let included = v["included"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(included.len(), 2);
        for (reference, price) in data.iter().zip(included) {
            assert_eq!(reference["id"], price["id"]);
            assert_eq!(price["type"], "subscriptionPrices");
        }
        assert_eq!(included[1]["id"], "${price-SWE}");
        assert_eq!(
            included[1]["relationships"]["subscriptionPricePoint"]["data"]["id"],
            "B"
        );
        assert!(included[0]["attributes"]["startDate"].is_null());
    }

    #[test]
    fn listed_prices_join_their_point_and_territory() {
        let doc: PricesDocument = serde_json::from_value(serde_json::json!({
            "data": [{ "type": "subscriptionPrices", "id": "P1", "relationships": {
                "subscriptionPricePoint": { "data": { "type": PRICE_POINT_TYPE, "id": "A" } },
                "territory": { "data": { "type": "territories", "id": "USA" } } } }],
            "included": [{ "type": PRICE_POINT_TYPE, "id": "A",
                "attributes": { "customerPrice": "4.99", "proceeds": "4.24" } }]
        }))
        .unwrap();
        let prices = join(&doc);
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].territory, "USA");
        assert_eq!(prices[0].customer_price.as_deref(), Some("4.99"));
    }
}
