//! TEMPORARY (remove in phase 5, see docs/PLAN.md): new Outlook reads
//! follow-up state from Graph rather than IMAP keywords, so "mark complete" on
//! Outlook accounts is also written through Microsoft Graph.

use std::sync::Arc;

use anyhow::{anyhow, Result};
use tokushi_auth::microsoft::MicrosoftCredentials;
use tokushi_core::secrets::SecretStore;

const GRAPH: &str = "https://graph.microsoft.com/v1.0";

/// Best effort: logs and returns on any failure.
pub async fn set_follow_up(secrets: Arc<dyn SecretStore>, account_id: &str, internet_message_id: &str, status: &str) {
    if let Err(e) = try_set(secrets, account_id, internet_message_id, status).await {
        tracing::warn!(error = %format!("{e:#}"), "Graph follow-up update failed (non-fatal)");
    }
}

async fn try_set(secrets: Arc<dyn SecretStore>, account_id: &str, internet_message_id: &str, status: &str) -> Result<()> {
    let Some(token) = MicrosoftCredentials::new(account_id, secrets).graph_token().await? else {
        return Ok(());
    };
    let client = reqwest::Client::new();
    let id = internet_message_id.trim_matches(['<', '>']).replace(['\'', '\\'], "");
    let found: serde_json::Value = client
        .get(format!("{GRAPH}/me/messages"))
        .query(&[("$filter", format!("internetMessageId eq '<{id}>'")), ("$select", "id".into()), ("$top", "1".into())])
        .bearer_auth(&token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let graph_id = found["value"][0]["id"].as_str().ok_or_else(|| anyhow!("message not found in Graph"))?;
    client
        .patch(format!("{GRAPH}/me/messages/{graph_id}"))
        .bearer_auth(&token)
        .json(&serde_json::json!({ "flag": { "flagStatus": status } }))
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}
