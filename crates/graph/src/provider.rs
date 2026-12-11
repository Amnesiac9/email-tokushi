//! [`MailProvider`] over Microsoft Graph (Outlook.com / Microsoft 365).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use serde_json::json;
use tokio::sync::Mutex;
use tokushi_core::calendar::ical;
use tokushi_core::error::mail_error_kind;
use tokushi_core::provider::{
    CredentialSource, FetchedBody, FileAttachment, FlagChange, InlineImage, JobProgress, MailProvider, MessageRef,
    OutgoingMessage, RemoteMessage, Reported, ScheduledState, SyncRequest, SyncSink,
};
use tokushi_core::types::{Folder, MessageAttachment, MessageBody, ReportKind, TagDefinition};
use tokushi_core::{ErrorKind, MailError};

use crate::calendar::GraphCalendar;
use crate::client::{get, segment, url_with, GraphClient, GraphError, GraphGet, MAX_CONCURRENT};
use crate::model::{
    deferred_send_patch, has_deferred_send, file_attachment_json, hex_to_preset, inline_attachment_json, odata_string, outgoing_json, path_segment, preset_to_hex, renew_time_patch,
    unused_name, Attachment, GraphMessage, ItemBody, MailFolder, OutlookCategory, Page, DEFERRED_SEND_TIME, MESSAGE_SELECT, PINNED_TIME,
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
/// Largest attachment (base64 bytes) sent in one request; Graph caps
/// requests at 4 MB.
const MAX_INLINE_UPLOAD: usize = 3_000_000;
/// Files larger than this (bytes) go through an upload session.
const MAX_SIMPLE_FILE: usize = 3 * 1024 * 1024;
/// Upload session chunk: a multiple of 320 KiB, under 4 MB.
const UPLOAD_CHUNK: usize = 10 * 320 * 1024;
/// Least time between "mark read" batches: 4 requests per 0.3 s is about
/// 13 a second, under Outlook's 10,000 per 10 minutes with room for sync.
const MARK_READ_PACE: Duration = Duration::from_millis(300);
/// Throttled batches in a row before Mark all as read gives up.
const MAX_THROTTLED_ROUNDS: u32 = 10;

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
                    ..Default::default()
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
        self.attach_inline_images(&created, &msg.inline_images).await;
        self.sync_files(&created, &msg.attachments).await?;
        Ok(created)
    }

    /// Make the draft's attached files match `files` (by name): remove ones
    /// the user took off, upload the rest.  Inline images are left alone.
    async fn sync_files(&self, id: &str, files: &[FileAttachment]) -> Result<()> {
        let base = format!("/me/messages/{}/attachments", segment(id));
        let page: Page<serde_json::Value> =
            get(&self.client, &url_with(&base, &[("$select", "id,name,isInline")]), &[]).await?;
        let mut wanted: Vec<&FileAttachment> = files.iter().collect();
        for existing in page.value.iter().filter(|a| !a["isInline"].as_bool().unwrap_or(false)) {
            let name = existing["name"].as_str().unwrap_or_default();
            match wanted.iter().position(|f| f.name == name) {
                Some(i) => {
                    wanted.remove(i);
                }
                None => {
                    if let Some(att) = existing["id"].as_str() {
                        self.client.delete(&format!("{base}/{}", segment(att))).await?;
                    }
                }
            }
        }
        for file in wanted {
            if file.data.len() <= MAX_SIMPLE_FILE {
                self.client.post(&base, &file_attachment_json(file)).await?;
            } else {
                self.upload_large(id, file).await?;
            }
        }
        Ok(())
    }

    /// Upload a large file through an upload session, in chunks.
    async fn upload_large(&self, id: &str, file: &FileAttachment) -> Result<()> {
        let session = self
            .client
            .post(
                &format!("/me/messages/{}/attachments/createUploadSession", segment(id)),
                &json!({ "AttachmentItem": {
                    "attachmentType": "file",
                    "name": file.name,
                    "size": file.data.len(),
                    "contentType": file.content_type,
                    "isInline": false,
                }}),
            )
            .await?;
        let url = session
            .as_ref()
            .and_then(|s| s["uploadUrl"].as_str())
            .ok_or_else(|| anyhow!("Graph didn't return an upload URL"))?
            .to_string();
        for (i, chunk) in file.data.chunks(UPLOAD_CHUNK).enumerate() {
            self.client.upload_chunk(&url, chunk.to_vec(), i * UPLOAD_CHUNK, file.data.len()).await?;
        }
        Ok(())
    }

    /// Give a draft the images its body shows through `cid:` (the quoted
    /// original's).  `createReply` may have copied them already, so only
    /// missing ones are added.  Best effort: a failure leaves a broken image.
    async fn attach_inline_images(&self, id: &str, images: &[InlineImage]) {
        if images.is_empty() {
            return;
        }
        let base = format!("/me/messages/{}/attachments", segment(id));
        let have = match get::<Page<Attachment>>(&self.client, &url_with(&base, &[]), &[]).await {
            Ok(page) => page
                .value
                .into_iter()
                .filter_map(|a| a.content_id.map(|c| c.trim().trim_matches(['<', '>']).to_ascii_lowercase()))
                .collect::<std::collections::HashSet<_>>(),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't list the draft's attachments");
                return;
            }
        };
        for image in images {
            if have.contains(&image.content_id.to_ascii_lowercase()) {
                continue;
            }
            // Larger uploads need an upload session; quoted images rarely are.
            if image.base64.len() > MAX_INLINE_UPLOAD {
                tracing::warn!(cid = %image.content_id, "inline image too large to attach");
                continue;
            }
            if let Err(e) = self.client.post(&base, &inline_attachment_json(image)).await {
                tracing::warn!(cid = %image.content_id, error = %format!("{e:#}"), "couldn't attach an inline image");
            }
        }
    }

    /// Replace an existing server draft's content; `false` if it's gone.
    async fn update_draft(&self, remote_id: &str, msg: &OutgoingMessage) -> Result<bool> {
        match self.client.patch(&format!("/me/messages/{}", segment(remote_id)), &outgoing_json(msg)).await {
            Ok(()) => {
                self.sync_files(remote_id, &msg.attachments).await?;
                Ok(true)
            }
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

/// What one `$batch` of "mark read" PATCHes did.
struct BatchOutcome {
    /// Throttled: try these again.
    retry:       Vec<String>,
    /// Refused for good (gone ones count as done).
    failed:      u32,
    /// The longest `Retry-After` (seconds) among the throttled ones.
    retry_after: Option<u64>,
}

impl GraphProvider {
    /// The first calendar file (`.ics`) among a message's files, as text.
    async fn attached_calendar(&self, msg: &MessageRef, files: &[MessageAttachment]) -> Option<String> {
        /// Larger ones aren't read (an event or a few fit in far less).
        const MAX_SIZE: u32 = 2 * 1024 * 1024;
        let file = files
            .iter()
            .find(|f| ical::is_calendar_file(&f.name, &f.content_type) && f.size <= MAX_SIZE)?;
        match self.fetch_attachment(msg, &file.id).await {
            Ok(data) => ical::calendar_text(&data),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't read the attached calendar file");
                None
            }
        }
    }

    async fn batch_mark_read(&self, ids: &[String]) -> Result<BatchOutcome> {
        let requests: Vec<serde_json::Value> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                json!({
                    "id": i.to_string(),
                    "method": "PATCH",
                    "url": format!("/me/messages/{}", segment(id)),
                    "headers": { "Content-Type": "application/json", "Prefer": "IdType=\"ImmutableId\"" },
                    "body": { "isRead": true },
                })
            })
            .collect();
        let responses = self.client.batch(&requests).await?;
        Ok(batch_outcome(ids, &responses))
    }
}

/// Sort a `$batch`'s responses: done (or gone), to retry, or refused.  A
/// request missing from the responses is retried.
fn batch_outcome(ids: &[String], responses: &[serde_json::Value]) -> BatchOutcome {
    let mut answered = vec![false; ids.len()];
    let mut out = BatchOutcome { retry: Vec::new(), failed: 0, retry_after: None };
    for r in responses {
        let Some(i) = r["id"].as_str().and_then(|i| i.parse::<usize>().ok()).filter(|i| *i < ids.len()) else { continue };
        answered[i] = true;
        match r["status"].as_u64().unwrap_or(0) {
            200..=299 | 404 => {}
            429 | 503 | 504 => {
                out.retry.push(ids[i].clone());
                let after = r["headers"]["Retry-After"].as_str().and_then(|s| s.trim().parse::<u64>().ok());
                out.retry_after = out.retry_after.max(after);
            }
            status => {
                tracing::warn!(status, "a message couldn't be marked as read");
                out.failed += 1;
            }
        }
    }
    out.retry.extend(ids.iter().zip(&answered).filter(|(_, a)| !**a).map(|(id, _)| id.clone()));
    out
}

/// Wait `total`, but return `false` as soon as the job is stopped.
async fn pause(job: &dyn JobProgress, total: Duration) -> bool {
    let until = Instant::now() + total;
    while Instant::now() < until {
        if job.stopped() {
            return false;
        }
        tokio::time::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_secs(1))).await;
    }
    !job.stopped()
}

/// A listed attachment the user can open: a file or an attached item (not an
/// inline image or a cloud link).
fn attachment_meta(a: &serde_json::Value) -> Option<MessageAttachment> {
    let kind = a["@odata.type"].as_str().unwrap_or_default();
    let item = kind.ends_with("itemAttachment");
    if !(item || kind.ends_with("fileAttachment")) || a["isInline"].as_bool().unwrap_or(false) {
        return None;
    }
    let mut name = a["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("attachment").to_string();
    let mut content_type = a["contentType"].as_str().unwrap_or("application/octet-stream").to_string();
    if item {
        // Attached mail downloads as MIME.
        if !name.to_ascii_lowercase().ends_with(".eml") {
            name.push_str(".eml");
        }
        content_type = "message/rfc822".into();
    }
    Some(MessageAttachment {
        id: a["id"].as_str()?.to_string(),
        name,
        content_type,
        size: a["size"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
    })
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

/// A meeting email: its kind and the event in your calendar.  Other mail
/// isn't an `eventMessage`, so it has no `meetingMessageType`: not a meeting.
/// (Graph refuses a `/microsoft.graph.eventMessage` cast segment with 400,
/// even on meeting emails, so the derived properties are selected on the
/// message instead.)
async fn meeting_invite(api: &dyn GraphGet, remote_id: &str) -> Result<Option<tokushi_core::calendar::RemoteInvite>> {
    use tokushi_core::calendar::{InviteKind, RemoteInvite};
    let url = url_with(
        &format!("/me/messages/{}", segment(remote_id)),
        &[
            ("$select", "microsoft.graph.eventMessage/meetingMessageType"),
            ("$expand", "microsoft.graph.eventMessage/event($select=id)"),
        ],
    );
    let v = match api.get_value(&url, &[]).await {
        Ok(v) => v,
        Err(e) if matches!(mail_error_kind(&e), Some(ErrorKind::NotFound | ErrorKind::Invalid)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let kind = match v["meetingMessageType"].as_str() {
        Some("meetingRequest") => InviteKind::Request,
        Some("meetingCancelled") => InviteKind::Cancelled,
        Some("meetingAccepted" | "meetingTenativelyAccepted" | "meetingTentativelyAccepted" | "meetingDeclined") => {
            InviteKind::Response
        }
        _ => return Ok(None),
    };
    Ok(Some(RemoteInvite { kind, event_id: v["event"]["id"].as_str().map(str::to_string) }))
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

    async fn create_folder(&self, parent_id: Option<&str>, name: &str) -> Result<String> {
        let url = match parent_id {
            Some(id) => format!("/me/mailFolders/{}/childFolders", segment(id)),
            None => "/me/mailFolders".to_string(),
        };
        let created = self.client.post(&url, &json!({ "displayName": name })).await?;
        created
            .as_ref()
            .and_then(|f| f["id"].as_str())
            .map(String::from)
            .ok_or_else(|| anyhow!("Microsoft Graph didn't return the new folder"))
    }

    async fn rename_folder(&self, folder_id: &str, name: &str) -> Result<String> {
        self.client
            .patch(&format!("/me/mailFolders/{}", segment(folder_id)), &json!({ "displayName": name }))
            .await?;
        Ok(folder_id.to_string())
    }

    async fn move_folder(&self, folder_id: &str, parent_id: Option<&str>) -> Result<String> {
        let destination = parent_id.unwrap_or("msgfolderroot");
        let moved = self
            .client
            .post(&format!("/me/mailFolders/{}/move", segment(folder_id)), &json!({ "destinationId": destination }))
            .await?;
        Ok(moved.as_ref().and_then(|f| f["id"].as_str()).unwrap_or(folder_id).to_string())
    }

    /// Into Deleted Items with its mail and subfolders, as Outlook does
    /// (renamed if a folder there has its name); from there, for good.
    async fn delete_folder(&self, folder_id: &str, trash_id: Option<&str>) -> Result<()> {
        let Some(trash) = trash_id else {
            return match self.client.delete(&format!("/me/mailFolders/{}", segment(folder_id))).await {
                Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => Ok(()),
                other => other,
            };
        };
        let url = url_with(&format!("/me/mailFolders/{}", segment(folder_id)), &[("$select", FOLDER_SELECT)]);
        let folder: MailFolder = get(&self.client, &url, &[]).await?;
        let mut taken = Vec::new();
        let mut next = Some(url_with(
            &format!("/me/mailFolders/{}/childFolders", segment(trash)),
            &[("$select", "displayName"), ("$top", "100")],
        ));
        while let Some(url) = next.take() {
            let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
            taken.extend(page.value.iter().filter_map(|f| f["displayName"].as_str().map(String::from)));
            next = page.next_link;
        }
        let name = unused_name(&folder.display_name, &taken);
        if name == folder.display_name {
            return self.move_folder(folder_id, Some(trash)).await.map(drop);
        }
        self.rename_folder(folder_id, &name).await?;
        if let Err(e) = self.move_folder(folder_id, Some(trash)).await {
            // Don't leave it renamed where it was.
            if let Err(undo) = self.rename_folder(folder_id, &folder.display_name).await {
                tracing::warn!(error = %format!("{undo:#}"), "couldn't restore the folder's name");
            }
            return Err(e);
        }
        Ok(())
    }

    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        sync::sync_folder(&self.client, req, sink).await
    }

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody> {
        let url = url_with(&format!("/me/messages/{}", segment(&msg.remote_id)), &[("$select", "body,hasAttachments")]);
        let value = self.client.get_value(&url, &[PREFER_HTML_BODY]).await?;
        let body: ItemBody = serde_json::from_value(value["body"].clone()).context("message body")?;
        // `hasAttachments` ignores inline images, as the file list does.
        let attachments = match value["hasAttachments"].as_bool() {
            Some(true) => match self.list_attachments(msg).await {
                Ok(files) => Some(files),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't list the message's attachments");
                    None
                }
            },
            Some(false) => Some(Vec::new()),
            None => None,
        };
        // A calendar file among them (an `.ics` to add to the calendar).
        let calendar = match &attachments {
            Some(files) => self.attached_calendar(msg, files).await,
            None => None,
        };
        let content = body.content.unwrap_or_default();
        let is_html = body.content_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("html"));
        if !is_html {
            return Ok(FetchedBody {
                body: MessageBody { html: None, text: Some(content) },
                inline_images: HashMap::new(),
                attachments,
                calendar,
            });
        }
        let inline_images = self.inline_images(&msg.remote_id, &content).await;
        Ok(FetchedBody { body: MessageBody { html: Some(content), text: None }, inline_images, attachments, calendar })
    }

    async fn calendar_part(&self, msg: &MessageRef) -> Result<Option<String>> {
        let files = self.list_attachments(msg).await?;
        Ok(self.attached_calendar(msg, &files).await)
    }

    /// Files and attached items (mail, events: downloaded as MIME), not
    /// inline images or cloud links.
    async fn list_attachments(&self, msg: &MessageRef) -> Result<Vec<MessageAttachment>> {
        let base = format!("/me/messages/{}/attachments", segment(&msg.remote_id));
        let mut next = Some(url_with(&base, &[("$select", "id,name,contentType,size,isInline")]));
        let mut files = Vec::new();
        while let Some(url) = next.take() {
            let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
            files.extend(page.value.iter().filter_map(attachment_meta));
            next = page.next_link;
        }
        Ok(files)
    }

    async fn fetch_attachment(&self, msg: &MessageRef, attachment_id: &str) -> Result<Vec<u8>> {
        let url = format!("/me/messages/{}/attachments/{}/$value", segment(&msg.remote_id), segment(attachment_id));
        self.client.get_bytes(&url).await
    }

    async fn fetch_older(&self, folder_id: &str, before: &str, known: &HashSet<String>, limit: u32) -> Result<Vec<RemoteMessage>> {
        let before = chrono::DateTime::parse_from_rfc3339(before)
            .map(|d| d.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| chrono::Utc::now())
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let url = url_with(
            &format!("/me/mailFolders/{}/messages", segment(folder_id)),
            &[
                ("$filter", &format!("receivedDateTime lt {before}")),
                ("$orderby", "receivedDateTime desc"),
                ("$select", MESSAGE_SELECT),
                ("$top", &limit.to_string()),
            ],
        );
        let page: Page<GraphMessage> = get(&self.client, &url, &[]).await?;
        Ok(page
            .value
            .iter()
            .filter(|m| !known.contains(&m.id))
            .filter_map(|m| m.to_remote(false))
            .collect())
    }

    async fn fetch_attachments(&self, msg: &MessageRef) -> Result<Vec<FileAttachment>> {
        let base = format!("/me/messages/{}/attachments", segment(&msg.remote_id));
        let page: Page<serde_json::Value> =
            get(&self.client, &url_with(&base, &[("$select", "id,name,contentType,isInline")]), &[]).await?;
        let mut files = Vec::new();
        for a in page.value {
            let is_file = a["@odata.type"].as_str().is_some_and(|t| t.ends_with("fileAttachment"));
            if !is_file || a["isInline"].as_bool().unwrap_or(false) {
                continue; // inline images are part of the quoted body; items (attached mail) aren't supported
            }
            let Some(id) = a["id"].as_str() else { continue };
            let data = self.client.get_bytes(&format!("{base}/{}/$value", segment(id))).await?;
            files.push(FileAttachment {
                name: a["name"].as_str().unwrap_or("attachment").to_string(),
                content_type: a["contentType"].as_str().unwrap_or("application/octet-stream").to_string(),
                data,
            });
        }
        Ok(files)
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

    /// Graph has no "mark all read": list the unread messages (newest first,
    /// so the mail on screen goes first), then PATCH them a `$batch` of
    /// [`MAX_CONCURRENT`] at a time, paced to stay under Outlook's 10,000
    /// requests per 10 minutes, waiting out throttling as long as Graph asks.
    async fn mark_folder_read(&self, folder_id: &str, job: &dyn JobProgress) -> Result<()> {
        let mut ids: Vec<String> = Vec::new();
        // `$orderby` needs its property in `$filter`, first.
        let mut next = Some(url_with(
            &format!("/me/mailFolders/{}/messages", segment(folder_id)),
            &[
                ("$filter", "receivedDateTime ge 1900-01-01T00:00:00Z and isRead eq false"),
                ("$orderby", "receivedDateTime desc"),
                ("$select", "id"),
                ("$top", "1000"),
            ],
        ));
        while let Some(url) = next.take() {
            if job.stopped() {
                return Ok(());
            }
            let page: Page<serde_json::Value> = get(&self.client, &url, &[]).await?;
            ids.extend(page.value.iter().filter_map(|m| m["id"].as_str().map(String::from)));
            job.report(0, ids.len() as u32);
            next = page.next_link;
        }

        let total = ids.len() as u32;
        let mut pending: VecDeque<String> = ids.into();
        let (mut done, mut failed, mut throttled_rounds) = (0u32, 0u32, 0u32);
        let mut last_batch: Option<Instant> = None;
        while !pending.is_empty() {
            if let Some(at) = last_batch {
                tokio::time::sleep(MARK_READ_PACE.saturating_sub(at.elapsed())).await;
            }
            if job.stopped() {
                return Ok(());
            }
            last_batch = Some(Instant::now());
            let chunk: Vec<String> = pending.drain(..pending.len().min(MAX_CONCURRENT)).collect();
            let outcome = self.batch_mark_read(&chunk).await?;
            done += (chunk.len() - outcome.retry.len()) as u32;
            failed += outcome.failed;
            job.report(done, total);
            if outcome.retry.is_empty() {
                throttled_rounds = 0;
                continue;
            }
            throttled_rounds += 1;
            let left = pending.len() + outcome.retry.len();
            if throttled_rounds > MAX_THROTTLED_ROUNDS {
                return Err(anyhow!(MailError::Network(format!(
                    "Outlook is limiting requests right now, so {left} messages are still unread. Try again later."
                ))));
            }
            for id in outcome.retry.into_iter().rev() {
                pending.push_front(id);
            }
            let wait = outcome.retry_after.unwrap_or(1 << throttled_rounds.min(5)).min(60);
            tracing::debug!(wait, left, "mark all as read throttled; waiting");
            if !pause(job, Duration::from_secs(wait)).await {
                return Ok(());
            }
        }
        if failed > 0 {
            return Err(anyhow!("{failed} messages couldn't be marked as read"));
        }
        Ok(())
    }

    /// Immutable ids normally survive the move; the response says for sure.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>> {
        let moved = self
            .client
            .post(&format!("/me/messages/{}/move", segment(&msg.remote_id)), &json!({ "destinationId": to_folder_id }))
            .await?;
        Ok(moved.as_ref().and_then(|m| m["id"].as_str()).map(String::from))
    }

    /// Graph `reportMessage`: reports to Microsoft (and the organisation's
    /// reporting mailbox, if it has one), trains the account's filter and
    /// moves the message (junk to Junk Email, phishing wherever the
    /// organisation files it, not junk to the Inbox).  Where the action
    /// isn't available it's a plain move.
    async fn report_message(&self, msg: &MessageRef, kind: ReportKind, to_folder_id: &str) -> Result<Reported> {
        let action = match kind {
            ReportKind::Junk     => "junk",
            ReportKind::Phishing => "phish",
            ReportKind::NotJunk  => "notJunk",
        };
        let move_requested = msg.folder_id != to_folder_id;
        let url = format!("/me/messages/{}/reportMessage", segment(&msg.remote_id));
        let body = json!({ "IsMessageMoveRequested": move_requested, "ReportAction": action });
        let reported = match self.client.post(&url, &body).await {
            Ok(reported) => reported.unwrap_or_default(),
            Err(e) if GraphError::of(&e).is_some_and(|g| matches!(g.status, 400 | 404 | 405 | 501)) => {
                tracing::warn!(error = %format!("{e:#}"), "reportMessage unavailable; moving instead");
                let remote_id = match move_requested {
                    true => self.move_message(msg, to_folder_id).await?,
                    false => Some(msg.remote_id.clone()),
                };
                return Ok(Reported { folder_id: to_folder_id.to_string(), remote_id });
            }
            Err(e) => return Err(e),
        };
        let remote_id = reported["id"].as_str().unwrap_or(&msg.remote_id).to_string();
        // The returned message may show it before the move: ask where it is.
        let mut folder_id = reported["parentFolderId"].as_str().map(String::from);
        if move_requested && folder_id.as_deref().is_none_or(|f| f == msg.folder_id) {
            let url = url_with(&format!("/me/messages/{}", segment(&remote_id)), &[("$select", "parentFolderId")]);
            folder_id = match self.client.get_value(&url, &[]).await {
                Ok(v) => v["parentFolderId"].as_str().map(String::from),
                Err(e) => {
                    tracing::debug!(error = %format!("{e:#}"), "couldn't look up the reported message's folder");
                    None
                }
            };
        }
        Ok(Reported { folder_id: folder_id.unwrap_or_else(|| to_folder_id.to_string()), remote_id: Some(remote_id) })
    }

    /// The MIME source (`$value`).
    async fn fetch_raw(&self, msg: &MessageRef) -> Result<Vec<u8>> {
        self.client.get_bytes(&format!("/me/messages/{}/$value", segment(&msg.remote_id))).await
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

    /// Graph lets a category's colour change (not its name).  One that isn't
    /// there yet is created.
    async fn update_tag_definition(&self, tag: &TagDefinition) -> Result<()> {
        let page: Page<OutlookCategory> = get(&self.client, "/me/outlook/masterCategories", &[]).await?;
        match page.value.iter().find(|c| c.display_name.eq_ignore_ascii_case(&tag.name) && !c.id.is_empty()) {
            Some(c) => {
                let color = tag.color.as_deref().map_or("none", hex_to_preset);
                self.client.patch(&format!("/me/outlook/masterCategories/{}", segment(&c.id)), &json!({ "color": color })).await
            }
            None => self.create_tag_definition(tag).await,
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

    async fn meeting_invite(&self, msg: &MessageRef) -> Result<Option<tokushi_core::calendar::RemoteInvite>> {
        meeting_invite(&self.client, &msg.remote_id).await
    }

    /// Calendars share this client (and its request limit).
    fn calendar(&self) -> Option<Arc<dyn tokushi_core::calendar::CalendarProvider>> {
        Some(Arc::new(GraphCalendar::new(self.client.clone())))
    }

    fn can_schedule(&self) -> bool {
        true
    }

    /// The draft gets a send time (`PidTagDeferredSendTime`), read back to
    /// be sure: a draft sent without it would go at once.
    async fn prepare_scheduled(&self, msg: &OutgoingMessage, draft_remote_id: Option<&str>, at: &str) -> Result<String> {
        let mut existing = None;
        if let Some(id) = draft_remote_id {
            if self.update_draft(id, msg).await.map_err(send_error)? {
                self.attach_inline_images(id, &msg.inline_images).await;
                existing = Some(id.to_string());
            }
        }
        let (id, created) = match existing {
            Some(id) => (id, false),
            None => (self.create_draft(msg).await.map_err(send_error)?, true),
        };
        let url = format!("/me/messages/{}", segment(&id));
        let timed = async {
            self.client.patch(&url, &deferred_send_patch(at)).await.map_err(send_error)?;
            let expand = format!("singleValueExtendedProperties($filter=id eq '{DEFERRED_SEND_TIME}')");
            let check = self.client.get_value(&url_with(&url, &[("$select", "id"), ("$expand", &expand)]), &[]).await?;
            if !has_deferred_send(&check) {
                return Err(anyhow!(MailError::Invalid("Outlook didn't keep the send time".into())));
            }
            Ok(())
        }
        .await;
        if let Err(e) = timed {
            if created {
                if let Err(e) = self.client.delete(&url).await {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't remove a draft made for scheduling");
                }
            }
            return Err(e);
        }
        Ok(id)
    }

    async fn submit_scheduled(&self, remote_id: &str) -> Result<()> {
        self.send_draft(remote_id).await
    }

    /// By folder: Drafts (never submitted), Sent Items or gone (sent), else
    /// waiting (Outlook keeps it in the Outbox).
    async fn scheduled_state(&self, remote_id: &str) -> Result<ScheduledState> {
        let url = url_with(&format!("/me/messages/{}", segment(remote_id)), &[("$select", "parentFolderId")]);
        let message = match self.client.get_value(&url, &[]).await {
            Ok(v) => v,
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => return Ok(ScheduledState::Gone),
            Err(e) => return Err(e),
        };
        let Some(folder) = message["parentFolderId"].as_str() else { return Ok(ScheduledState::Gone) };
        Ok(match self.well_known().await?.get(folder).map(String::as_str) {
            Some("Drafts") => ScheduledState::Draft,
            Some("Sent") => ScheduledState::Gone,
            _ => ScheduledState::Waiting,
        })
    }

    /// Deleted unless it already went (it's in Sent Items, or gone).
    async fn unschedule(&self, remote_id: &str) -> Result<bool> {
        if self.scheduled_state(remote_id).await? == ScheduledState::Gone {
            return Ok(false);
        }
        match self.client.delete(&format!("/me/messages/{}", segment(remote_id))).await {
            Ok(()) => Ok(true),
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn sends_server_draft(&self) -> bool {
        true
    }

    async fn send(&self, msg: &OutgoingMessage, draft_remote_id: Option<&str>) -> Result<()> {
        // Send the server draft itself, so no stray copy stays in Drafts.
        if let Some(id) = draft_remote_id {
            if self.update_draft(id, msg).await.map_err(send_error)? {
                self.attach_inline_images(id, &msg.inline_images).await;
                return self.send_draft(id).await;
            }
        }
        if msg.in_reply_to.is_some() || !msg.attachments.is_empty() {
            // Replies go through createReply so Outlook threads them; files
            // are uploaded to a draft (large ones can't go in one request).
            let id = self.create_draft(msg).await.map_err(send_error)?;
            return self.send_draft(&id).await;
        }
        let mut message = outgoing_json(msg);
        if !msg.inline_images.is_empty() {
            message["attachments"] = msg.inline_images.iter().map(inline_attachment_json).collect();
        }
        self.client
            .post("/me/sendMail", &json!({ "message": message, "saveToSentItems": true }))
            .await
            .map(drop)
            .map_err(send_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_responses_sort_into_done_retry_and_failed() {
        let ids: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        let responses = [
            json!({ "id": "0", "status": 200 }),
            json!({ "id": "1", "status": 429, "headers": { "Retry-After": "7" } }),
            json!({ "id": "2", "status": 400 }),
            json!({ "id": "4", "status": 404 }),
            // "3" never answered
        ];
        let out = batch_outcome(&ids, &responses);
        assert_eq!(out.retry, ["b", "d"]);
        assert_eq!((out.failed, out.retry_after), (1, Some(7)));
    }

    #[test]
    fn lists_files_and_items_but_not_inline_images() {
        let file = json!({ "@odata.type": "#microsoft.graph.fileAttachment", "id": "A1", "name": "q.pdf",
                           "contentType": "application/pdf", "size": 2048, "isInline": false });
        let inline = json!({ "@odata.type": "#microsoft.graph.fileAttachment", "id": "A2", "name": "logo.png",
                             "contentType": "image/png", "size": 10, "isInline": true });
        let item = json!({ "@odata.type": "#microsoft.graph.itemAttachment", "id": "A3", "name": "Re: plans",
                           "contentType": null, "size": 900, "isInline": false });
        let link = json!({ "@odata.type": "#microsoft.graph.referenceAttachment", "id": "A4", "name": "doc" });
        let listed: Vec<MessageAttachment> = [file, inline, item, link].iter().filter_map(attachment_meta).collect();
        assert_eq!(listed.len(), 2);
        assert_eq!((listed[0].id.as_str(), listed[0].name.as_str(), listed[0].size), ("A1", "q.pdf", 2048));
        assert_eq!((listed[1].name.as_str(), listed[1].content_type.as_str()), ("Re: plans.eml", "message/rfc822"));
    }

    /// Answers with what Graph returned for a real meeting request and a
    /// plain email (2026-11-30), and records the URL asked for.
    struct Messages(std::sync::Mutex<Vec<String>>);

    #[async_trait]
    impl GraphGet for Messages {
        async fn get_value(&self, url: &str, _prefer: &[&str]) -> Result<serde_json::Value> {
            self.0.lock().unwrap().push(url.to_string());
            Ok(if url.contains("/me/messages/invite?") {
                json!({ "@odata.type": "#microsoft.graph.eventMessageRequest", "id": "invite",
                        "meetingMessageType": "meetingRequest", "event": { "id": "E1" } })
            } else {
                json!({ "id": "plain" })
            })
        }
    }

    #[tokio::test]
    async fn meeting_invite_selects_event_message_properties() {
        use tokushi_core::calendar::InviteKind;
        let api = Messages(Default::default());
        let invite = meeting_invite(&api, "invite").await.unwrap().unwrap();
        assert_eq!((invite.kind, invite.event_id.as_deref()), (InviteKind::Request, Some("E1")));
        assert!(meeting_invite(&api, "plain").await.unwrap().is_none());
        // Not a cast segment (`/me/messages/{id}/microsoft.graph.eventMessage`): Graph refuses it.
        let url = &api.0.lock().unwrap()[0];
        assert!(url.contains("/me/messages/invite?") && url.contains("microsoft.graph.eventMessage%2FmeetingMessageType"), "{url}");
    }
}
