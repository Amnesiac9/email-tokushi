//! Listing, creating, renaming, moving and deleting folders (mailboxes).
//!
//! Folder ids are the mailbox paths as the server spells them (modified
//! UTF-7); names are the decoded paths.  Each operation lists the mailboxes
//! first; `retry` (the connection dropped during the first attempt) lets it
//! accept what that attempt may already have done.

use anyhow::{anyhow, Context, Result};
use async_imap::types::NameAttribute;
use async_imap::Session;
use futures::StreamExt;
use tokushi_core::types::Folder;
use tokushi_core::MailError;

use crate::conn::{ImapSession, Stream};
use crate::parse::detect_special_use;
use crate::utf7;

/// One mailbox as LIST reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mailbox {
    pub path:        String,
    pub delimiter:   Option<String>,
    pub selectable:  bool,
    pub special_use: Option<String>,
}

async fn mailboxes<T: Stream>(session: &mut Session<T>) -> Result<Vec<Mailbox>> {
    // Propagate per-item errors: callers prune folders missing from this list,
    // so a silently truncated list would delete real folders from the cache.
    let names = session
        .list(Some(""), Some("*"))
        .await
        .context("LIST")?
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .context("LIST")?;
    Ok(names
        .iter()
        .map(|n| Mailbox {
            path:        n.name().to_string(),
            delimiter:   n.delimiter().map(str::to_string),
            selectable:  !n.attributes().iter().any(|a| matches!(a, NameAttribute::NoSelect)),
            special_use: detect_special_use(n.name(), n.delimiter(), n.attributes()),
        })
        .collect())
}

pub(crate) async fn list(session: &mut ImapSession) -> Result<Vec<Folder>> {
    Ok(mailboxes(session)
        .await?
        .into_iter()
        .map(|b| Folder {
            name: utf7::decode(&b.path),
            id: b.path,
            delimiter: b.delimiter,
            special_use: b.special_use,
            ..Default::default()
        })
        .collect())
}

/// The account's Sent folder, if it has one.
pub(crate) async fn sent<T: Stream>(session: &mut Session<T>) -> Result<Option<String>> {
    Ok(sent_path(&mailboxes(session).await?).map(str::to_string))
}

/// Create `name` under `parent` (top level when `None`); returns its path.
pub(crate) async fn create(session: &mut ImapSession, parent: Option<&str>, name: &str, retry: bool) -> Result<String> {
    let boxes = mailboxes(session).await?;
    let path = child_path(&boxes, parent, &segment(&boxes, name)?);
    match (exists(&boxes, &path), retry) {
        (false, _) => session.create(&path).await.context("CREATE")?,
        (true, true) => {} // made by the first attempt
        (true, false) => return Err(taken()),
    }
    subscribe(session, &path, true).await;
    Ok(path)
}

/// Rename `path` (its last part) to `name`; returns its new path.
pub(crate) async fn rename(session: &mut ImapSession, path: &str, name: &str, retry: bool) -> Result<String> {
    let boxes = mailboxes(session).await?;
    let to = child_path(&boxes, parent_of(&boxes, path), &segment(&boxes, name)?);
    relocate(session, &boxes, path, &to, retry).await?;
    Ok(to)
}

/// Move `path` under `parent` (top level when `None`); returns its new path.
pub(crate) async fn move_to(session: &mut ImapSession, path: &str, parent: Option<&str>, retry: bool) -> Result<String> {
    let boxes = mailboxes(session).await?;
    let leaf = match delimiter_of(&boxes, path) {
        Some(d) => path.rsplit_once(d).map_or(path, |(_, leaf)| leaf),
        None => path,
    };
    let to = child_path(&boxes, parent, leaf);
    relocate(session, &boxes, path, &to, retry).await?;
    Ok(to)
}

fn taken() -> anyhow::Error {
    anyhow!(MailError::Invalid("There's already a folder with that name there".into()))
}

/// Delete `path` and everything below it.  With `trash`, their mail is
/// moved there first, except on Gmail, where deleting a label leaves its
/// mail in All Mail.
pub(crate) async fn delete(session: &mut ImapSession, path: &str, trash: Option<&str>) -> Result<()> {
    let boxes = mailboxes(session).await?;
    let doomed = subtree(&boxes, path);
    if doomed.is_empty() {
        return Ok(()); // gone already
    }
    let caps = session.capabilities().await.context("CAPABILITY")?;
    let (gmail, can_move) = (caps.has_str("X-GM-EXT-1"), caps.has_str("MOVE"));
    if let Some(trash) = trash.filter(|_| !gmail) {
        for b in doomed.iter().filter(|b| b.selectable) {
            empty_into(session, &b.path, trash, can_move).await?;
        }
    }
    leave_selected(session).await?;
    for b in &doomed {
        if let Err(e) = session.delete(&b.path).await {
            // A placeholder parent (`\Noselect`) can vanish with its last child.
            if listed(session, &b.path).await? {
                return Err(e).with_context(|| format!("DELETE {}", b.path));
            }
        }
        subscribe(session, &b.path, false).await;
    }
    Ok(())
}

/// Rename `from` to `to` (subfolders follow), moving subscriptions along.
async fn relocate(session: &mut ImapSession, boxes: &[Mailbox], from: &str, to: &str, retry: bool) -> Result<()> {
    if from == to {
        return Ok(());
    }
    match (exists(boxes, from), exists(boxes, to)) {
        (false, true) if retry => {
            // Renamed by the first attempt; its subscriptions may not have moved.
            for b in subtree(boxes, to) {
                subscribe(session, &b.path, true).await;
            }
            return Ok(());
        }
        (false, _) => return Err(anyhow!(MailError::NotFound("The folder wasn't found on the server".into()))),
        (true, true) => return Err(taken()),
        (true, false) => {}
    }
    leave_selected(session).await?;
    session.rename(from, to).await.context("RENAME")?;
    // Other mail apps may show only subscribed folders.
    for b in subtree(boxes, from) {
        let moved = format!("{to}{}", &b.path[from.len()..]);
        subscribe(session, &b.path, false).await;
        subscribe(session, &moved, true).await;
    }
    Ok(())
}

/// Whether the server still lists `path`.
async fn listed(session: &mut ImapSession, path: &str) -> Result<bool> {
    let names = session.list(Some(""), Some(path)).await.context("LIST")?.collect::<Vec<_>>().await;
    let mut found = false;
    for name in names {
        found |= name.context("LIST")?.name() == path;
    }
    Ok(found)
}

/// Move all of a folder's mail (not only the synced window) to `dest`.
async fn empty_into(session: &mut ImapSession, folder: &str, dest: &str, can_move: bool) -> Result<()> {
    let mailbox = session.select(folder).await.context("SELECT")?;
    if mailbox.exists == 0 {
        return Ok(());
    }
    if can_move {
        session.uid_mv("1:*", dest).await.context("UID MOVE")?;
        return Ok(());
    }
    session.uid_copy("1:*", dest).await.context("UID COPY")?;
    let stored = session
        .uid_store("1:*", "+FLAGS.SILENT (\\Deleted)")
        .await
        .context("UID STORE")?
        .collect::<Vec<_>>()
        .await;
    for r in stored {
        r.context("UID STORE")?;
    }
    let _ = session.expunge().await.context("EXPUNGE")?.collect::<Vec<_>>().await;
    Ok(())
}

/// Switch the connection (reused between operations) to the Inbox, read
/// only, so the folder being renamed or deleted isn't the selected one:
/// some servers refuse that.  Unlike CLOSE, this expunges nothing.
async fn leave_selected(session: &mut ImapSession) -> Result<()> {
    session.examine("INBOX").await.context("EXAMINE")?;
    Ok(())
}

/// Best effort: a server without subscriptions still has the folder.
async fn subscribe(session: &mut ImapSession, path: &str, on: bool) {
    let result = if on { session.subscribe(path).await } else { session.unsubscribe(path).await };
    if let Err(e) = result {
        tracing::debug!(error = %e, path, on, "couldn't change the folder's subscription");
    }
}

// ── Paths ────────────────────────────────────────────────────────────────────

fn exists(boxes: &[Mailbox], path: &str) -> bool {
    boxes.iter().any(|b| b.path == path)
}

/// The hierarchy delimiter: the mailbox's own, else the Inbox's (servers use one).
fn delimiter_of<'a>(boxes: &'a [Mailbox], path: &str) -> Option<&'a str> {
    let own = boxes.iter().find(|b| b.path == path).and_then(|b| b.delimiter.as_deref());
    own.or_else(|| account_delimiter(boxes))
}

fn account_delimiter(boxes: &[Mailbox]) -> Option<&str> {
    let inbox = boxes.iter().find(|b| b.path.eq_ignore_ascii_case("INBOX"));
    inbox.and_then(|b| b.delimiter.as_deref()).or_else(|| boxes.iter().find_map(|b| b.delimiter.as_deref()))
}

/// Of several Sent folders the one the store uses: the least nested, then
/// the first by name.
fn sent_path(boxes: &[Mailbox]) -> Option<&str> {
    let depth = |b: &Mailbox| b.delimiter.as_deref().filter(|d| !d.is_empty()).map_or(0, |d| b.path.matches(d).count());
    boxes
        .iter()
        .filter(|b| b.special_use.as_deref() == Some("Sent"))
        .min_by_key(|b| (depth(b), utf7::decode(&b.path)))
        .map(|b| b.path.as_str())
}

fn parent_of<'a>(boxes: &[Mailbox], path: &'a str) -> Option<&'a str> {
    path.rsplit_once(delimiter_of(boxes, path)?).map(|(parent, _)| parent)
}

/// A typed name as one path segment on the wire.
fn segment(boxes: &[Mailbox], name: &str) -> Result<String> {
    if let Some(d) = account_delimiter(boxes).filter(|d| name.contains(*d)) {
        return Err(anyhow!(MailError::Invalid(format!("Folder names can't contain \"{d}\" on this server"))));
    }
    Ok(utf7::encode(name))
}

/// Path of `segment` under `parent`, or at the top of the user's folders.
fn child_path(boxes: &[Mailbox], parent: Option<&str>, segment: &str) -> String {
    match parent {
        Some(parent) => format!("{parent}{}{segment}", delimiter_of(boxes, parent).unwrap_or("/")),
        None => format!("{}{segment}", top_prefix(boxes)),
    }
}

/// Where top-level folders go: `INBOX.` on servers that keep every folder
/// under the Inbox (Courier, Cyrus), else the root.
fn top_prefix(boxes: &[Mailbox]) -> String {
    let Some(inbox) = boxes.iter().find(|b| b.path.eq_ignore_ascii_case("INBOX")) else { return String::new() };
    let Some(d) = inbox.delimiter.as_deref() else { return String::new() };
    let prefix = format!("{}{d}", inbox.path);
    let mut others = boxes.iter().filter(|b| b.path != inbox.path).peekable();
    if others.peek().is_some() && others.all(|b| b.path.starts_with(&prefix)) {
        prefix
    } else {
        String::new()
    }
}

/// `path` and the mailboxes below it, deepest first.
fn subtree<'a>(boxes: &'a [Mailbox], path: &str) -> Vec<&'a Mailbox> {
    let below = delimiter_of(boxes, path).map(|d| format!("{path}{d}"));
    let mut out: Vec<&Mailbox> = boxes
        .iter()
        .filter(|b| b.path == path || below.as_deref().is_some_and(|p| b.path.starts_with(p)))
        .collect();
    // A mailbox's path is longer than its parent's.
    out.sort_by_key(|b| std::cmp::Reverse(b.path.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mb(path: &str, delimiter: &str) -> Mailbox {
        Mailbox { path: path.into(), delimiter: Some(delimiter.into()), selectable: true, special_use: None }
    }

    fn dovecot() -> Vec<Mailbox> {
        ["INBOX", "Sent", "Trash", "Work", "Work/2024", "Work/2024/Q1", "Workshop"].map(|p| mb(p, "/")).to_vec()
    }

    #[test]
    fn new_folders_go_under_the_parent_or_at_the_top() {
        let boxes = dovecot();
        assert_eq!(child_path(&boxes, Some("Work"), "Clients"), "Work/Clients");
        assert_eq!(child_path(&boxes, None, "Clients"), "Clients");
        assert_eq!(segment(&boxes, "Entwürfe").unwrap(), "Entw&APw-rfe");
        assert!(segment(&boxes, "a/b").is_err(), "the delimiter would make it two folders");
    }

    #[test]
    fn servers_with_everything_under_the_inbox_get_the_prefix() {
        let courier = ["INBOX", "INBOX.Sent", "INBOX.Trash", "INBOX.Work"].map(|p| mb(p, ".")).to_vec();
        assert_eq!(top_prefix(&courier), "INBOX.");
        assert_eq!(child_path(&courier, None, "Clients"), "INBOX.Clients");
        assert_eq!(parent_of(&courier, "INBOX.Work"), Some("INBOX"));
        assert!(segment(&courier, "v1.2").is_err());

        assert_eq!(top_prefix(&dovecot()), "");
        assert_eq!(top_prefix(&[mb("INBOX", ".")]), "", "only an Inbox: nothing to go by");
    }

    #[test]
    fn of_several_sent_folders_the_least_nested_is_used() {
        let sent = |path: &str| Mailbox { special_use: Some("Sent".into()), ..mb(path, ".") };
        assert_eq!(sent_path(&[mb("INBOX", "."), sent("INBOX.Sent")]), Some("INBOX.Sent"));
        assert_eq!(sent_path(&[sent("INBOX.Sent"), sent("Sent Items"), sent("Sent")]), Some("Sent"));
        assert_eq!(sent_path(&dovecot()), None, "none marked as Sent");
    }

    #[test]
    fn subtree_is_deepest_first_and_stops_at_the_delimiter() {
        let boxes = dovecot();
        let paths: Vec<&str> = subtree(&boxes, "Work").iter().map(|b| b.path.as_str()).collect();
        assert_eq!(paths, ["Work/2024/Q1", "Work/2024", "Work"], "not Workshop");
        assert!(subtree(&boxes, "Gone").is_empty());
    }

    #[test]
    fn rename_and_move_targets() {
        let boxes = dovecot();
        assert_eq!(parent_of(&boxes, "Work/2024"), Some("Work"));
        assert_eq!(parent_of(&boxes, "Work"), None);
        let renamed = child_path(&boxes, parent_of(&boxes, "Work/2024"), &segment(&boxes, "Old").unwrap());
        assert_eq!(renamed, "Work/Old");
    }
}
