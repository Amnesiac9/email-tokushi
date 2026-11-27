# Tokushi architecture plan

Living plan for decoupling the backend and adding providers. Update the
**Status** column as work lands. Each phase should leave the app working.

## Goals and constraints

- **Providers:** Outlook / Microsoft 365 uses **Microsoft Graph**. Gmail, Zoho
  and any other mailbox use **IMAP + SMTP**.
- **Distribution:** internal for now, possibly public open source later. Avoid
  anything that blocks that (no secrets in the repo beyond public OAuth client IDs).
- **Platforms:** Linux desktop (Tauri) now. Web or mobile may follow, so the core
  must not depend on Tauri, and the frontend must talk to an interface that an
  HTTP/WebSocket backend could implement later.
- **Workflow:** commit directly to `main` while stabilising; PRs come later.

## Target architecture

```
Cargo.toml            workspace
crates/core           tokushi-core: no Tauri. Domain types, SQLite store and
                      migrations, sync engine, MailService facade, and the
                      MailProvider / SyncSink / EventSink / SecretStore traits
crates/imap           tokushi-imap: ImapProvider (async-imap + lettre SMTP +
                      MIME parsing), per-account connection pool
crates/auth           tokushi-auth: OAuth (Microsoft; Google later), keyring
                      SecretStore, credential providers (OAuth token / password)
crates/graph          tokushi-graph (phase 5): GraphProvider for Outlook
src-tauri             thin shell: commands that call MailService, event bridge,
                      deep links, tauri-specta export
src/lib/api           MailBackend: generated bindings (bindings.ts) wrapped so
                      calls throw ApiError; the only module that knows about Tauri
```

### Key design points

- **Identity.** Messages have a local integer `id` (what the UI uses) plus a
  provider `remote_id` (IMAP: UID; Graph: immutable message id), scoped to a
  folder. Folders are identified by a provider `id` string (IMAP: mailbox
  path; Graph: folder id) and have a display `name`.
- **Sync contract.** The engine calls `provider.sync_folder(folder, cursor,
  window, sink)`. The cursor is an opaque JSON value owned by the provider
  (IMAP: UIDVALIDITY, last UID and the window start it covers; Graph: delta
  link). Providers push results into the `SyncSink` in batches, so the UI can
  show mail as it arrives along with progress (`done / total`).
- **Sync window.** Per-account lookback (1 month to all). Messages older than
  the window are pruned locally. Growing the window back-fills.
- **Events.** Core emits `CoreEvent`s through an `EventSink`. The Tauri shell
  forwards them on one channel (`core://event`). An HTTP backend would forward
  the same JSON over WebSocket/SSE.
- **Errors.** Commands return `ApiError { kind, message }` where `kind` is one
  of `auth` (re-authentication needed), `network`, `not_found`, `invalid` or
  `other`, so the UI can react without string-matching.
- **Tags** are local (SQLite) for now, keyed by message id. Long term they
  should map to server-side Outlook categories (Graph) and IMAP keywords.

## Phases

| # | Phase | Status |
|---|---|---|
| 0 | Reliability fixes (IMAP pool, read state, reconcile, UTC dates, prefs in SQLite, rustls, tracing, tests) | ✅ Done 2026-11-26 |
| 1 | Cargo workspace; extract `core`, `imap`, `auth` crates; `src-tauri` becomes a thin shell | ✅ Done 2026-11-26 |
| 2 | Provider-neutral data model (message `id`/`remote_id`, folder `id`, opaque sync cursors, FK-cascading images/tags) | ✅ Done 2026-11-26 |
| 3 | `MailProvider` trait; ImapProvider with configurable servers and OAuth or password auth; batched sync with progress; sync window prune/back-fill; delete (move to Trash) | ✅ Done 2026-11-26 |
| 4 | tauri-specta bindings; `src/lib/api` MailBackend layer; typed `ApiError` | ✅ Done 2026-11-26 |
| UI | Add-account modal (Outlook / Gmail / Zoho / Other IMAP, advanced server settings, sync window); initial-sync progress with mail appearing as it loads; delete button and Delete key | ✅ Done 2026-11-26 |
| UI 2 | Light theme (System / Light / Dark) and email theme; list sort and filter (`MessageQuery`); collapsible date groups (Today, Yesterday, This week, …); list timestamps with times; delete strip on list items; deleted messages no longer reappear while the move is in flight | ✅ Done 2026-11-27 |
| 5 | Microsoft Graph provider for Outlook | ⏳ In progress |
| 6 | Gmail and Zoho OAuth (currently app passwords) | Later |
| 7 | Push sync (IMAP IDLE, Graph change notifications) | Later |

The detailed record of what phases 1–4 delivered is in **Delivered** at the
end. Phase 5 onward is below.

## Phase 5: Microsoft Graph provider (next session)

Goal: Outlook accounts sync and act through Graph instead of IMAP/SMTP. Other
providers are unchanged.

1. **Crate.** Add `crates/graph` (`tokushi-graph`) implementing
   `tokushi_core::provider::MailProvider`. Use `reqwest` (already rustls) and a
   shared `Client`. Send `Prefer: IdType="ImmutableId"` on every request so
   message ids survive moves.
2. **Auth.** `tokushi_auth::microsoft` already obtains Graph tokens from the
   stored refresh token (`graph_token()`). Request `Mail.ReadWrite`,
   `Mail.Send`, `MailboxSettings.Read`, `offline_access`, `openid`, `profile`,
   `email` at sign-in. Drop the IMAP/SMTP scopes once nothing uses them.
3. **Folders.** `GET /me/mailFolders?includeHiddenFolders=false` recursively
   via `childFolders`. Folder `id` = Graph id; `name` = path joined with `/`;
   map `wellKnownName` (inbox, sentitems, drafts, deleteditems, junkemail,
   archive) to `special_use` (Inbox, Sent, Drafts, Trash, Junk, Archive).
   Consider adding `total_count` / `unread_count` to the `Folder` DTO (and
   the `folders` table) from `totalItemCount` / `unreadItemCount`.
4. **Sync.** `GET /me/mailFolders/{id}/messages/delta` with `$select` of the
   fields in `RemoteMessage` and a `receivedDateTime ge {window start}` filter
   on the initial round. Page through `@odata.nextLink`, calling
   `sink.upsert` per page and `sink.progress(done, total)` with `total` from
   the folder's `totalItemCount`. Store `@odata.deltaLink` as the cursor.
   `@removed` entries → `sink.remove`. Handle `410 Gone` (expired delta) by
   resetting the cursor and calling `sink.reset()`.
5. **Flags.** `PATCH /me/messages/{id}`: `isRead`; `flag.flagStatus`
   (`notFlagged` / `flagged` / `complete`). Pinned has no Graph v1.0
   equivalent; keep it local-only for Graph accounts (document it in the UI).
6. **Body.** `GET /me/messages/{id}?$select=body,hasAttachments` with
   `Prefer: outlook.body-content-type="html"`; inline images from
   `/attachments?$filter=isInline eq true` → `cid` map (same shape the IMAP
   provider returns).
7. **Delete/move.** `POST /me/messages/{id}/move` with `destinationId`
   (`deleteditems` for delete); permanent delete = `DELETE /me/messages/{id}`
   when already in Deleted Items.
8. **Send/drafts.** `POST /me/sendMail` (saves to Sent automatically). Drafts:
   `POST /me/messages` then `PATCH` on later saves; keep the Graph draft id in
   the local `drafts` row (add a `remote_id` column).
9. **Remove the Outlook IMAP path.** Delete `src-tauri/src/graph_flags.rs`
   (the temporary Graph "mark complete" side-write) and switch the Outlook
   preset in `tokushi_core::account::ProviderKind::Outlook` to Graph in the
   shell's provider factory (`src-tauri/src/providers.rs`).
10. **Migration of existing Outlook accounts.** Their cached messages are keyed
    by IMAP UID. On first Graph sync, detect `cursor` without `delta_link` and
    call `sink.reset()` per folder (a full re-sync within the window). Tags on
    those messages will be lost; acceptable at this stage.
11. **Tests.** Unit-test JSON → `RemoteMessage` mapping and delta paging with
    canned responses (no network).

Throttling: honour `429` / `503` `Retry-After`. Batch flag writes later via
`/$batch` if needed.

## Later

- **Gmail OAuth (phase 6).** Needs a Google Cloud OAuth client. Gmail mail
  scopes are "restricted": public use requires Google verification plus an
  annual security assessment. Unverified apps in "Testing" mode get refresh
  tokens that expire after 7 days for users outside a Workspace org. Until
  then Gmail uses an app password (requires 2-Step Verification). Consider the
  Gmail IMAP extensions (`X-GM-MSGID`, `X-GM-LABELS`) to dedupe messages that
  appear in several label folders.
- **Zoho OAuth.** Zoho Mail currently uses an app password. Org accounts use
  `imappro.zoho.<region>` / `smtppro.zoho.<region>`; the preset defaults to
  `.com` and is editable under Advanced.
- **Push.** IMAP IDLE on Inbox for "instant" mode; Graph change notifications
  need a public endpoint, so keep delta polling on desktop.
- **Load older on demand.** "Show older messages from server" beyond the sync
  window (fetch, don't persist past the next prune).
- **Search.** SQLite FTS5 over subject, sender and body cache; server search
  fallback (IMAP SEARCH / Graph `$search`).
- **HTTP backend.** Axum server exposing `MailService` with the same command
  names and JSON shapes as the Tauri commands, plus a WebSocket for
  `CoreEvent`s; add `src/lib/api/http.ts` implementing `MailBackend`.
- **Server-side tags.** Map tags to Outlook categories (Graph) and IMAP
  keywords.

## Conventions

- Run `cargo test --workspace` and `npm run check` before committing.
- After changing any command or DTO, run the app once in dev (or
  `cargo test -p tokushi export_bindings`) to regenerate
  `src/lib/api/bindings.ts`, and commit the result.
- New migrations go in `crates/core/migrations/` with the next number. Never
  edit an applied migration (sqlx checksums them).

## Delivered (phases 1–4 and UI)

Where things live now:

| Concern | Location |
|---|---|
| Domain types / DTOs (exported to TS) | `crates/core/src/types.rs`, `account.rs`, `events.rs`, `error.rs` |
| Provider contract | `crates/core/src/provider.rs` (`MailProvider`, `SyncSink`, `CredentialSource`) |
| Store + migrations | `crates/core/src/store/`, `crates/core/migrations/` |
| Sync engine | `crates/core/src/sync/` (engine per account, `StoreSink`, status board) |
| Facade the shell calls | `crates/core/src/service.rs` (`MailService`, `ProviderFactory`) |
| IMAP/SMTP provider | `crates/imap/src/` (`provider.rs`, `sync.rs`, `pool.rs`, `conn.rs`, `smtp.rs`, `parse.rs`) |
| OAuth + keyring | `crates/auth/src/` (`microsoft.rs`, `password.rs`, `keyring_store.rs`) |
| Tauri commands | `src-tauri/src/commands.rs` (registered in `lib.rs::specta()`) |
| Provider selection | `src-tauri/src/providers.rs` |
| Browser sign-in + deep links | `src-tauri/src/oauth.rs` |
| Frontend API | `src/lib/api/index.ts` (+ generated `bindings.ts`) |
| Add-account dialog | `src/lib/components/accounts/AddAccountModal.svelte` |

Behaviour worth knowing:

- **Message lists read only the local cache.** Opening a folder calls
  `sync_now(account, folder)`, which jumps that folder to the front of the
  sync queue; results arrive as `folder_changed` events and the list
  re-reads the cache (`messageStore.refresh`).
- **Initial sync** fetches newest-first in batches of 100 and emits progress
  (`SyncStatus.progress`), shown in the message-list header.
- **Sync window**: changing it restarts the account's engine; the cycle prunes
  mail older than the window and IMAP back-fills when the window grows (the
  cursor records the window it covers).
- **Delete** moves to the account's Trash folder (`special_use = Trash`), or
  deletes permanently when already in Trash. IMAP uses `MOVE` when available,
  else `COPY` + `\Deleted` + `UID EXPUNGE`.
- **Password accounts** (Gmail, Zoho, other IMAP) are verified (IMAP login +
  SMTP auth) before they're saved; the password lives in the keyring under
  `<account id>:password`.
- **IMAP connections**: one for UI actions and one for background sync per
  account. Leases discard a connection if an operation fails mid-stream or is
  cancelled. Unsolicited server responses are drained continuously (async-imap
  blocks the connection once 100 are queued).
- **Outlook "mark complete"** is also written via Graph (`graph_flags.rs`);
  delete that in phase 5.

Tests: `cargo test --workspace` covers the store (including migration 016 on
old-shape data), the sync engine with a fake provider, IMAP sync helpers,
pool error handling, SMTP message building, and auth token handling. There is
also an ignored test to check migrations against a copy of a real database:
`TOKUSHI_DB_COPY=/dir/with/db cargo test -p tokushi-core real_db -- --ignored --nocapture`.

Known gaps:

- No UI for "show older messages from server" beyond the sync window.
- `has_attachments` is always false for IMAP (needs `BODYSTRUCTURE`).
- Tags are lost when a message moves folders (keyed by local id).
- Drafts are appended without the `\Draft` flag (async-imap 0.9 `APPEND` has no flags argument).
