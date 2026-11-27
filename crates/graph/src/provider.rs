//! [`MailProvider`] over Microsoft Graph (Outlook.com / Microsoft 365).

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use serde_json::json;
use tokio::sync::Mutex;
use tokushi_core::error::mail_error_kind;
use tokushi_core::provider::{
    CredentialSource, FetchedBody, FlagChange, MailProvider, MessageRef, OutgoingMessage, RemoteMessage, SyncRequest,
    SyncSink,
};
use tokushi_core::types::{Folder, MessageBody, TagDefinition};
use tokushi_core::{ErrorKind, MailError};

use crate::client::{get, segment, url_with, GraphClient, GraphError, GraphGet};
use crate::model::{
    hex_to_preset, odata_string, outgoing_json, path_segment, preset_to_hex, renew_time_patch, Attachment, GraphMessage,
    ItemBody, MailFolder, OutlookCategory, Page, MESSAGE_SELECT, PINNED_TIME,
};
use crate::sync;

/// Graph well-known folder names → our `special_use` values.
const WELL_KNOWN: [(&str, &str); 6] = [
    ("inbox", "Inbox"),
    ("sentitems", "Sent"),
    ("drafts", "Drafts"),
    ("deleteditems", "Trash"),
    ("junkemail", "Junk"),
    ("archive", "Archive"),
];

const FOLDER_SELECT: &str = "id,displayName,childFolderCount";
const PREFER_HTML_BODY: &str = r#"outlook.body-content-type="html""#;

pub struct GraphProvider {
    client:     GraphClient,
    /// Folder id → special use.  v1.0 has no `wellKnownName` property, so the
    /// ids are looked up once by name.
    well_known: Mutex<Option<HashMap<String, String>>>,
}

impl GraphProvider {
    pub fn new(credentials: Arc<dyn CredentialSource>) -> Self {
        Self { client: GraphClient::new(credentials), well_known: Mutex::new(None) }
    }

    async fn well_known(&self) -> Result<HashMap<String, String>> {
        let mut cache = self.well_known.lock().await;
        if let Some(map) = &*cache {
            return Ok(map.clone());
        }
        let mut map = HashMap::new();
        for (name, special) in WELL_KNOWN {
            let url = url_with(&format!("/me/mailFolders/{name}"), &[("$select", "id")]);
            match self.client.get_value(&url, &[]).await {
                Ok(v) => {
                    if let Some(id) = v["id"].as_str() {
                        map.insert(id.to_string(), special.to_string());
                    }
                }
                // Not every mailbox has every folder (e.g. Archive).
                Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        *cache = Some(map.clone());
        Ok(map)
    }

    /// Folders under `url` (and their children), depth first, as `/` paths.
    async fn folder_tree(&self, url: String, prefix: String, special: &HashMap<String, String>, out: &mut Vec<Folder>) -> Result<()> {
        let mut next = Some(url);
        while let Some(url) = next.take() {
            let page: Page<MailFolder> = get(&self.client, &url, &[]).await?;
            for f in page.value {
                let name = format!("{prefix}{}", path_segment(&f.display_name));
                out.push(Folder {
                    id:          f.id.clone(),
                    name:        name.clone(),
                    delimiter:   Some("/".into()),
                    special_use: special.get(&f.id).cloned(),
                    unread_count: None,
                });
                if f.child_folder_count > 0 {
                    let children = url_with(
                        &format!("/me/mailFolders/{}/childFolders", segment(&f.id)),
                        &[("$select", FOLDER_SELECT), ("$top", "100")],
                    );
                    Box::pin(self.folder_tree(children, format!("{name}/"), special, out)).await?;
                }
            }
            next = page.next_link;
        }
        Ok(())
    }

    /// Graph id of the message with this RFC 5322 Message-ID, if we can see it.
    async fn find_by_internet_id(&self, internet_message_id: &str) -> Result<Option<String>> {
        let id = internet_message_id.trim();
        let id = if id.starts_with('<') { id.to_string() } else { format!("<{id}>") };
        let url = url_with(
            "/me/messages",
            &[("$filter", &format!("internetMessageId eq {}", odata_string(&id))), ("$select", "id"), ("$top", "1")],
        );
        let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
        Ok(page.value.first().and_then(|m| m["id"].as_str()).map(String::from))
    }

    /// Create a server draft for `msg`: a proper reply (threaded in Outlook)
    /// when the original is found, otherwise a new message in Drafts.
    async fn create_draft(&self, msg: &OutgoingMessage) -> Result<String> {
        let original = match &msg.in_reply_to {
            Some(mid) => self.find_by_internet_id(mid).await.unwrap_or_else(|e| {
                tracing::debug!(error = %format!("{e:#}"), "couldn't find the original message; sending as new");
                None
            }),
            None => None,
        };
        let created = match original {
            Some(orig) => {
                let reply = self.client.post(&format!("/me/messages/{}/createReply", segment(&orig)), &json!({})).await?;
                let id = reply
                    .as_ref()
                    .and_then(|v| v["id"].as_str())
                    .ok_or_else(|| anyhow!("createReply returned no message id"))?
                    .to_string();
                self.client.patch(&format!("/me/messages/{}", segment(&id)), &outgoing_json(msg)).await?;
                id
            }
            None => self
                .client
                .post("/me/messages", &outgoing_json(msg))
                .await?
                .as_ref()
                .and_then(|v| v["id"].as_str())
                .ok_or_else(|| anyhow!("creating the draft returned no message id"))?
                .to_string(),
        };
        Ok(created)
    }

    /// Replace an existing server draft's content; `false` if it's gone.
    async fn update_draft(&self, remote_id: &str, msg: &OutgoingMessage) -> Result<bool> {
        match self.client.patch(&format!("/me/messages/{}", segment(remote_id)), &outgoing_json(msg)).await {
            Ok(()) => Ok(true),
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    async fn send_draft(&self, remote_id: &str) -> Result<()> {
        self.client
            .post(&format!("/me/messages/{}/send", segment(remote_id)), &json!({}))
            .await
            .map(drop)
            .map_err(send_error)
    }

    async fn inline_images(&self, id: &str, html: &str) -> HashMap<String, String> {
        let html = html.to_ascii_lowercase();
        if !html.contains("cid:") {
            return HashMap::new();
        }
        let base = format!("/me/messages/{}/attachments", segment(id));
        let filtered = url_with(&base, &[("$filter", "isInline eq true")]);
        let page = match get::<Page<Attachment>>(&self.client, &filtered, &[]).await {
            Ok(page) => Ok(page),
            // Some mailboxes reject the filter; list everything and pick.
            Err(e) if GraphError::of(&e).is_some_and(|g| g.status == 400) => {
                get::<Page<Attachment>>(&self.client, &url_with(&base, &[]), &[]).await
            }
            Err(e) => Err(e),
        };
        let attachments = match page {
            Ok(page) => page.value,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't load inline images");
                return HashMap::new();
            }
        };
        attachments
            .into_iter()
            .filter_map(|a| {
                let cid = a.content_id?.trim().trim_matches(['<', '>']).to_ascii_lowercase();
                // Outlook doesn't always mark referenced images as inline.
                let wanted = !cid.is_empty() && (a.is_inline || html.contains(&format!("cid:{cid}")));
                let bytes = a.content_bytes.filter(|_| wanted)?;
                let mime = a.content_type.unwrap_or_else(|| "application/octet-stream".into());
                Some((cid, format!("data:{mime};base64,{bytes}")))
            })
            .collect()
    }
}

/// A 403 on send almost always means Mail.Send wasn't granted (accounts that
/// signed in before Tokushi asked for it).
fn send_error(e: anyhow::Error) -> anyhow::Error {
    if GraphError::of(&e).is_some_and(|g| g.status == 403) {
        return e.context(MailError::Auth(
            "Sending needs one more permission. Sign in again from the account's settings to grant it.".into(),
        ));
    }
    e
}

#[async_trait]
impl MailProvider for GraphProvider {
    async fn verify(&self) -> Result<()> {
        self.client.get_value("/me/mailFolders/inbox?$select=id", &[]).await.map(drop)
    }

    async fn list_folders(&self) -> Result<Vec<Folder>> {
        let special = self.well_known().await?;
        let mut out = Vec::new();
        let top = url_with("/me/mailFolders", &[("$select", FOLDER_SELECT), ("$top", "100")]);
        self.folder_tree(top, String::new(), &special, &mut out).await?;
        Ok(out)
    }

    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        sync::sync_folder(&self.client, req, sink).await
    }

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody> {
        let url = url_with(&format!("/me/messages/{}", segment(&msg.remote_id)), &[("$select", "body")]);
        let value = self.client.get_value(&url, &[PREFER_HTML_BODY]).await?;
        let body: ItemBody = serde_json::from_value(value["body"].clone()).context("message body")?;
        let content = body.content.unwrap_or_default();
        let is_html = body.content_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("html"));
        if !is_html {
            return Ok(FetchedBody { body: MessageBody { html: None, text: Some(content) }, inline_images: HashMap::new() });
        }
        let inline_images = self.inline_images(&msg.remote_id, &content).await;
        Ok(FetchedBody { body: MessageBody { html: Some(content), text: None }, inline_images })
    }

    async fn set_flag(&self, msg: &MessageRef, change: FlagChange) -> Result<()> {
        let patch = match change {
            FlagChange::Read(read) => json!({ "isRead": read }),
            FlagChange::Flagged(on) => json!({ "flag": { "flagStatus": if on { "flagged" } else { "notFlagged" } } }),
            FlagChange::Completed(on) => json!({ "flag": { "flagStatus": if on { "complete" } else { "notFlagged" } } }),
            FlagChange::Pinned(true) => renew_time_patch(PINNED_TIME),
            // Unpinned messages carry their received time (as Outlook leaves them).
            FlagChange::Pinned(false) => {
                let url = url_with(&format!("/me/messages/{}", segment(&msg.remote_id)), &[("$select", "receivedDateTime")]);
                let value = self.client.get_value(&url, &[]).await?;
                let received = value["receivedDateTime"].as_str().ok_or_else(|| anyhow!("message has no received time"))?;
                renew_time_patch(received)
            }
        };
        self.client.patch(&format!("/me/messages/{}", segment(&msg.remote_id)), &patch).await
    }

    /// Immutable ids normally survive the move; the response says for sure.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>> {
        let moved = self
            .client
            .post(&format!("/me/messages/{}/move", segment(&msg.remote_id)), &json!({ "destinationId": to_folder_id }))
            .await?;
        Ok(moved.as_ref().and_then(|m| m["id"].as_str()).map(String::from))
    }

    async fn find_message(&self, folder_id: &str, internet_message_id: &str) -> Result<Option<String>> {
        let id = internet_message_id.trim();
        let id = if id.starts_with('<') { id.to_string() } else { format!("<{id}>") };
        let url = url_with(
            &format!("/me/mailFolders/{}/messages", segment(folder_id)),
            &[("$filter", &format!("internetMessageId eq {}", odata_string(&id))), ("$select", "id"), ("$top", "1")],
        );
        let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
        Ok(page.value.first().and_then(|m| m["id"].as_str()).map(String::from))
    }

    async fn set_tags(&self, msg: &MessageRef, tags: &[String]) -> Result<()> {
        self.client.patch(&format!("/me/messages/{}", segment(&msg.remote_id)), &json!({ "categories": tags })).await
    }

    /// Master categories.  Needs MailboxSettings access; accounts that
    /// haven't granted it get an auth error, which the service tolerates.
    async fn tag_definitions(&self) -> Result<Option<Vec<TagDefinition>>> {
        let page: Page<OutlookCategory> = get(&self.client, "/me/outlook/masterCategories", &[]).await?;
        Ok(Some(
            page.value
                .into_iter()
                .map(|c| TagDefinition { name: c.display_name, color: c.color.as_deref().and_then(preset_to_hex) })
                .collect(),
        ))
    }

    async fn create_tag_definition(&self, tag: &TagDefinition) -> Result<()> {
        let color = tag.color.as_deref().map_or("preset0", hex_to_preset);
        let body = json!({ "displayName": tag.name, "color": color });
        match self.client.post("/me/outlook/masterCategories", &body).await {
            // Already exists.
            Err(e) if GraphError::of(&e).is_some_and(|g| g.status == 409) => Ok(()),
            other => other.map(drop),
        }
    }

    async fn delete_permanently(&self, msg: &MessageRef) -> Result<()> {
        match self.client.delete(&format!("/me/messages/{}", segment(&msg.remote_id))).await {
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => Ok(()),
            other => other,
        }
    }

    async fn save_draft(
        &self,
        _drafts_folder_id: &str,
        _draft_id: &str,
        remote_id: Option<&str>,
        msg: &OutgoingMessage,
    ) -> Result<Option<String>> {
        if let Some(id) = remote_id {
            if self.update_draft(id, msg).await? {
                return Ok(Some(id.to_string()));
            }
        }
        self.create_draft(msg).await.map(Some)
    }

    /// Graph `$search` over the whole mailbox (newest 50 matches).
    async fn search(&self, text: &str) -> Result<Option<Vec<(String, RemoteMessage)>>> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let quoted = format!("\"{}\"", text.replace('\\', " ").replace('"', " "));
        let select = format!("{MESSAGE_SELECT},parentFolderId");
        let url = url_with("/me/messages", &[("$search", &quoted), ("$select", &select), ("$top", "50")]);
        let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
        let hits = page
            .value
            .into_iter()
            .filter_map(|v| {
                let folder = v["parentFolderId"].as_str()?.to_string();
                let msg: GraphMessage = serde_json::from_value(v).ok()?;
                Some((folder, msg.to_remote(false)?))
            })
            .collect();
        Ok(Some(hits))
    }

    /// A delta request on an unchanged Inbox is a few hundred bytes.
    fn inbox_check_interval(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(60))
    }

    async fn send(&self, msg: &OutgoingMessage, draft_remote_id: Option<&str>) -> Result<()> {
        // Send the server draft itself, so no stray copy stays in Drafts.
        if let Some(id) = draft_remote_id {
            if self.update_draft(id, msg).await.map_err(send_error)? {
                return self.send_draft(id).await;
            }
        }
        if msg.in_reply_to.is_some() {
            // Replies go through createReply so Outlook threads them.
            let id = self.create_draft(msg).await.map_err(send_error)?;
            return self.send_draft(&id).await;
        }
        self.client
            .post("/me/sendMail", &json!({ "message": outgoing_json(msg), "saveToSentItems": true }))
            .await
            .map(drop)
            .map_err(send_error)
    }
}
