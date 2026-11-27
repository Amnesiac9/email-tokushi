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
crates/graph          tokushi-graph: GraphProvider for Outlook (delta sync,
                      flags, bodies, moves, drafts, send)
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
| 5b | Outlook pins and categories sync both ways (server wins); Ctrl+Z / Undo for deletes and read changes; multi-select | ✅ Done 2026-11-27 |
| 5c | Folder unread counts; Outlook Inbox checked every minute; IMAP keyword tags (Gmail / Zoho); full-text search (local FTS5 + Graph `$search`) | ✅ Done 2026-11-27 |
| UI 2 | Light theme (System / Light / Dark) and email theme; list sort and filter (`MessageQuery`); collapsible date groups (Today, Yesterday, This week, …); list timestamps with times; delete strip on list items; deleted messages no longer reappear while the move is in flight | ✅ Done 2026-11-27 |
| 5 | Microsoft Graph provider for Outlook | ✅ Done 2026-11-27 (not yet tested against a live mailbox) |
| 6 | Gmail and Zoho OAuth (currently app passwords) | Later |
| 7 | Push sync (IMAP IDLE, Graph change notifications) | Later |

The detailed record of what was delivered is in **Delivered** at the end.

## Phase 5 follow-ups

- **Live test.** Phase 5 is covered by unit tests with canned responses only.
  Check against a real mailbox: first sync after the switch (old IMAP
  folders are replaced by Graph folders and re-downloaded), flags, delete,
  inline images, drafts, replies and new mail.
- **Sign in again once more** (Settings → account → Sign in again) to grant
  `MailboxSettings.ReadWrite` (Outlook category list and colours). Until
  then refresh falls back to the scopes already granted: categories still
  sync on messages, but colours come from Tokushi and new tags aren't added
  to Outlook's category list.
- Folder counts: add `total_count` / `unread_count` to `Folder` from
  `totalItemCount` / `unreadItemCount`.
- Batch flag writes through `/$batch` if bulk actions arrive.

## Later

- **IMAP drafts on send.** IMAP leaves the server copy of a sent draft in
  Drafts (Graph sends the draft itself). Delete it by `X-Draft-Id` after
  sending.
- **FOLLOW-UP: Sign in with Google for Gmail** (user asked 2026-11-27).
  Needs a Google Cloud OAuth client (Desktop app type) created in the
  user's own Google account, publishing status "In production" (Testing
  mode refresh tokens expire after 7 days; unverified apps show a warning
  and are capped at 100 users). Google requires a loopback redirect
  (`http://127.0.0.1:<port>`), not `tokushi://`, so this goes with the
  item below. Scope `https://mail.google.com/` for IMAP/SMTP XOAUTH2.
- **Loopback sign-in redirect for Microsoft.** Receive the code on
  `http://localhost:<port>` and show "Signed in, you can close this tab"
  instead of leaving the consent page up. Requires `http://localhost`
  under Authentication → Mobile and desktop applications in the Azure app
  registration first (switching before that breaks sign-in).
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
- **IMAP server search.** Search is local (FTS5) for IMAP accounts; Graph
  also asks the server. IMAP could run `UID SEARCH TEXT` on Inbox/Archive.
- **Gmail labels.** IMAP keywords work on Gmail but aren't Gmail labels;
  `X-GM-LABELS` would make tags show up in Gmail.
- **HTTP backend.** Axum server exposing `MailService` with the same command
  names and JSON shapes as the Tauri commands, plus a WebSocket for
  `CoreEvent`s; add `src/lib/api/http.ts` implementing `MailBackend`.

## Conventions

- Run `cargo test --workspace` and `npm run check` before committing.
- After changing any command or DTO, run the app once in dev (or
  `cargo test -p tokushi export_bindings`) to regenerate
  `src/lib/api/bindings.ts`, and commit the result.
- New migrations go in `crates/core/migrations/` with the next number. Never
  edit an applied migration (sqlx checksums them).

## Delivered (phases 1–5 and UI)

Where things live now:

| Concern | Location |
|---|---|
| Domain types / DTOs (exported to TS) | `crates/core/src/types.rs`, `account.rs`, `events.rs`, `error.rs` |
| Provider contract | `crates/core/src/provider.rs` (`MailProvider`, `SyncSink`, `CredentialSource`) |
| Store + migrations | `crates/core/src/store/`, `crates/core/migrations/` |
| Sync engine | `crates/core/src/sync/` (engine per account, `StoreSink`, status board) |
| Facade the shell calls | `crates/core/src/service.rs` (`MailService`, `ProviderFactory`) |
| IMAP/SMTP provider | `crates/imap/src/` (`provider.rs`, `sync.rs`, `pool.rs`, `conn.rs`, `smtp.rs`, `parse.rs`) |
| Graph provider (Outlook) | `crates/graph/src/` (`provider.rs`, `sync.rs`, `client.rs`, `model.rs`, `tests.rs`) |
| OAuth + keyring | `crates/auth/src/` (`microsoft.rs`, `password.rs`, `keyring_store.rs`) |
| Tauri commands | `src-tauri/src/commands.rs` (registered in `lib.rs::specta()`) |
| Provider selection | `src-tauri/src/providers.rs` |
| Browser sign-in + deep links | `src-tauri/src/oauth.rs` |
| Frontend API | `src/lib/api/index.ts` (+ generated `bindings.ts`) |
| Add-account dialog | `src/lib/components/accounts/AddAccountModal.svelte` |
| Message list grouping / timestamps | `src/lib/messageList.ts` |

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
- **Graph (Outlook).** Requests send `Prefer: IdType="ImmutableId"`, so
  message ids survive moves. The folder cursor is `{ delta_link, since }`; an
  expired link (410) or a changed sync window starts a fresh delta round
  that upserts everything and removes cached messages it didn't see (cached
  bodies survive). Bump `CURSOR_VERSION` in `crates/graph/src/sync.rs` to
  force one fresh round after adding a synced field. Drafts keep the Graph message id in
  `drafts.remote_id`; replies are created with `createReply` (so Outlook
  threads them) and a saved draft is sent with `/send`. `429/503/504` are
  retried using `Retry-After`. Sign-in asks for `Mail.ReadWrite`,
  `Mail.Send` and `MailboxSettings.ReadWrite`; IMAP/SMTP scopes are no
  longer requested.
- **Outlook pins.** Graph has no pin property; Outlook pins by setting MAPI
  renew times `SystemTime 0x0F01` / `0x0F02` to `4500-09-01T00:00:00Z`
  (unpinned: `0x0F02` = received time). Delta can't `$expand` extended
  properties, so each folder sync lists pinned ids with a `cast(...)` filter
  and makes the cache match (server wins). Pinning PATCHes both properties.
- **Outlook categories = Tokushi tags.** `categories` is synced with each
  message (server wins; local order kept when only the order differs) and
  tag edits PATCH it. The category list (`/me/outlook/masterCategories`,
  colours `preset0`–`preset24`) is merged into tag definitions; new tags
  are created there.
- **Unread counts.** Each folder sync stores the server's unread count with
  the cache's unread count at that moment (`folders.server_unread`,
  `unread_base`); folders list `server + (cache now - base)`.
- **Polling.** Providers may declare `inbox_check_interval` (Graph: 60 s);
  the engine quietly syncs just the Inbox at that rate between full
  cycles, for the 10/30-minute modes only.
- **IMAP tags = keywords** where PERMANENTFLAGS has `\*` (`crates/imap/src/keywords.rs`:
  space → `_`, other bytes → `=XX`; `$…` and junk keywords aren't tags).
- **Search.** `messages_fts` (FTS5, external content, trigger-maintained;
  migration 019) over subject, sender, preview and cached body text. Words
  are quoted prefix terms, all required. Graph also runs `$search` and
  caches new hits (pruned later if outside the window). Ctrl+F in the UI.
- **IMAP sessions** are replaced after 20 minutes, and a SELECT without
  UIDVALIDITY is treated as a dead connection (a new Zoho account's
  session returned empty replies).
- **Undo.** `delete_message` returns a `DeletedMessage`; `undo_delete` moves
  it back from Trash. Graph keeps the local row (id, tags, body) through
  both moves (`Store::move_local`); IMAP finds the message in Trash by
  Message-ID and it re-syncs under a new id. The frontend keeps an undo
  stack (`src/lib/stores/undo.svelte.ts`): Ctrl+Z or the toast.

Tests: `cargo test --workspace` covers the store (including migration 016 on
old-shape data), the sync engine with a fake provider, IMAP sync helpers,
pool error handling, SMTP message building, and auth token handling. There is
also an ignored test to check migrations against a copy of a real database:
`TOKUSHI_DB_COPY=/dir/with/db cargo test -p tokushi-core real_db -- --ignored --nocapture`.

Known gaps:

- No UI for "show older messages from server" beyond the sync window.
- `has_attachments` is always false for IMAP (needs `BODYSTRUCTURE`).
- Tags are lost when an IMAP message moves folders (keyed by local id;
  Graph moves keep the local row).
- Drafts are appended without the `\Draft` flag (async-imap 0.9 `APPEND` has no flags argument).
