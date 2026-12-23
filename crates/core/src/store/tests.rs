use std::collections::HashMap;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlStr;

use super::*;
use crate::account::{preset_config, Account, AuthKind, ProviderKind};
use crate::provider::{FlagChange, RemoteMessage};
use crate::types::{
    DraftInput, Flags, Folder, FolderIdChange, FolderRef, MessageBody, MessageQuery, MessageSort, ResponseKind,
};

fn remote(id: &str, date: &str) -> RemoteMessage {
    RemoteMessage {
        remote_id: id.into(),
        subject: format!("msg {id}"),
        from_name: String::new(),
        from_address: String::new(),
        date: date.into(),
        flags: Flags::default(),
        has_attachments: false,
        preview: String::new(),
        internet_message_id: None,
        categories: None,
        conversation_id: None,
        to: None,
        cc: None,
    }
}

fn folder(id: &str) -> Folder {
    Folder { id: id.into(), name: id.into(), delimiter: Some("/".into()), special_use: None, unread_count: None, total_count: None, system: false }
}

async fn store_with_account() -> Store {
    let store = Store::in_memory().await.unwrap();
    store
        .insert_account(&Account {
            id: "a".into(),
            email: "a@example.com".into(),
            display_name: "A".into(),
            provider: ProviderKind::Imap,
            config: preset_config(ProviderKind::Imap),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    store
}

#[tokio::test]
async fn deferred_arrivals_only_include_still_unread_mail_in_that_inbox() {
    let store = store_with_account().await;
    let mail = ["1", "2", "3", "4"].map(|id| remote(id, "2026-12-02T12:00:00Z"));
    let rows = store.upsert_remote("a", "Inbox", &mail).await.unwrap();
    let ids = [rows[0].1, rows[0].1, rows[1].1, rows[2].1];
    store.update_remote_flags("a", "Inbox", &[("2".into(), Flags { read: true, ..Default::default() })]).await.unwrap();
    store.delete_message(rows[2].1).await.unwrap();
    let arrivals = store.unread_arrivals("a", "Inbox", &ids).await.unwrap();
    assert_eq!(arrivals.len(), 1);
    assert_eq!(arrivals[0].subject, "msg 1");
    assert!(store.unread_arrivals("a", "Archive", &ids).await.unwrap().is_empty());
    assert!(store.unread_arrivals("b", "Inbox", &ids).await.unwrap().is_empty());
}

#[tokio::test]
async fn migration_016_carries_old_data_over() {
    let options = SqliteConnectOptions::new().in_memory(true).foreign_keys(true);
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();
    let migrator = sqlx::migrate!("./migrations");
    let apply = |up_to: i64| {
        let pool = pool.clone();
        let sqls: Vec<SqlStr> = migrator
            .iter()
            .filter(|m| (up_to < 16 && m.version <= up_to) || (up_to >= 16 && m.version >= 16 && m.version <= up_to))
            .map(|m| m.sql.clone())
            .collect();
        async move {
            for sql in sqls {
                sqlx::raw_sql(sql).execute(&pool).await.unwrap();
            }
        }
    };
    apply(15).await;

    // Old-shape data, as written by the pre-016 app.
    sqlx::raw_sql(
        "INSERT INTO accounts (id, email, display_name) VALUES ('acc', 'me@corp.com', 'Me');
         INSERT INTO folders (account_id, name, delimiter, special_use) VALUES ('acc', 'Inbox', '/', 'Inbox');
         INSERT INTO messages (id, account_id, folder_name, uid, subject, date_received, is_read, is_flagged, body_html)
             VALUES (42, 'acc', 'Inbox', 7, 'Hello', '2026-01-01T00:00:00+00:00', 1, 1, '<p>hi</p>');
         INSERT INTO message_images (account_id, folder_name, uid, content_id, data_uri)
             VALUES ('acc', 'Inbox', 7, 'logo', 'data:image/png;base64,AA');
         INSERT INTO message_tags (account_id, folder_name, uid, tag, position)
             VALUES ('acc', 'Inbox', 7, 'work', 0), ('acc', 'Inbox', 99, 'orphan', 0);
         INSERT INTO sync_state (account_id, folder_name, last_uid, uid_validity, last_synced_at)
             VALUES ('acc', 'Inbox', 7, 1234, '2026-01-02T00:00:00Z');
         INSERT INTO drafts (id, account_id, reply_to_uid, folder_name, to_address, subject, body_text)
             VALUES ('d1', 'acc', 7, 'Inbox', 'x@y.z', 'Re: Hello', 'text');",
    )
    .execute(&pool)
    .await
    .unwrap();

    apply(99).await;
    let store = Store { pool, folder_locks: Default::default(), calendar_locks: Default::default() };

    let account = store.account("acc").await.unwrap().unwrap();
    assert_eq!(account.provider, ProviderKind::Outlook);
    assert_eq!(account.config.auth, AuthKind::Microsoft);
    assert_eq!(account.config.username, "me@corp.com");

    assert_eq!(store.folders("acc").await.unwrap()[0].id, "Inbox");

    let msg = store.message(42).await.unwrap().unwrap();
    assert_eq!(msg.remote_id, "7");
    assert_eq!(msg.summary.folder_id, "Inbox");
    assert!(msg.summary.is_read && msg.summary.is_flagged);
    assert_eq!(store.cached_body(42).await.unwrap().unwrap().html.as_deref(), Some("<p>hi</p>"));
    assert_eq!(store.images(42).await.unwrap()["logo"], "data:image/png;base64,AA");

    let tags = store.all_tags().await.unwrap();
    assert_eq!(tags.len(), 1, "tags for uncached messages are dropped");
    assert_eq!(tags[0].message_id, 42);

    let cursor = store.folder_cursor("acc", "Inbox").await.unwrap().unwrap();
    assert_eq!(cursor["uid_validity"], 1234);
    assert_eq!(cursor["last_uid"], 7);
    assert_eq!(store.last_synced_at("acc").await.unwrap().as_deref(), Some("2026-01-02T00:00:00Z"));

    let drafts = store.drafts("acc").await.unwrap();
    assert_eq!(drafts[0].reply_to_id, Some(42));
    assert_eq!(drafts[0].folder_id.as_deref(), Some("Inbox"));

    // Images and tags now cascade with their message.
    store.delete_message(42).await.unwrap();
    assert!(store.images(42).await.unwrap().is_empty());
    assert!(store.all_tags().await.unwrap().is_empty());
}

#[tokio::test]
async fn upsert_counts_new_and_preserves_bodies() {
    let store = store_with_account().await;
    let n = store
        .upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00"), remote("2", "2026-01-02T00:00:00+00:00")])
        .await
        .unwrap();
    assert_eq!(n.len(), 2);

    let list = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap();
    assert_eq!(list.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["msg 2", "msg 1"]);
    let id = list[1].id;
    store.cache_body(id, &MessageBody { html: Some("<b>x</b>".into()), text: None }, &HashMap::new()).await.unwrap();

    let mut updated = remote("1", "2026-01-01T00:00:00+00:00");
    updated.flags.read = true;
    assert!(store.upsert_remote("a", "INBOX", &[updated]).await.unwrap().is_empty(), "an update isn't new");
    assert!(store.message(id).await.unwrap().unwrap().summary.is_read);
    assert!(store.cached_body(id).await.unwrap().is_some(), "re-sync keeps the cached body");
}

#[tokio::test]
async fn remove_and_reset_cascade() {
    let store = store_with_account().await;
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;
    store.set_tags(id, &["t".into()]).await.unwrap();

    store.remove_remote("a", "INBOX", &["1".into()]).await.unwrap();
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 0);
    assert!(store.all_tags().await.unwrap().is_empty());

    store.upsert_remote("a", "INBOX", &[remote("2", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    store.set_folder_cursor("a", "INBOX", Some(&serde_json::json!({"x": 1})), "now").await.unwrap();
    store.reset_folder("a", "INBOX").await.unwrap();
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 0);
    assert!(store.folder_cursor("a", "INBOX").await.unwrap().is_none());
}

#[tokio::test]
async fn flag_changes_apply_locally() {
    let store = store_with_account().await;
    let mut m = remote("1", "2026-01-01T00:00:00+00:00");
    m.flags.flagged = true;
    store.upsert_remote("a", "INBOX", &[m]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;

    store.apply_flag_change(id, FlagChange::Completed(true)).await.unwrap();
    let s = store.message(id).await.unwrap().unwrap().summary;
    assert!(s.is_completed && !s.is_flagged, "completing clears the flag");

    store.apply_flag_change(id, FlagChange::Read(true)).await.unwrap();
    assert!(store.message(id).await.unwrap().unwrap().summary.is_read);
}

#[tokio::test]
async fn replace_folders_prunes_and_reports_changes() {
    let store = store_with_account().await;
    assert!(store.replace_folders("a", &[folder("INBOX"), folder("Old")]).await.unwrap());
    assert!(!store.replace_folders("a", &[folder("INBOX"), folder("Old")]).await.unwrap(), "no-op is not a change");
    store.upsert_remote("a", "Old", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();

    assert!(store.replace_folders("a", &[folder("INBOX"), folder("New")]).await.unwrap());
    let ids: Vec<_> = store.folders("a").await.unwrap().into_iter().map(|f| f.id).collect();
    assert_eq!(ids, ["INBOX", "New"]);
    assert_eq!(store.count_messages("a", "Old").await.unwrap(), 0);

    assert!(!store.replace_folders("a", &[]).await.unwrap(), "empty list is ignored");
    assert_eq!(store.folders("a").await.unwrap().len(), 2);
}

#[tokio::test]
async fn renamed_folders_keep_their_mail_cursor_and_drafts() {
    let store = store_with_account().await;
    let folders = ["INBOX", "Work", "Work/2024", "Workshop"].map(folder);
    store.replace_folders("a", &folders).await.unwrap();
    for f in ["Work", "Work/2024", "Workshop"] {
        store.upsert_remote("a", f, &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
        store.set_folder_cursor("a", f, Some(&serde_json::json!({ "f": f })), "2026-01-01T00:00:00Z").await.unwrap();
    }
    let draft = DraftInput {
        id: "d1".into(),
        account_id: "a".into(),
        reply_to_id: None,
        folder_id: Some("Work/2024".into()),
        to_address: String::new(),
        cc_address: String::new(),
        bcc_address: String::new(),
        subject: String::new(),
        body_html: None,
        body_text: String::new(),
        in_reply_to: None,
        is_html_capable: true,
    };
    store.upsert_draft(&draft).await.unwrap();
    // A stale copy of the new name, e.g. a folder deleted elsewhere.
    store.upsert_remote("a", "Jobs", &[remote("9", "2026-01-01T00:00:00+00:00")]).await.unwrap();

    let changes = [("Work", "Jobs"), ("Work/2024", "Jobs/2024")]
        .map(|(from, to)| FolderIdChange { from: from.into(), to: to.into() });
    store.remap_folder_ids("a", &changes).await.unwrap();

    let ids: Vec<_> = store.folders("a").await.unwrap().into_iter().map(|f| f.id).collect();
    assert_eq!(ids, ["INBOX", "Jobs", "Jobs/2024", "Workshop"]);
    assert_eq!(store.count_messages("a", "Jobs").await.unwrap(), 1, "the stale copy is gone");
    assert_eq!(store.count_messages("a", "Jobs/2024").await.unwrap(), 1);
    assert_eq!(store.count_messages("a", "Workshop").await.unwrap(), 1);
    assert_eq!(store.folder_cursor("a", "Jobs/2024").await.unwrap(), Some(serde_json::json!({ "f": "Work/2024" })));
    assert_eq!(store.drafts("a").await.unwrap()[0].folder_id.as_deref(), Some("Jobs/2024"));
}

#[tokio::test]
async fn mail_left_under_a_vanished_folder_id_is_dropped() {
    let store = store_with_account().await;
    store.replace_folders("a", &[folder("INBOX"), folder("New")]).await.unwrap();
    // A sync that was running during a rename writes under the old id.
    store.upsert_remote("a", "Old", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    store.set_folder_cursor("a", "Old", None, "2026-01-01T00:00:00Z").await.unwrap();

    store.replace_folders("a", &[folder("INBOX"), folder("New")]).await.unwrap();
    assert_eq!(store.count_messages("a", "Old").await.unwrap(), 0);
    assert_eq!(store.folder_cursor("a", "Old").await.unwrap(), None);
}

#[tokio::test]
async fn built_in_folders_are_marked() {
    let store = store_with_account().await;
    let special = |id: &str, use_: &str| Folder { special_use: Some(use_.into()), ..folder(id) };
    store
        .replace_folders(
            "a",
            &[
                folder("INBOX"),
                special("Archive", "Archive"),
                special("Projects/Archive 2023", "Archive"),
                // Sorts first, but the less nested one is the account's.
                special("Clients/Deleted", "Trash"),
                special("Trash", "Trash"),
                folder("[Gmail]"),
                folder("[Gmail]/All Mail"),
                folder("[Gmail]Notes"),
                folder("Work"),
            ],
        )
        .await
        .unwrap();
    let system: Vec<_> = store.folders("a").await.unwrap().into_iter().filter(|f| f.system).map(|f| f.id).collect();
    assert_eq!(system, ["Archive", "INBOX", "Trash", "[Gmail]", "[Gmail]/All Mail"]);
    let trash = store.folder_by_special_use("a", "Trash").await.unwrap().unwrap();
    assert_eq!(trash.id, "Trash");
}

#[tokio::test]
async fn prune_before_drops_old_mail_only() {
    let store = store_with_account().await;
    store
        .upsert_remote(
            "a",
            "INBOX",
            &[remote("old", "2025-01-01T00:00:00+00:00"), remote("new", "2026-06-01T00:00:00+00:00"), remote("odd", "not a date")],
        )
        .await
        .unwrap();
    let since = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    let pruned = store.prune_before("a", since).await.unwrap();
    assert_eq!(pruned, vec![PrunedFolder { folder_id: "INBOX".into(), removed: 1 }]);
    let left: Vec<_> = store.cached_flags("a", "INBOX").await.unwrap().into_iter().map(|(id, _)| id).collect();
    assert!(left.contains(&"new".to_string()) && left.contains(&"odd".to_string()) && left.len() == 2);
}

#[tokio::test]
async fn prune_keeps_mail_loaded_on_request_until_its_time() {
    let store = store_with_account().await;
    store
        .upsert_remote("a", "INBOX", &[remote("kept", "2025-01-01T00:00:00+00:00"), remote("due", "2025-01-02T00:00:00+00:00")])
        .await
        .unwrap();
    store.keep_until("a", "INBOX", &["kept".into()], "2999-01-01T00:00:00Z").await.unwrap();
    store.keep_until("a", "INBOX", &["due".into()], "2000-01-01T00:00:00Z").await.unwrap();
    assert_eq!(store.oldest_date("a", "INBOX").await.unwrap().as_deref(), Some("2025-01-01T00:00:00+00:00"));
    let pruned = store.prune_before("a", chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).await.unwrap();
    assert_eq!(pruned, vec![PrunedFolder { folder_id: "INBOX".into(), removed: 1 }]);
    let left: Vec<_> = store.cached_flags("a", "INBOX").await.unwrap().into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, ["kept"]);
}

#[tokio::test]
async fn listed_attachments_decide_has_attachments() {
    use crate::types::MessageAttachment;
    let store = store_with_account().await;
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;
    assert_eq!(store.cached_attachments(id).await.unwrap(), None);

    let file = MessageAttachment { id: "0".into(), name: "q.pdf".into(), content_type: "application/pdf".into(), size: 5 };
    assert!(store.set_attachments(id, std::slice::from_ref(&file)).await.unwrap(), "has_attachments changed");
    assert_eq!(store.cached_attachments(id).await.unwrap(), Some(vec![file]));

    // A later sync guessing otherwise doesn't override the listed files.
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    assert!(store.message(id).await.unwrap().unwrap().summary.has_attachments);

    store.clear_body_cache("a").await.unwrap();
    assert_eq!(store.cached_attachments(id).await.unwrap(), None);
}

#[tokio::test]
async fn folder_total_is_recorded() {
    let store = store_with_account().await;
    store.replace_folders("a", &[folder("INBOX")]).await.unwrap();
    assert_eq!(store.folders("a").await.unwrap()[0].total_count, None);
    assert!(store.set_folder_total("a", "INBOX", 1234).await.unwrap());
    assert!(!store.set_folder_total("a", "INBOX", 1234).await.unwrap(), "unchanged");
    assert_eq!(store.folders("a").await.unwrap()[0].total_count, Some(1234));
}

#[tokio::test]
async fn prefs_and_tags_round_trip() {
    let store = store_with_account().await;
    store.set_pref("settings", &serde_json::json!({"a": 1})).await.unwrap();
    store.set_pref("settings", &serde_json::json!({"a": 2})).await.unwrap();
    assert_eq!(store.prefs().await.unwrap()["settings"], serde_json::json!({"a": 2}));
    assert_eq!(store.pref("settings").await.unwrap(), Some(serde_json::json!({"a": 2})));
    assert_eq!(store.pref("missing").await.unwrap(), None);

    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;
    store.set_tags(id, &["b".into(), "a".into()]).await.unwrap();
    assert_eq!(store.all_tags().await.unwrap()[0].tags, ["b", "a"]);
}

/// Manual check against a copy of a real database:
/// `TOKUSHI_DB_COPY=/dir/with/tokushi.db cargo test -p tokushi-core real_db -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs TOKUSHI_DB_COPY"]
async fn real_db_copy_migrates() {
    let dir = std::env::var("TOKUSHI_DB_COPY").expect("TOKUSHI_DB_COPY");
    let store = Store::open(std::path::Path::new(&dir)).await.unwrap();
    for account in store.accounts().await.unwrap() {
        let folders = store.folders(&account.id).await.unwrap();
        let mut total = 0;
        for f in &folders {
            total += store.count_messages(&account.id, &f.id).await.unwrap();
        }
        println!(
            "account provider={:?} auth={:?} folders={} messages={} tags={} last_sync={:?}",
            account.provider, account.config.auth, folders.len(), total,
            store.all_tags().await.unwrap().len(), store.last_synced_at(&account.id).await.unwrap(),
        );
        for f in folders.iter().take(3) {
            println!("  folder {:?} cursor={:?}", f.id, store.folder_cursor(&account.id, &f.id).await.unwrap());
        }
    }
}

#[tokio::test]
async fn list_sorts_and_filters() {
    let store = store_with_account().await;
    let mut a = remote("1", "2026-01-01T00:00:00+00:00");
    a.from_name = "Zed".into();
    a.flags.read = true;
    let mut b = remote("2", "2026-01-02T00:00:00+00:00");
    b.from_name = "amy".into();
    b.flags.flagged = true;
    let mut c = remote("3", "2026-01-03T00:00:00+00:00");
    c.from_name = "Bob".into();
    c.flags.read = true;
    store.upsert_remote("a", "INBOX", &[a, b, c]).await.unwrap();

    async fn subjects(store: &Store, query: MessageQuery) -> Vec<String> {
        store.list_messages("a", "INBOX", query, 0, 10).await.unwrap().into_iter().map(|m| m.subject).collect()
    }
    let sorted = |sort| MessageQuery { sort, ..Default::default() };

    assert_eq!(subjects(&store, sorted(MessageSort::Newest)).await, ["msg 3", "msg 2", "msg 1"]);
    assert_eq!(subjects(&store, sorted(MessageSort::Oldest)).await, ["msg 1", "msg 2", "msg 3"]);
    assert_eq!(subjects(&store, sorted(MessageSort::Sender)).await, ["msg 2", "msg 3", "msg 1"]);
    let unread = MessageQuery { unread_only: true, ..Default::default() };
    assert_eq!(subjects(&store, unread).await, ["msg 2"]);
    let flagged = MessageQuery { flagged_only: true, ..Default::default() };
    assert_eq!(subjects(&store, flagged).await, ["msg 2"]);
}

#[tokio::test]
async fn server_categories_replace_tags_but_keep_local_order() {
    let store = store_with_account().await;
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;
    store.set_tags(id, &["b".into(), "a".into()]).await.unwrap();

    let tags = |store: Store| async move { store.message(id).await.unwrap().unwrap().summary.tags };

    // Providers without categories leave local tags alone.
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    assert_eq!(tags(store.clone()).await, ["b", "a"]);

    // Same set from the server in another order: local order kept.
    let mut m = remote("1", "2026-01-01T00:00:00+00:00");
    m.categories = Some(vec!["a".into(), "b".into()]);
    store.upsert_remote("a", "INBOX", &[m.clone()]).await.unwrap();
    assert_eq!(tags(store.clone()).await, ["b", "a"]);

    // Different set: the server wins.
    m.categories = Some(vec!["Refund".into()]);
    store.upsert_remote("a", "INBOX", &[m.clone()]).await.unwrap();
    assert_eq!(tags(store.clone()).await, ["Refund"]);
    assert_eq!(store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].tags, ["Refund"]);

    m.categories = Some(vec![]);
    store.upsert_remote("a", "INBOX", &[m]).await.unwrap();
    assert!(tags(store.clone()).await.is_empty());
}

#[tokio::test]
async fn move_local_keeps_id_and_replaces_synced_copy() {
    let store = store_with_account().await;
    store.upsert_remote("a", "INBOX", &[remote("x", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    // Trash sync already picked up the moved message.
    store.upsert_remote("a", "Trash", &[remote("x", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap()[0].id;
    store.set_tags(id, &["keep".into()]).await.unwrap();

    store.move_local(id, "Trash", "x").await.unwrap();

    assert!(store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap().is_empty());
    let trash = store.list_messages("a", "Trash", MessageQuery::default(), 0, 10).await.unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!((trash[0].id, trash[0].tags.clone()), (id, vec!["keep".to_string()]));
}

#[tokio::test]
async fn unread_count_follows_cache_between_server_counts() {
    let store = store_with_account().await;
    store.replace_folders("a", &[folder("INBOX")]).await.unwrap();
    let unread = |store: Store| async move { store.folders("a").await.unwrap()[0].unread_count };
    let mut m1 = remote("1", "2026-01-01T00:00:00+00:00");
    m1.flags.read = false;
    store.upsert_remote("a", "INBOX", &[m1, remote("2", "2026-01-02T00:00:00+00:00")]).await.unwrap();
    assert_eq!(unread(store.clone()).await, Some(2), "no server count yet: the cache's");

    // Server: 10 unread (8 outside the window).
    assert!(store.set_folder_unread("a", "INBOX", 10).await.unwrap());
    assert!(!store.set_folder_unread("a", "INBOX", 10).await.unwrap(), "unchanged");
    assert_eq!(unread(store.clone()).await, Some(10));

    // Read one locally; new unread mail arrives.
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap()[1].id;
    store.apply_flag_change(id, FlagChange::Read(true)).await.unwrap();
    store.upsert_remote("a", "INBOX", &[remote("3", "2026-01-03T00:00:00+00:00")]).await.unwrap();
    assert_eq!(unread(store.clone()).await, Some(10));
    store.upsert_remote("a", "INBOX", &[remote("4", "2026-01-04T00:00:00+00:00")]).await.unwrap();
    assert_eq!(unread(store.clone()).await, Some(11));
}

#[tokio::test]
async fn remote_tags_update_only_what_differs() {
    let store = store_with_account().await;
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00"), remote("2", "2026-01-02T00:00:00+00:00")]).await.unwrap();
    let list = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap();
    let (id2, id1) = (list[0].id, list[1].id);
    store.set_tags(id1, &["b".into(), "a".into()]).await.unwrap();

    let same = vec![("1".to_string(), vec!["a".to_string(), "b".to_string()]), ("2".to_string(), vec![])];
    assert!(!store.update_remote_tags("a", "INBOX", &same).await.unwrap(), "same sets: no change");

    let changed = vec![("2".to_string(), vec!["Work".to_string()]), ("gone".to_string(), vec!["x".to_string()])];
    assert!(store.update_remote_tags("a", "INBOX", &changed).await.unwrap());
    assert_eq!(store.message(id2).await.unwrap().unwrap().summary.tags, ["Work"]);
    assert_eq!(store.message(id1).await.unwrap().unwrap().summary.tags, ["b", "a"], "untouched, local order kept");
}

#[tokio::test]
async fn full_text_search_across_folders() {
    let store = store_with_account().await;
    let mut a = remote("1", "2026-01-01T00:00:00+00:00");
    a.subject = "Quarterly invoice".into();
    a.from_name = "Acme Billing".into();
    let mut b = remote("2", "2026-01-02T00:00:00+00:00");
    b.subject = "Lunch?".into();
    b.preview = "Café at noon, \"bring\" the invoices".into();
    let mut c = remote("3", "2026-01-03T00:00:00+00:00");
    c.subject = "Unrelated".into();
    store.upsert_remote("a", "INBOX", &[a, c]).await.unwrap();
    store.upsert_remote("a", "Archive", &[b]).await.unwrap();

    let find = |text: &'static str| {
        let store = store.clone();
        async move {
            store.search_messages("a", text, MessageQuery::default(), 50).await.unwrap()
                .into_iter().map(|m| m.subject).collect::<Vec<_>>()
        }
    };
    assert_eq!(find("invoice").await, ["Lunch?", "Quarterly invoice"], "prefix match, both folders, newest first");
    assert_eq!(find("acme inv").await, ["Quarterly invoice"], "all words required");
    assert_eq!(find("cafe").await, ["Lunch?"], "diacritics folded");
    assert_eq!(find("\"bring\" OR").await, ["Lunch?"], "a quoted phrase; a dangling OR is ignored");
    assert_eq!(find("invoice -acme").await, ["Lunch?"], "left out");
    assert_eq!(find("subject:invoice").await, ["Quarterly invoice"]);
    assert_eq!(find("inv*s").await, ["Lunch?"], "inner wildcard");
    assert!(find("   ").await.is_empty());

    // Index follows updates and deletes.
    let id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap()
        .into_iter().find(|m| m.subject == "Unrelated").unwrap().id;
    store.cache_body(id, &MessageBody { html: None, text: Some("the zebra report".into()) }, &HashMap::new()).await.unwrap();
    assert_eq!(find("zebra").await, ["Unrelated"]);
    store.delete_message(id).await.unwrap();
    assert!(find("zebra").await.is_empty());
}

#[tokio::test]
async fn pinned_messages_come_first_whatever_their_age() {
    let store = store_with_account().await;
    let mut old = remote("1", "2025-01-01T00:00:00+00:00");
    old.flags.pinned = true;
    store.upsert_remote("a", "INBOX", &[old, remote("2", "2026-01-02T00:00:00+00:00"), remote("3", "2026-01-03T00:00:00+00:00")]).await.unwrap();
    let first = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 1).await.unwrap();
    assert_eq!(first[0].subject, "msg 1");
    let rest = store.list_messages("a", "INBOX", MessageQuery::default(), 1, 10).await.unwrap();
    assert_eq!(rest.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["msg 3", "msg 2"]);
}

#[tokio::test]
async fn a_pinned_messages_conversation_comes_first_with_it() {
    let store = store_with_account().await;
    let in_thread = |id: &str, date: &str, pinned: bool| {
        let mut m = remote(id, date);
        m.conversation_id = Some("c1".into());
        m.flags.pinned = pinned;
        m
    };
    store
        .upsert_remote("a", "INBOX", &[
            in_thread("1", "2025-01-01T00:00:00+00:00", true),
            in_thread("2", "2025-01-02T00:00:00+00:00", false),
            remote("3", "2026-01-03T00:00:00+00:00"),
            remote("4", "2026-01-04T00:00:00+00:00"),
        ])
        .await
        .unwrap();
    // A page of two holds the pinned conversation, its newer reply included.
    let first = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 2).await.unwrap();
    assert_eq!(first.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["msg 2", "msg 1"]);
}

#[tokio::test]
async fn moving_a_draft_to_another_account_forgets_its_server_copy() {
    let store = store_with_account().await;
    store
        .insert_account(&Account {
            id: "b".into(),
            email: "b@x.y".into(),
            display_name: "B".into(),
            provider: ProviderKind::Imap,
            config: preset_config(ProviderKind::Imap),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    let mut d = DraftInput {
        id: "d1".into(),
        account_id: "a".into(),
        reply_to_id: None,
        folder_id: None,
        to_address: "x@y.z".into(),
        cc_address: String::new(),
        bcc_address: String::new(),
        subject: "hi".into(),
        body_html: None,
        body_text: "body".into(),
        in_reply_to: None,
        is_html_capable: true,
    };
    store.upsert_draft(&d).await.unwrap();
    store.set_draft_remote_id("d1", "R1").await.unwrap();
    store.upsert_draft(&d).await.unwrap();
    assert_eq!(store.draft_owner("d1").await.unwrap(), Some(("a".into(), Some("R1".into()))), "same account keeps it");

    d.account_id = "b".into();
    store.upsert_draft(&d).await.unwrap();
    assert_eq!(store.draft_owner("d1").await.unwrap(), Some(("b".into(), None)));
}

#[tokio::test]
async fn conversations_span_folders_but_not_trash() {
    let store = store_with_account().await;
    let special = |id: &str, use_: &str| Folder { special_use: Some(use_.into()), ..folder(id) };
    store
        .replace_folders("a", &[special("INBOX", "Inbox"), special("Sent", "Sent"), special("Trash", "Trash"), folder("All")])
        .await
        .unwrap();
    let in_thread = |id: &str, date: &str, mid: &str| RemoteMessage {
        internet_message_id: Some(mid.into()),
        conversation_id: Some("<root@x>".into()),
        ..remote(id, date)
    };
    store
        .upsert_remote("a", "INBOX", &[
            in_thread("1", "2026-01-01T00:00:00+00:00", "<root@x>"),
            in_thread("2", "2026-01-03T00:00:00+00:00", "<c@x>"),
            remote("3", "2026-01-04T00:00:00+00:00"),
        ])
        .await
        .unwrap();
    store.upsert_remote("a", "Sent", &[in_thread("s1", "2026-01-02T00:00:00+00:00", "<b@x>")]).await.unwrap();
    store.upsert_remote("a", "Trash", &[in_thread("t1", "2026-01-05T00:00:00+00:00", "<d@x>")]).await.unwrap();
    // A second copy of a message (Gmail "All Mail") counts once.
    store.upsert_remote("a", "All", &[in_thread("x", "2026-01-03T00:00:00+00:00", "<c@x>")]).await.unwrap();

    let thread = store.conversation("a", "<root@x>").await.unwrap();
    let folders: Vec<&str> = thread.iter().map(|m| m.folder_id.as_str()).collect();
    assert_eq!(folders, ["All", "INBOX", "Sent", "INBOX"], "newest first (ties: newest row), Trash left out");

    let list = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 50).await.unwrap();
    let counts: Vec<(Option<&str>, u32)> = list.iter().map(|m| (m.conversation_id.as_deref(), m.thread_count)).collect();
    assert_eq!(counts, [(None, 1), (Some("<root@x>"), 3), (Some("<root@x>"), 3)]);

    // A later sync without a conversation id keeps the cached one.
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    assert_eq!(store.conversation("a", "<root@x>").await.unwrap().len(), 4);
}

#[tokio::test]
async fn rows_know_your_reply_or_forward() {
    let store = store_with_account().await;
    let special = |id: &str, use_: &str| Folder { special_use: Some(use_.into()), ..folder(id) };
    store.replace_folders("a", &[special("INBOX", "Inbox"), special("Sent", "Sent")]).await.unwrap();
    let msg = |id: &str, date: &str, thread: &str, from: &str, subject: &str| RemoteMessage {
        internet_message_id: Some(format!("<{id}@x>")),
        conversation_id: Some(thread.into()),
        from_address: from.into(),
        subject: subject.into(),
        ..remote(id, date)
    };
    store
        .upsert_remote("a", "INBOX", &[
            // Replied to, then answered again: only the first has your reply after it.
            msg("q1", "2026-01-01T00:00:00+00:00", "t1", "b@example.com", "Question"),
            msg("q2", "2026-01-03T00:00:00+00:00", "t1", "b@example.com", "Re: Question"),
            // Forwarded.
            msg("f1", "2026-01-01T00:00:00+00:00", "t2", "c@example.com", "Report"),
            // Your own message in the Inbox (sent to yourself) isn't answered by you.
            msg("me", "2026-01-01T00:00:00+00:00", "t3", "A@Example.com", "Note"),
            msg("me2", "2026-01-02T00:00:00+00:00", "t3", "a@example.com", "Re: Note"),
        ])
        .await
        .unwrap();
    store
        .upsert_remote("a", "Sent", &[
            msg("r1", "2026-01-02T00:00:00+00:00", "t1", "a@example.com", "Re: Question"),
            msg("fw", "2026-01-02T00:00:00+00:00", "t2", "a@example.com", "  FW: Report"),
        ])
        .await
        .unwrap();

    let list = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 50).await.unwrap();
    let responses: HashMap<String, Option<ResponseKind>> =
        list.iter().map(|m| (m.subject.clone(), m.response.as_ref().map(|r| r.kind))).collect();
    assert_eq!(responses["Question"], Some(ResponseKind::Replied));
    assert_eq!(responses["Re: Question"], None);
    assert_eq!(responses["Report"], Some(ResponseKind::Forwarded));
    assert_eq!(responses["Note"], None);
    let q1 = list.iter().find(|m| m.subject == "Question").unwrap();
    assert_eq!(q1.response.as_ref().unwrap().date, "2026-01-02T00:00:00+00:00");
    assert_eq!(q1.thread_count, 3);
}

#[tokio::test]
async fn conversation_drafts_are_the_ones_saved_elsewhere() {
    let store = store_with_account().await;
    let special = |id: &str, use_: &str| Folder { special_use: Some(use_.into()), ..folder(id) };
    store.replace_folders("a", &[special("INBOX", "Inbox"), special("Drafts", "Drafts")]).await.unwrap();
    let in_thread = |id: &str, date: &str| RemoteMessage { conversation_id: Some("<root@x>".into()), ..remote(id, date) };
    store.upsert_remote("a", "INBOX", &[in_thread("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    store
        .upsert_remote("a", "Drafts", &[
            in_thread("phone", "2026-01-02T00:00:00+00:00"),
            in_thread("ours", "2026-01-03T00:00:00+00:00"),
            remote("other", "2026-01-04T00:00:00+00:00"),
        ])
        .await
        .unwrap();
    // "ours" is the server copy of a draft written here.
    store
        .upsert_draft(&DraftInput {
            id: "d1".into(),
            account_id: "a".into(),
            reply_to_id: None,
            folder_id: None,
            to_address: "x@y.z".into(),
            cc_address: String::new(),
            bcc_address: String::new(),
            subject: "hi".into(),
            body_html: None,
            body_text: "body".into(),
            in_reply_to: None,
            is_html_capable: true,
        })
        .await
        .unwrap();
    store.set_draft_remote_id("d1", "ours").await.unwrap();

    let drafts = store.conversation_drafts("a", "<root@x>").await.unwrap();
    let subjects: Vec<&str> = drafts.iter().map(|m| m.subject.as_str()).collect();
    assert_eq!(subjects, ["msg phone"]);
}

#[tokio::test]
async fn unified_lists_span_accounts() {
    let store = store_with_account().await;
    store
        .insert_account(&Account {
            id: "b".into(),
            email: "b@example.com".into(),
            display_name: "B".into(),
            provider: ProviderKind::Imap,
            config: preset_config(ProviderKind::Imap),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    store.upsert_remote("a", "INBOX", &[remote("1", "2026-01-01T00:00:00+00:00")]).await.unwrap();
    store.upsert_remote("a", "Archive", &[remote("2", "2026-01-05T00:00:00+00:00")]).await.unwrap();
    store.upsert_remote("b", "Inbox", &[remote("3", "2026-01-03T00:00:00+00:00")]).await.unwrap();

    let inboxes = [
        FolderRef { account_id: "a".into(), folder_id: "INBOX".into() },
        FolderRef { account_id: "b".into(), folder_id: "Inbox".into() },
    ];
    let list = store.list_folders_messages(&inboxes, MessageQuery::default(), 0, 50).await.unwrap();
    let got: Vec<(&str, &str)> = list.iter().map(|m| (m.account_id.as_str(), m.subject.as_str())).collect();
    assert_eq!(got, [("b", "msg 3"), ("a", "msg 1")], "newest first, other folders left out");
    assert!(store.list_folders_messages(&[], MessageQuery::default(), 0, 50).await.unwrap().is_empty());

    let hits = store.search_accounts(&["a".into(), "b".into()], "msg", MessageQuery::default(), 50).await.unwrap();
    assert_eq!(hits.len(), 3);
}

#[tokio::test]
async fn draft_attachments_round_trip_and_go_with_the_draft() {
    let store = store_with_account().await;
    let file = crate::provider::FileAttachment { name: "q.pdf".into(), content_type: "application/pdf".into(), data: vec![1, 2, 3] };
    // Attached before the draft is first saved.
    let att = store.add_draft_attachment("d9", &file).await.unwrap();
    assert_eq!((att.name.as_str(), att.size), ("q.pdf", 3));
    store
        .upsert_draft(&DraftInput {
            id: "d9".into(),
            account_id: "a".into(),
            reply_to_id: None,
            folder_id: None,
            to_address: "x@y.z".into(),
            cc_address: "c@y.z".into(),
            bcc_address: String::new(),
            subject: "hi".into(),
            body_html: None,
            body_text: String::new(),
            in_reply_to: None,
            is_html_capable: true,
        })
        .await
        .unwrap();
    let drafts = store.drafts("a").await.unwrap();
    assert_eq!(drafts[0].cc_address, "c@y.z");
    assert_eq!(drafts[0].attachments.len(), 1);
    assert_eq!(store.draft_files("d9").await.unwrap(), vec![file]);
    store.delete_draft("a", "d9").await.unwrap();
    assert!(store.draft_files("d9").await.unwrap().is_empty());
}

/// Upgrade a copy of a real database (`TOKUSHI_DB_COPY` = its folder):
/// `cargo test -p tokushi-core upgrades_a_copy -- --ignored`.
#[tokio::test]
#[ignore]
async fn upgrades_a_copy_of_a_real_database() {
    let dir = std::env::var("TOKUSHI_DB_COPY").expect("TOKUSHI_DB_COPY");
    let store = Store::open(std::path::Path::new(&dir)).await.unwrap();
    for a in store.accounts().await.unwrap() {
        println!("{} {:?} mail={} calendar={}", a.provider.as_str(), a.label, a.use_mail, a.use_calendar);
    }
}

#[tokio::test]
async fn an_address_can_be_added_once_per_kind_of_account() {
    let store = Store::in_memory().await.unwrap();
    let account = |id: &str, provider| Account {
        id: id.into(),
        email: "me@example.com".into(),
        display_name: "Me".into(),
        provider,
        config: preset_config(provider),
        label: None,
        use_mail: true,
        use_calendar: true,
    };
    store.insert_account(&account("zoho", ProviderKind::Zoho)).await.unwrap();
    store.insert_account(&account("ms", ProviderKind::Outlook)).await.unwrap();
    assert!(store.insert_account(&account("ms2", ProviderKind::Outlook)).await.is_err());
    assert_eq!(store.accounts_with_email("ME@example.com").await.unwrap().len(), 2);
    assert_eq!(store.account_by_email("me@example.com", ProviderKind::Outlook).await.unwrap().unwrap().id, "ms");

    let options = crate::account::AccountOptions { label: Some("  Teams ".into()), use_mail: false, use_calendar: true };
    store.set_account_options("ms", &options).await.unwrap();
    let ms = store.account("ms").await.unwrap().unwrap();
    assert_eq!((ms.label.as_deref(), ms.use_mail, ms.use_calendar), (Some("Teams"), false, true));
}

/// A new database is readable only by you (SQLite gives `-wal` and `-shm`
/// the database's mode), and one an earlier version left readable by others
/// is tightened when opened.
#[cfg(unix)]
#[tokio::test]
async fn database_is_private() {
    use std::os::unix::fs::PermissionsExt;
    const FILES: [&str; 3] = ["tokushi.db", "tokushi.db-wal", "tokushi.db-shm"];
    let dir = std::env::temp_dir().join(format!("tokushi-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mode = |f: &str| std::fs::metadata(dir.join(f)).unwrap().permissions().mode() & 0o777;

    let first = Store::open(&dir).await.unwrap();
    first
        .insert_account(&Account {
            id: "a".into(),
            email: "a@example.com".into(),
            display_name: "A".into(),
            provider: ProviderKind::Imap,
            config: preset_config(ProviderKind::Imap),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    for f in FILES {
        assert_eq!(mode(f), 0o600, "{f}");
    }

    for f in FILES {
        std::fs::set_permissions(dir.join(f), std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let second = Store::open(&dir).await.unwrap();
    assert_eq!(second.accounts().await.unwrap().len(), 1);
    for f in FILES {
        assert_eq!(mode(f), 0o600, "{f}");
    }
    first.pool.close().await;
    second.pool.close().await;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test]
async fn search_box_properties_close_matches_and_hits() {
    use crate::types::{MessageAttachment, SearchHitKind, SearchRequest};
    let store = store_with_account().await;
    let mut a = remote("1", "2026-01-01T00:00:00+00:00");
    a.subject = "Logo proofs".into();
    a.from_name = "John Smith".into();
    a.from_address = "john@marsbytes.example".into();
    let mut b = remote("2", "2026-01-02T00:00:00+00:00");
    b.subject = "Re: Logo proofs".into();
    b.from_address = "a@example.com".into();
    b.to = Some("John Smith <john@marsbytes.example>, bob@x.example".into());
    let mut c = remote("3", "2026-01-03T00:00:00+00:00");
    c.subject = "From his other address".into();
    c.from_name = "John Smith".into();
    c.from_address = "jsmith@home.example".into();
    c.has_attachments = true;
    let mut d = remote("4", "2026-01-04T00:00:00+00:00");
    d.subject = "Unrelated".into();
    d.from_address = "bigjohn@marsbytes.example".into();
    store.upsert_remote("a", "INBOX", &[a, c, d]).await.unwrap();
    store.upsert_remote("a", "Sent", &[b]).await.unwrap();
    let id_of = |subject: &'static str| {
        let store = store.clone();
        async move {
            store.search_messages("a", "", MessageQuery::default(), 50).await.unwrap();
            let all = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 50).await.unwrap();
            all.into_iter().find(|m| m.subject == subject).map(|m| m.id).unwrap()
        }
    };
    let c_id = id_of("From his other address").await;
    store.set_attachments(c_id, &[MessageAttachment { id: "0".into(), name: "Quarterly report.pdf".into(), content_type: "application/pdf".into(), size: 10 }]).await.unwrap();
    store.cache_body(c_id, &MessageBody { html: None, text: Some(format!("{} the zebra budget is here", "word ".repeat(40))) }, &HashMap::new()).await.unwrap();

    let search = |text: &'static str, attachments_only: bool| {
        let store = store.clone();
        async move {
            store.search_mail(&SearchRequest {
                account_ids: vec!["a".into()], folder: None, text: text.into(), query: MessageQuery::default(),
                attachments_only, limit: 50,
            }).await.unwrap()
        }
    };
    let subjects = |list: &[crate::types::MessageSummary]| list.iter().map(|m| m.subject.clone()).collect::<Vec<_>>();

    let r = search("FROM:John@MarsBytes.example", false).await;
    assert_eq!(subjects(&r.messages), ["Logo proofs"], "that exact address only");
    assert_eq!(subjects(&r.related), ["From his other address", "Re: Logo proofs"], "same name, mail to them");

    let r = search("from:john@marsb", false).await;
    assert_eq!(subjects(&r.messages), ["Logo proofs"], "start of an address");
    let r = search("from:*@marsbytes.example", false).await;
    assert_eq!(subjects(&r.messages), ["Unrelated", "Logo proofs"]);

    let r = search("to:john@marsbytes.example", false).await;
    assert_eq!(subjects(&r.messages), ["Re: Logo proofs"]);
    let hit = r.hits.iter().find(|h| h.message_id == r.messages[0].id).unwrap();
    assert_eq!((hit.kind, hit.text.as_str()), (SearchHitKind::To, "John Smith <john@marsbytes.example>"));

    let r = search("zebra", false).await;
    assert_eq!(subjects(&r.messages), ["From his other address"]);
    assert_eq!(r.hits[0].kind, SearchHitKind::Body);
    assert!(r.hits[0].text.starts_with('…') && r.hits[0].text.contains("zebra budget"), "{}", r.hits[0].text);

    let r = search("quarterly", true).await;
    assert_eq!(subjects(&r.messages), ["From his other address"], "file names count on the Attachments tab");
    assert_eq!(r.hits[0].attachments, ["Quarterly report.pdf"]);
    assert!(search("quarterly", false).await.messages.is_empty());
    assert_eq!(subjects(&search("attachment:report has:attachment", false).await.messages), ["From his other address"]);
    // Dates are local (covered with a fixed zone in `search::tests`).
    assert_eq!(search("before:2027-01-01", false).await.messages.len(), 4);
    assert!(search("after:2027-01-01", false).await.messages.is_empty());

    let people = store.search_people(&["john".into()], 10).await.unwrap();
    let addresses: Vec<&str> = people.iter().map(|p| p.address.as_str()).collect();
    assert_eq!(addresses[0], "john@marsbytes.example", "most mailed first: {addresses:?}");
    assert!(addresses.contains(&"bigjohn@marsbytes.example"));
}
