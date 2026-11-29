//! Google Play subscriptions from the Android app (TWA with Play Billing).
//!
//!   POST /play/verify  { purchase_token, product_id }   signed in
//!        Checks the token with Google, binds it to the account, acknowledges
//!        it (Google refunds unacknowledged purchases after 3 days) and
//!        applies the plan. The app calls it after every purchase and on start
//!        for every purchase Play still lists (restores lost verifications).
//!   GET  /play/status                                    signed in
//!        Whether Play Billing is configured and the account's Play
//!        subscriptions (for "manage in Google Play").
//!   POST /play/rtdn?token=SECRET                         Google Pub/Sub push
//!        Real-time developer notifications: renewals, cancellations,
//!        expiries, refunds. The token is re-read from the Play API, the
//!        notification itself is only a trigger.
//!
//! Google is the merchant of record: no invoice and no withdrawal consent of
//! ours, Google's purchase dialog and refund rules apply.

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use base64ct::{Base64, Encoding};
use chrono::Utc;
use serde::Deserialize;
use std::collections::HashMap;
use uuid::Uuid;

use super::api_error;
use crate::{
    db::{repos::{self, parse_plan, plan_str}, AppState},
    services::{
        auth::SessionUser,
        google_play::{self, PlayError, SubscriptionInfo},
    },
};

#[derive(Deserialize)]
pub struct VerifyPayload {
    pub purchase_token: String,
    pub product_id: String,
}

pub async fn verify(State(state): State<AppState>, session: SessionUser, Json(payload): Json<VerifyPayload>) -> Response {
    let Some(play) = state.google_play.clone() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "google_play_not_configured");
    };
    let token = payload.purchase_token.trim();
    if token.is_empty() || token.len() > 4096 || google_play::plan_for_product(&payload.product_id).is_none() {
        return api_error(StatusCode::BAD_REQUEST, "invalid_purchase");
    }
    // A token belongs to the first account that presented it.
    let owner: Option<Option<Uuid>> = match sqlx::query_scalar("SELECT user_id FROM google_play_purchases WHERE purchase_token = $1")
        .bind(token)
        .fetch_optional(&state.pg)
        .await
    {
        Ok(v) => v,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    if let Some(Some(other)) = owner {
        if other != session.user_id {
            return api_error(StatusCode::CONFLICT, "purchase_belongs_to_other_account");
        }
    }
    let info = match play.get_subscription(token).await {
        Ok(info) => info,
        Err(PlayError::NotFound) => return api_error(StatusCode::BAD_REQUEST, "invalid_purchase"),
        Err(PlayError::Other(err)) => {
            tracing::warn!("Play verify failed: {err}");
            return api_error(StatusCode::BAD_GATEWAY, "google_play_unavailable");
        }
    };
    if info.product_id != payload.product_id {
        return api_error(StatusCode::BAD_REQUEST, "invalid_purchase");
    }
    let previous = repos::get_user(&state, session.user_id).await.ok().flatten().map(|u| u.plan);
    match store(&state, token, &info, Some(session.user_id)).await {
        Ok(()) => {}
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    }
    if info.entitled(Utc::now()) && !info.acknowledged {
        match play.acknowledge(&info.product_id, token).await {
            Ok(()) => {
                let _ = sqlx::query("UPDATE google_play_purchases SET acknowledged = TRUE WHERE purchase_token = $1")
                    .bind(token)
                    .execute(&state.pg)
                    .await;
            }
            // Retried by the hourly sweep; the purchase stays valid for 3 days.
            Err(err) => tracing::warn!("Play acknowledge failed: {err}"),
        }
    }
    let plan = match repos::apply_effective_plan(&state, session.user_id).await {
        Ok(plan) => plan,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    if previous != Some(plan) {
        let _ = repos::record_subscription_history(
            &state, session.user_id, "google_play_purchase", plan, previous, info.latest_order_id.as_deref(),
            Some("google_play"), Some(if info.entitled(Utc::now()) { "active" } else { "inactive" }),
            Some("Google-Play-Abo geprüft."),
        ).await;
    }
    Json(serde_json::json!({
        "plan": plan_str(plan),
        "plant_limit": plan.plant_limit(),
        "entitled": info.entitled(Utc::now()),
        "expiry_time": info.expiry_time,
        "auto_renewing": info.auto_renewing,
    }))
    .into_response()
}

/// Insert or refresh a token row. `user_id` None keeps the current owner
/// (notifications arrive without an account).
async fn store(state: &AppState, token: &str, info: &SubscriptionInfo, user_id: Option<Uuid>) -> anyhow::Result<()> {
    let plan = google_play::plan_for_product(&info.product_id).map(plan_str).unwrap_or("free");
    sqlx::query(
        "INSERT INTO google_play_purchases (purchase_token, user_id, product_id, plan, subscription_state, entitled, expiry_time, \
             auto_renewing, acknowledged, linked_purchase_token, latest_order_id, test_purchase) \
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
         ON CONFLICT (purchase_token) DO UPDATE SET \
             user_id = COALESCE(google_play_purchases.user_id, EXCLUDED.user_id), \
             product_id = EXCLUDED.product_id, plan = EXCLUDED.plan, subscription_state = EXCLUDED.subscription_state, \
             entitled = EXCLUDED.entitled, expiry_time = EXCLUDED.expiry_time, auto_renewing = EXCLUDED.auto_renewing, \
             acknowledged = google_play_purchases.acknowledged OR EXCLUDED.acknowledged, \
             linked_purchase_token = EXCLUDED.linked_purchase_token, latest_order_id = EXCLUDED.latest_order_id, \
             test_purchase = EXCLUDED.test_purchase, updated_at = NOW()",
    )
    .bind(token)
    .bind(user_id)
    .bind(&info.product_id)
    .bind(plan)
    .bind(&info.state)
    .bind(info.entitled(Utc::now()))
    .bind(info.expiry_time)
    .bind(info.auto_renewing)
    .bind(info.acknowledged)
    .bind(&info.linked_purchase_token)
    .bind(&info.latest_order_id)
    .bind(info.test_purchase)
    .execute(&state.pg)
    .await?;
    // Upgrade/downgrade: Google issues a new token that names the old one,
    // which stops counting (it may still say ACTIVE until it lapses).
    if let Some(old) = &info.linked_purchase_token {
        let owner: Option<Uuid> = sqlx::query_scalar(
            "UPDATE google_play_purchases SET replaced = TRUE, updated_at = NOW() WHERE purchase_token = $1 RETURNING user_id",
        )
        .bind(old)
        .fetch_optional(&state.pg)
        .await?
        .flatten();
        // The new token inherits the account of the one it replaces.
        if let Some(owner) = owner {
            sqlx::query("UPDATE google_play_purchases SET user_id = COALESCE(user_id, $2) WHERE purchase_token = $1")
                .bind(token)
                .bind(owner)
                .execute(&state.pg)
                .await?;
        }
    }
    Ok(())
}

/// Re-read a token and apply the result to its account.
async fn refresh(state: &AppState, token: &str) -> Result<(), PlayError> {
    let Some(play) = state.google_play.clone() else { return Ok(()) };
    let info = match play.get_subscription(token).await {
        Ok(info) => info,
        Err(PlayError::NotFound) => {
            // Revoked or refunded in a way that removed the token: stop it.
            let _ = sqlx::query("UPDATE google_play_purchases SET entitled = FALSE, subscription_state = 'NOT_FOUND', updated_at = NOW() WHERE purchase_token = $1")
                .bind(token)
                .execute(&state.pg)
                .await;
            apply_for_token(state, token, None).await;
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let previous: Option<String> = sqlx::query_scalar(
        "SELECT u.plan FROM google_play_purchases g JOIN users u ON u.user_id = g.user_id WHERE g.purchase_token = $1",
    )
    .bind(token)
    .fetch_optional(&state.pg)
    .await
    .map_err(anyhow::Error::from)?;
    store(state, token, &info, None).await?;
    if info.entitled(Utc::now()) && !info.acknowledged {
        if play.acknowledge(&info.product_id, token).await.is_ok() {
            let _ = sqlx::query("UPDATE google_play_purchases SET acknowledged = TRUE WHERE purchase_token = $1")
                .bind(token)
                .execute(&state.pg)
                .await;
        }
    }
    apply_for_token(state, token, previous.as_deref()).await;
    Ok(())
}

async fn apply_for_token(state: &AppState, token: &str, previous: Option<&str>) {
    let owner: Option<Option<Uuid>> = sqlx::query_scalar("SELECT user_id FROM google_play_purchases WHERE purchase_token = $1")
        .bind(token)
        .fetch_optional(&state.pg)
        .await
        .ok()
        .flatten();
    let Some(Some(user_id)) = owner else { return };
    match repos::apply_effective_plan(state, user_id).await {
        Ok(plan) => {
            let previous = previous.map(parse_plan);
            if previous.is_some() && previous != Some(plan) {
                let _ = repos::record_subscription_history(
                    state, user_id, "google_play_update", plan, previous, None, Some("google_play"), Some("updated"),
                    Some("Google-Play-Abo aktualisiert."),
                ).await;
            }
        }
        Err(err) => tracing::warn!(%user_id, "Play: could not apply plan: {err}"),
    }
}

#[derive(Deserialize)]
pub struct PushEnvelope {
    message: Option<PushMessage>,
}

#[derive(Deserialize)]
struct PushMessage {
    data: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeveloperNotification {
    package_name: Option<String>,
    subscription_notification: Option<SubscriptionNotification>,
    voided_purchase_notification: Option<VoidedNotification>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionNotification {
    purchase_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VoidedNotification {
    purchase_token: String,
}

pub async fn rtdn(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    Json(envelope): Json<PushEnvelope>,
) -> Response {
    let Some(play) = state.google_play.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(expected) = play.rtdn_token.as_deref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let given = query.get("token").map(String::as_str).unwrap_or("");
    if !constant_time_eq(given.as_bytes(), expected.as_bytes()) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // Anything we cannot read is acknowledged (200) so Pub/Sub does not retry
    // it forever; only temporary Play API errors ask for a retry (500).
    let Some(data) = envelope.message.and_then(|m| m.data) else { return StatusCode::OK.into_response() };
    let Ok(bytes) = Base64::decode_vec(data.trim()) else { return StatusCode::OK.into_response() };
    let Ok(note) = serde_json::from_slice::<DeveloperNotification>(&bytes) else { return StatusCode::OK.into_response() };
    if note.package_name.as_deref().is_some_and(|p| p != play.package_name) {
        return StatusCode::OK.into_response();
    }
    let token = note
        .subscription_notification
        .map(|s| s.purchase_token)
        .or(note.voided_purchase_notification.map(|v| v.purchase_token));
    let Some(token) = token else { return StatusCode::OK.into_response() };
    match refresh(&state, &token).await {
        Ok(()) => StatusCode::OK.into_response(),
        Err(err) => {
            tracing::warn!("Play notification: {err}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub async fn status(State(state): State<AppState>, session: SessionUser) -> Response {
    let rows: Vec<(String, String, bool, Option<chrono::DateTime<Utc>>, bool)> = match sqlx::query_as(
        "SELECT product_id, subscription_state, entitled, expiry_time, auto_renewing FROM google_play_purchases \
         WHERE user_id = $1 AND NOT replaced ORDER BY updated_at DESC LIMIT 10",
    )
    .bind(session.user_id)
    .fetch_all(&state.pg)
    .await
    {
        Ok(rows) => rows,
        Err(err) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, err),
    };
    let sources: Option<(Option<String>, Option<String>, Option<chrono::DateTime<Utc>>)> =
        sqlx::query_as("SELECT stripe_plan, voucher_plan, voucher_until FROM users WHERE user_id = $1")
            .bind(session.user_id)
            .fetch_optional(&state.pg)
            .await
            .ok()
            .flatten();
    let (stripe_plan, voucher_plan, voucher_until) = sources.unwrap_or((None, None, None));
    Json(serde_json::json!({
        "configured": state.google_play.is_some(),
        "package_name": state.google_play.as_ref().map(|p| p.package_name.clone()),
        "products": google_play::PRODUCTS.iter().map(|(id, plan)| serde_json::json!({ "product_id": id, "plan": plan_str(*plan) })).collect::<Vec<_>>(),
        "subscriptions": rows.into_iter().map(|(product, sub_state, entitled, expiry, renewing)| serde_json::json!({
            "product_id": product, "state": sub_state, "entitled": entitled, "expiry_time": expiry, "auto_renewing": renewing,
        })).collect::<Vec<_>>(),
        "stripe_plan": stripe_plan,
        "voucher_plan": voucher_plan,
        "voucher_until": voucher_until,
    }))
    .into_response()
}

/// Hourly: re-check entitled tokens that are about to run out (or did) and
/// unacknowledged ones. Covers missed notifications; with notifications set
/// up this rarely changes anything.
pub async fn sweep(state: &AppState) -> anyhow::Result<usize> {
    if state.google_play.is_none() {
        return Ok(0);
    }
    let tokens: Vec<String> = sqlx::query_scalar(
        "SELECT purchase_token FROM google_play_purchases \
         WHERE NOT replaced AND ((entitled AND (expiry_time IS NULL OR expiry_time < NOW() + INTERVAL '1 hour')) \
                                 OR (entitled AND NOT acknowledged)) \
         ORDER BY updated_at LIMIT 200",
    )
    .fetch_all(&state.pg)
    .await?;
    let mut done = 0;
    for token in &tokens {
        match refresh(state, token).await {
            Ok(()) => done += 1,
            Err(err) => tracing::warn!("Play sweep: {err}"),
        }
    }
    Ok(done)
}

/// For the GDPR export.
pub async fn export(state: &AppState, user_id: Uuid) -> Vec<serde_json::Value> {
    sqlx::query_as::<_, (String, String, Option<chrono::DateTime<Utc>>, Option<String>, chrono::DateTime<Utc>)>(
        "SELECT product_id, subscription_state, expiry_time, latest_order_id, created_at FROM google_play_purchases WHERE user_id = $1 ORDER BY created_at",
    )
    .bind(user_id)
    .fetch_all(&state.pg)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(product, sub_state, expiry, order, created)| serde_json::json!({
        "product_id": product, "state": sub_state, "expiry_time": expiry, "order_id": order, "created_at": created,
    }))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pubsub_notification() {
        let inner = r#"{"version":"1.0","packageName":"com.sowling.app","eventTimeMillis":"1700000000000","subscriptionNotification":{"version":"1.0","notificationType":4,"purchaseToken":"tok-123","subscriptionId":"sowling_basic"}}"#;
        let data = Base64::encode_string(inner.as_bytes());
        let env: PushEnvelope = serde_json::from_str(&format!(r#"{{"message":{{"data":"{data}","messageId":"1"}},"subscription":"projects/x/subscriptions/y"}}"#)).unwrap();
        let bytes = Base64::decode_vec(&env.message.unwrap().data.unwrap()).unwrap();
        let note: DeveloperNotification = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(note.subscription_notification.unwrap().purchase_token, "tok-123");
        assert_eq!(note.package_name.as_deref(), Some("com.sowling.app"));
    }

    #[test]
    fn compares_secrets() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}
