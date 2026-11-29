//! Google Play Developer API client for subscriptions bought in the Android
//! app (Trusted Web Activity with Play Billing).
//!
//! Configuration (all optional; without them Play purchases are refused):
//!   GOOGLE_PLAY_SERVICE_ACCOUNT_FILE  path to the service-account JSON key
//!                                     (or GOOGLE_PLAY_SERVICE_ACCOUNT_JSON
//!                                     with the JSON itself)
//!   GOOGLE_PLAY_PACKAGE_NAME          default com.sowling.app
//!   GOOGLE_PLAY_RTDN_TOKEN            secret in the Pub/Sub push URL
//!
//! The service account signs a JWT (RS256), exchanges it for an OAuth access
//! token (cached until shortly before it expires) and calls
//! purchases.subscriptionsv2.get / purchases.subscriptions.acknowledge.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use shared::SubscriptionPlan;
use std::sync::Arc;
use tokio::sync::Mutex;

const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
const API: &str = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications";

/// Play subscription product IDs (Play Console → Monetise → Subscriptions).
pub const PRODUCTS: &[(&str, SubscriptionPlan)] = &[
    ("sowling_basic", SubscriptionPlan::Basic),
    ("sowling_pro", SubscriptionPlan::Pro),
    ("sowling_nursery", SubscriptionPlan::Nursery),
];

pub fn plan_for_product(product_id: &str) -> Option<SubscriptionPlan> {
    PRODUCTS.iter().find(|(id, _)| *id == product_id).map(|(_, p)| *p)
}

#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".into()
}

pub struct GooglePlay {
    account: ServiceAccount,
    key: jsonwebtoken::EncodingKey,
    pub package_name: String,
    pub rtdn_token: Option<String>,
    api_base: String,
    http: reqwest::Client,
    token: Mutex<Option<(String, DateTime<Utc>)>>,
}

/// What the Play API says about one purchase token.
#[derive(Debug, Clone)]
pub struct SubscriptionInfo {
    pub product_id: String,
    pub state: String,
    pub expiry_time: Option<DateTime<Utc>>,
    pub auto_renewing: bool,
    pub acknowledged: bool,
    pub linked_purchase_token: Option<String>,
    pub latest_order_id: Option<String>,
    pub test_purchase: bool,
}

impl SubscriptionInfo {
    /// Whether the buyer gets the plan right now. A cancelled subscription
    /// keeps running until the end of the paid period.
    pub fn entitled(&self, now: DateTime<Utc>) -> bool {
        entitled(&self.state, self.expiry_time, now)
    }
}

pub fn entitled(state: &str, expiry: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    let running = matches!(
        state,
        "SUBSCRIPTION_STATE_ACTIVE" | "SUBSCRIPTION_STATE_IN_GRACE_PERIOD" | "SUBSCRIPTION_STATE_CANCELED"
    );
    running && expiry.map(|e| e > now).unwrap_or(false)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct V2 {
    #[serde(default)]
    line_items: Vec<LineItem>,
    #[serde(default)]
    subscription_state: String,
    #[serde(default)]
    acknowledgement_state: String,
    linked_purchase_token: Option<String>,
    latest_order_id: Option<String>,
    test_purchase: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LineItem {
    product_id: String,
    expiry_time: Option<DateTime<Utc>>,
    auto_renewing_plan: Option<AutoRenewing>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutoRenewing {
    #[serde(default)]
    auto_renew_enabled: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum PlayError {
    /// Google does not know the token (forged or for another app).
    #[error("purchase token not found")]
    NotFound,
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

impl GooglePlay {
    pub fn from_env() -> anyhow::Result<Option<Arc<Self>>> {
        let json = match std::env::var("GOOGLE_PLAY_SERVICE_ACCOUNT_JSON") {
            Ok(j) if !j.trim().is_empty() => j,
            _ => match std::env::var("GOOGLE_PLAY_SERVICE_ACCOUNT_FILE") {
                Ok(path) if !path.trim().is_empty() => std::fs::read_to_string(path.trim())
                    .map_err(|e| anyhow::anyhow!("GOOGLE_PLAY_SERVICE_ACCOUNT_FILE: {e}"))?,
                _ => return Ok(None),
            },
        };
        let account: ServiceAccount = serde_json::from_str(&json)
            .map_err(|e| anyhow::anyhow!("Google Play service account JSON: {e}"))?;
        let key = jsonwebtoken::EncodingKey::from_rsa_pem(account.private_key.as_bytes())
            .map_err(|e| anyhow::anyhow!("Google Play service account key: {e}"))?;
        let package_name = std::env::var("GOOGLE_PLAY_PACKAGE_NAME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "com.sowling.app".into());
        let rtdn_token = std::env::var("GOOGLE_PLAY_RTDN_TOKEN").ok().filter(|s| s.len() >= 16);
        // Test hook: point the client at a local fake of the Play API.
        let api_base = std::env::var("GOOGLE_PLAY_API_BASE").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| API.into());
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20)).build()?;
        Ok(Some(Arc::new(Self { account, key, package_name, rtdn_token, api_base, http, token: Mutex::new(None) })))
    }

    async fn access_token(&self) -> anyhow::Result<String> {
        let mut cached = self.token.lock().await;
        if let Some((token, until)) = cached.as_ref() {
            if *until > Utc::now() + chrono::Duration::seconds(60) {
                return Ok(token.clone());
            }
        }
        let now = Utc::now().timestamp();
        let claims = serde_json::json!({
            "iss": self.account.client_email,
            "scope": SCOPE,
            "aud": self.account.token_uri,
            "iat": now,
            "exp": now + 3600,
        });
        let jwt = jsonwebtoken::encode(&jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256), &claims, &self.key)?;
        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: String,
            expires_in: i64,
        }
        let resp = self
            .http
            .post(&self.account.token_uri)
            .form(&[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", jwt.as_str())])
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Google OAuth token request failed ({status}): {body}");
        }
        let token: TokenResponse = resp.json().await?;
        *cached = Some((token.access_token.clone(), Utc::now() + chrono::Duration::seconds(token.expires_in)));
        Ok(token.access_token)
    }

    pub async fn get_subscription(&self, purchase_token: &str) -> Result<SubscriptionInfo, PlayError> {
        let token = self.access_token().await?;
        let url = format!(
            "{}/{}/purchases/subscriptionsv2/tokens/{}",
            self.api_base,
            self.package_name,
            urlencode(purchase_token)
        );
        let resp = self.http.get(url).bearer_auth(token).send().await.map_err(anyhow::Error::from)?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::GONE {
            return Err(PlayError::NotFound);
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(PlayError::Other(anyhow::anyhow!("Play API subscriptionsv2.get failed ({status}): {body}")));
        }
        let v2: V2 = resp.json().await.map_err(anyhow::Error::from)?;
        parse_v2(v2).ok_or(PlayError::NotFound)
    }

    pub async fn acknowledge(&self, product_id: &str, purchase_token: &str) -> anyhow::Result<()> {
        let token = self.access_token().await?;
        let url = format!(
            "{}/{}/purchases/subscriptions/{}/tokens/{}:acknowledge",
            self.api_base,
            self.package_name,
            urlencode(product_id),
            urlencode(purchase_token)
        );
        let resp = self.http.post(url).bearer_auth(token).json(&serde_json::json!({})).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Play API acknowledge failed ({status}): {body}");
        }
        Ok(())
    }
}

fn parse_v2(v2: V2) -> Option<SubscriptionInfo> {
    // One line item per product; Sowling sells single-product subscriptions.
    let item = v2.line_items.into_iter().next()?;
    Some(SubscriptionInfo {
        product_id: item.product_id,
        state: v2.subscription_state,
        expiry_time: item.expiry_time,
        auto_renewing: item.auto_renewing_plan.map(|a| a.auto_renew_enabled).unwrap_or(false),
        acknowledged: v2.acknowledgement_state == "ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED",
        linked_purchase_token: v2.linked_purchase_token.filter(|t| !t.is_empty()),
        latest_order_id: v2.latest_order_id,
        test_purchase: v2.test_purchase.is_some(),
    })
}

/// Percent-encode a path segment (tokens are URL-safe, but be strict).
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subscriptionsv2_response() {
        let json = r#"{
            "kind": "androidpublisher#subscriptionPurchaseV2",
            "regionCode": "DE",
            "startTime": "2026-11-27T10:00:00Z",
            "subscriptionState": "SUBSCRIPTION_STATE_ACTIVE",
            "latestOrderId": "GPA.1234-5678-9012-34567",
            "linkedPurchaseToken": "old-token",
            "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
            "testPurchase": {},
            "lineItems": [{
                "productId": "sowling_pro",
                "expiryTime": "2026-12-27T10:00:00.123Z",
                "autoRenewingPlan": {"autoRenewEnabled": true}
            }]
        }"#;
        let info = parse_v2(serde_json::from_str(json).unwrap()).unwrap();
        assert_eq!(info.product_id, "sowling_pro");
        assert!(info.auto_renewing && !info.acknowledged && info.test_purchase);
        assert_eq!(info.linked_purchase_token.as_deref(), Some("old-token"));
        let now: DateTime<Utc> = "2026-11-28T00:00:00Z".parse().unwrap();
        assert!(info.entitled(now));
        let later: DateTime<Utc> = "2026-12-28T00:00:00Z".parse().unwrap();
        assert!(!info.entitled(later));
    }

    #[test]
    fn entitlement_by_state() {
        let now = Utc::now();
        let future = Some(now + chrono::Duration::days(3));
        assert!(entitled("SUBSCRIPTION_STATE_CANCELED", future, now));
        assert!(entitled("SUBSCRIPTION_STATE_IN_GRACE_PERIOD", future, now));
        assert!(!entitled("SUBSCRIPTION_STATE_ON_HOLD", future, now));
        assert!(!entitled("SUBSCRIPTION_STATE_PENDING", future, now));
        assert!(!entitled("SUBSCRIPTION_STATE_EXPIRED", future, now));
        assert!(!entitled("SUBSCRIPTION_STATE_ACTIVE", None, now));
    }

    #[test]
    fn products_map_to_plans() {
        assert_eq!(plan_for_product("sowling_nursery"), Some(SubscriptionPlan::Nursery));
        assert_eq!(plan_for_product("sowling_free"), None);
        assert_eq!(urlencode("a.b-c_d~e/f+g"), "a.b-c_d~e%2Ff%2Bg");
    }
}
