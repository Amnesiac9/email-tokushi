// ── Microsoft Graph API helpers ───────────────────────────────────────────────
//
// Only the mail-flag functionality is needed for now.  All functions take an
// already-valid Bearer token — callers are responsible for calling
// `oauth::get_graph_token` before invoking these.

use anyhow::{anyhow, Result};

const GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";

/// Resolve a Graph message `id` from a RFC 2822 `internet_message_id`
/// (e.g. `<ABC123@outlook.com>`).
///
/// Returns `None` if no matching message is found in the mailbox.
async fn resolve_graph_id(token: &str, internet_message_id: &str) -> Result<Option<String>> {
    // Trim angle brackets for the OData filter value; Graph stores the id
    // without them in some tenants but the filter is more reliable with them.
    let filter = format!(
        "internetMessageId eq '{}'",
        internet_message_id.trim_matches('<').trim_matches('>')
            .replace(['\'', '\\'], "") // basic sanitisation
    );

    let client = reqwest::Client::new();
    let resp: serde_json::Value = client
        .get(format!("{}/me/messages", GRAPH_BASE))
        .query(&[
            ("$filter", filter.as_str()),
            ("$select", "id"),
            ("$top",    "1"),
        ])
        .bearer_auth(token)
        .header("Accept", "application/json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    Ok(resp["value"]
        .as_array()
        .and_then(|v| v.first())
        .and_then(|m| m["id"].as_str())
        .map(|s| s.to_string()))
}

/// Update the follow-up flag status of a message via Microsoft Graph.
///
/// `flag_status` is one of `"flagged"`, `"complete"`, or `"notFlagged"`.
///
/// This is the correct way to sync Outlook's flag UI for accounts using
/// the *new* Outlook (which drives flag state through Graph / Microsoft To-Do
/// rather than raw IMAP keywords).
pub async fn set_flag_status(
    token: &str,
    internet_message_id: &str,
    flag_status: &str,
) -> Result<()> {
    let graph_id = resolve_graph_id(token, internet_message_id)
        .await?
        .ok_or_else(|| anyhow!(
            "Graph API: no message found for internetMessageId {:?}",
            internet_message_id
        ))?;

    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "flag": {
            "flagStatus": flag_status
        }
    });

    client
        .patch(format!("{}/me/messages/{}", GRAPH_BASE, graph_id))
        .bearer_auth(token)
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await?
        .error_for_status()?;

    eprintln!(
        "[graph::set_flag_status] flagStatus={:?} for msgId={:?} → ok",
        flag_status, internet_message_id
    );
    Ok(())
}
