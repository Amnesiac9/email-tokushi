# Tokushi architecture plan

Living plan for decoupling the backend and adding providers. Update the
**Status** column as work lands. Each phase should leave the app working.

## Goals and constraints

- **Providers:** Outlook / Microsoft 365 uses **Microsoft Graph**. Gmail, Zoho
  and any other mailbox use **IMAP + SMTP**. Calendars (see **Calendar**):
  Graph for Outlook, CalDAV for Zoho and other IMAP accounts, the Google
  Calendar API for Gmail.
- **Distribution:** internal for now, possibly public open source later. Avoid
  anything that blocks that (no secrets in the repo beyond public OAuth client IDs).
- **Platforms:** Linux and Windows desktop (Tauri) now. Web or mobile may follow, so the core
  must not depend on Tauri, and the frontend must talk to an interface that an
  HTTP/WebSocket backend could implement later.
- **Workflow:** commit to `dev` while stabilising; feature branches off `dev`
  when asked. `main` only takes PRs with passing checks (CI runs only on PRs
  into `main`).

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
| 5c | Folder unread counts; Outlook Inbox checked every minute (every mode but Never, like IMAP IDLE); IMAP keyword tags (Gmail / Zoho); full-text search (local FTS5 + Graph `$search`) | ✅ Done 2026-11-27 |
| UI 2 | Light theme (System / Light / Dark) and email theme; list sort and filter (`MessageQuery`); collapsible date groups (Today, Yesterday, This week, …); list timestamps with times; delete strip on list items; deleted messages no longer reappear while the move is in flight | ✅ Done 2026-11-27 |
| Threads | Conversation view (expand strip, replies from Sent inside the thread, "You replied on …" bar); replies quote the original Outlook-style; `data:` images (signatures) sent as inline `cid:` parts; Gmail Sent folder detected | ✅ Done 2026-11-27 |
| Sidebar | Cross-account Favorites at the top (account label on each folder); All Inboxes (unified inbox, accounts chosen in Settings → Accounts); account order (drag in the sidebar, or Settings → Accounts); Pinned collapse remembered per account | ✅ Done 2026-11-27 |
| Menus | Right-click menus (messages, conversation rows, folders, All Inboxes, accounts); folder "Mark all as read" (IMAP `STORE 1:* +FLAGS \\Seen`, Graph `$batch` PATCHes; in the background with progress and Stop since the Folders work); line icons with per-folder colours; favorites shown under their account too; flagged rows highlighted (pinned not) | ✅ Done 2026-11-27 |
| Compose 2 | Replies open over the whole reading pane (Outlook-style; split view remembered) with the quoted original shown read-only under the editor, exactly as it's sent (`get_reply_quote`); outgoing text colours normalised for light and dark readers; saved signatures cleaned the same way; prefs writes refused until prefs have loaded | ✅ Done 2026-11-27 |
| Compose 3 | Cc / Bcc; file attachments (stored with the draft in `draft_attachments`; SMTP `multipart/mixed`, Graph file attachments with upload sessions over 3 MB); insert image / signature; Reply all and Forward (with the original's files); change From on any draft (signature swapped, old server copy deleted); one header row with Send; customisable reading-pane action bar; message To/Cc synced (migration 021) | ✅ Done 2026-11-27 |
| Security | Email HTML cleaned with DOMParser (scripts, handlers, frames, objects, redirects, `javascript:` URLs removed); per-frame CSP (Tokushi scripts by nonce only, no network, remote images/CSS/fonts only when allowed); remote images blocked by default (Show images / Always from sender / setting); link address shown on hover; warning when a link's text names a different site; frames sandboxed without popups | ✅ Done 2026-11-27 |
| 5 | Microsoft Graph provider for Outlook | ✅ Done 2026-11-27 |
| Gaps | Received attachments (list, open, save to Downloads; paperclip in the list); IMAP attachment guess (`multipart/mixed`); IMAP moves keep the local row (tags survive delete / undo); IMAP drafts get `\Draft` and are removed from the server after sending or discarding; "Load older messages from the server" (beyond the sync window, kept a day); server message counts per folder; Favorites in any order across accounts (live drag reorder); Tab from To skips the Cc / Bcc buttons | ✅ Done 2026-11-27 |
| Tray | System tray icon (Show, Check for new mail, Quit); closing the window hides it in the tray (setting, on by default); minimize to tray (setting, off; not possible on Wayland); Ctrl+Q quits; a second launch shows the window | ✅ Done 2026-11-27 |
| 7 | Push sync: IMAP IDLE on each IMAP account's Inbox (own connection; quiet Inbox sync on each change; off for manual accounts). Graph stays on delta polling | ✅ Done 2026-11-27 for IMAP |
| Packaging | `npm run tauri build` makes `.deb`, `.rpm` and AppImage (description, category, `%u` for `tokushi://` links, hicolor icons 32–512, deb/rpm depends on libsecret) | ✅ Done 2026-11-27 |
| Themes | Color themes separate from light / dark: Washi (original) plus the Foundry app's tints (Eucalyptus, Fern, Brass, Ember, Mars, Dusk, Cobalt); Mode switch and swatches in Settings → Appearance; dark emails use the tint's colors | ✅ Done 2026-11-27 |
| Block attachments | Settings → Reading → Block attachments: received files are listed by name only and can't be opened, saved or forwarded (backend refuses too) | ✅ Done 2026-11-27 |
| Report | Report junk / Report phishing / Not junk (message and multi-select menus, reading-pane Report button; undo). Outlook: Graph `reportMessage` (tells Microsoft; plain move where unavailable). IMAP: `$Junk` / `$Phishing` / `$NotJunk` keywords, then the move to Junk that Gmail / Zoho filters learn from. Every web link in an email now asks first, showing where it really goes (Safe Links / Google redirects unwrapped) with warnings for text naming another site, look-alike characters and `user@` addresses | ✅ Done 2026-11-27 |
| Phishing forward | Settings → account → Phishing reports: Report phishing also forwards the original, attached as `message/rfc822` (`.eml`; 7bit / 8bit per RFC 2046, else a plain file), to an address such as the IT / security team. Forwarded before the report, so a failed forward leaves the message where it was. `MailProvider::fetch_raw` (IMAP `BODY.PEEK[]`, Graph `$value`) | ✅ Done 2026-11-27 |
| OSS | Open-source release prep (see **Open-source release**): license, notices, README (screenshots in `docs/screenshots/`, from `npm run demo`), workflows and secrets scan done; CI passing on Linux and Windows (first run 2026-11-28, PR #1); v0.1.0 tagged 2026-11-28 to test the release workflow | In progress (repo still private) |
| Demo | `npm run demo` (`demo:reset` for a fresh start): two fictional accounts on an in-memory mail server, in their own database, for screenshots; `demo` Cargo feature, refused in release builds. Store write transactions now `BEGIN IMMEDIATE` (two accounts syncing at once could fail with "database is locked") | ✅ Done 2026-11-27 (demo launched; both accounts sync) |
| Windows | Windows build: keyring uses Credential Manager (`windows-native`; long secrets such as Microsoft tokens split across entries, as an entry holds 1280 UTF-16 units); attachment names safe on Windows (trailing dots/spaces, device names like `CON`), more risky types refused for Open (`.url`, `.iso`, `.reg`, ...), saved files get the Mark of the Web; native drag-drop off on Windows (`tauri.windows.conf.json`) so HTML5 drag and drop works (sidebar reorder, files into compose); `.gitattributes` forces LF; notices cover Windows crates; CI tests on Windows; releases build `.exe` (NSIS, per user, no admin) and `.msi` (per machine, for all users or IT deployment), both unsigned; the title bar follows Tokushi's Mode (`set_window_theme`; Windows only, as on Linux it would change what System mode reads) | ✅ Done 2026-11-28 |
| Contrast | Text easier to read, mainly the message list: `--text-secondary` (read subjects) and `--text-tertiary` (previews, dates, hints) mixed toward `--text-primary` in every theme, light and dark, until they reach WCAG AA on every surface they're drawn on (list, hover, selected row, panes, sidebar, overlay): tertiary from about 2.5:1 to at least 4.6:1, secondary to at least 5.5:1 | In progress (needs a look in the app; a stronger High contrast option could follow) |
| Updates | In-app updates: `tauri-plugin-updater` reads `latest.json` from the latest GitHub release (checked 15 s after startup and once a day; Settings → Updates has the version, Check for updates, and an "automatically" toggle, on by default), a notice above the sidebar footer offers "Update and restart". Installs the type that's installed: AppImage replaced in place, `.deb` / `.rpm` through `pkexec`, NSIS `.exe` / `.msi` in passive mode. Releases are signed with the updater key (`TAURI_SIGNING_PRIVATE_KEY` secret); `src-tauri/tauri.updater.conf.json` turns on signing only in the release workflow, so local and source builds need no key. Dev builds don't check on their own | In progress (needs the secrets, and a published release after this one to try an update) |
| Folders | Create, rename, move and delete folders (folder menu: New subfolder, Rename, Move to, Delete folder; account menu: New folder; one dialog, `FolderDialog.svelte`). Built-in folders (`Folder.system`: the Inbox, the least nested folder of each special use, Gmail's `[Gmail]`), and folders holding one, are locked; IMAP special folders are guessed from names only at the top level or right under the Inbox (a user's `Clients/Deleted` isn't Trash). Outlook: Graph `mailFolders` create / PATCH / `move`; delete moves the folder into Deleted Items (renamed if the name is taken there), for good from inside it. IMAP: `CREATE` / `RENAME` / `DELETE` with subscriptions kept in step; delete moves all of the mail to Trash first (Gmail: the label goes, mail stays in All Mail); folder names in modified UTF-7 (non-English names now show properly); top-level folders under `INBOX.` on servers that keep everything there. A renamed IMAP folder's cache (mail, cursor, drafts) and sidebar settings follow its new id. Subfolders show their parent after the name | ✅ Done 2026-11-28 |
| Notify | New-mail notifications: providers mark changes since the last sync (IMAP UIDs above the last seen, Graph delta rounds) with `SyncSink::upsert_arrivals`; the store reports which rows are new, and unread Inbox mail from the last day is announced as `CoreEvent::NewMail` (never for a first sync, back-fill, "Load older" or a retried batch). The shell shows it (`notify.rs`: one D-Bus connection to `org.freedesktop.Notifications` on Linux, WinRT toasts on Windows, under the bundle identifier the installers put on the Start menu shortcut, or for dev builds their identifier (`com.tokushi.mail.dev`) registered under `HKCU\Software\Classes\AppUserModelId` so toasts say Tokushi, not PowerShell; several messages in one notification; not while the window is focused); clicking opens the message, or the newest of several (`app://open`). On Windows, Settings → Notifications → While you’re away (`general.awayNotifications`) combines new mail across accounts into one alert on return by default, skips alerts, or notifies as usual. After locking or 5 minutes idle, `notify/away.rs` allows 10 seconds for sync on return and rechecks which arrivals are still unread. Settings → Notifications: on/off (on by default), what to show (sender + subject + preview / sender + subject / count), accounts that notify, and a red dot on the tray icon (tooltip count on Windows): for new mail (default: mail that arrived while the window wasn't in front, cleared when it comes to the front or everything is read; `tray.rs` tracks it) or for any unread Inbox mail | In progress |
| 6 | Gmail OAuth: now part of C5 (Sign in with Google). Zoho OAuth | Later (Gmail: C5) |
| Accounts | An address can be added once per kind of account (a Zoho mailbox and a Microsoft account with the same address, e.g. for its Teams calendar); each account is used for mail, its calendars, or both ("Use for" when adding it and in Settings → the account; turning one off stops it and forgets what was downloaded for it); an optional name shown instead of the address; provider logos (Microsoft, Google, Zoho, a mail icon for other servers) wherever accounts are listed. Mail views show only accounts used for mail, the calendar only those used for calendars. An emailed invitation finds its meeting in any account with the same address. Migration 027 adds `label`, `use_mail`, `use_calendar`; `Store::migrate` then rebuilds `accounts` once (UNIQUE(email) → UNIQUE(email, provider)) with foreign keys off, which sqlx's SQLite migrations can't do as they run in a transaction | ✅ Done 2026-11-29 |
| Dev data | Debug builds (`npm run tauri dev`, `cargo run`) use the identifier `com.tokushi.mail.dev` (set at startup in `context()`, `src-tauri/src/lib.rs`): their own data folder, webview data and single-instance lock, so a dev build's newer migrations never stop an installed release from starting (it refuses migrations it doesn't know) and both can run at once. Dev accounts are added again there (keyring entries are per account id, so they don't collide). The data folder is `0700` and `tokushi.db` (with `-wal` / `-shm`) `0600`, existing ones tightened at startup | ✅ Done 2026-11-30 |
| Sending | Outbox with delayed send: Settings → account → Sending → Delay sending (off, 5 s to 5 min). Send closes the compose pane and the message waits in the outbox (`outbox.send_at`, migration 028; the draft stays until it's sent) with a countdown toast and Cancel, which reopens the draft (`OutboxToasts.svelte`, `stores/outbox.svelte.ts`); then Sending / Sent toasts; a failed send brings the draft back as a tab with the error. A reply shows in its expanded conversation at once with its status where the folder tag goes, until the server's copy arrives (Sent is synced again 2, 10 and 40 s after sending, as Outlook files it late). On IMAP accounts whose service doesn't file mail sent over SMTP (all but Gmail, Zoho and Outlook, by SMTP host: `smtp::files_sent_mail`), `ImapProvider::send` puts the copy in Sent itself, read and with its Bcc, unless one with its Message-ID is there. Waiting mail survives a restart (sent when due; one cut off mid-send comes back as a failed draft). Editor: Emoji button (search, groups, recently used; data from `unicode-emoji-json`, emoji 15.0 and older) and emoticons turned into emoji while typing (`:)` → 🙂, Backspace undoes; Settings → Composing → Emoji) | ✅ Done 2026-11-30 |
| Scheduled send | Send's ▾ → Send later: tomorrow morning / afternoon, Monday morning, or a date and time (`SendLater.svelte`). Outlook accounts hand the message to the server in two steps (`prepare_scheduled`: the draft gets `PidTagDeferredSendTime`, `SystemTime 0x3FEF`, read back; its id is noted; then `submit_scheduled`, `/send`), so it waits in Outlook's Outbox and goes even with Tokushi closed; a submission whose reply was lost is checked (`scheduled_state`: Drafts / Outbox / Sent Items) before trying again, and one still a draft when due is sent by Tokushi; other accounts are sent by Tokushi when it's time, so it has to be running (the tray is enough; otherwise it goes at the next start), which the picker, the toast and the scheduled tab say. Scheduled mail shows as tabs next to the drafts (Send now, Edit, change the time) and in its conversation ("Scheduled"); Edit or Undo takes it back (Outlook: deleted from the Outbox unless it's already in Sent Items, `unschedule`) and reopens the draft. Migrations 029–030 (`scheduled`, `remote_id`, `held`) | ✅ Done 2026-11-30 |
| Compose 4 | Recipients as chips, Outlook-style (`RecipientField.svelte`: name shown, address on hover, × on each, Backspace selects then removes the last, double-click to edit, pasted lists split, suggestions from `suggest_people`, addresses that don't look valid marked); a plain Reply's To carries the sender's name. Images resize by their corners (TipTap's `ResizableNodeView`, aspect kept; `width` / `height` sent), pasted pictures (screenshots) go in inline, inserted ones start at most 600 px wide. Drafts show in their conversation's dropdown (written here or saved elsewhere; red "Draft", open on click, delete); deleting a draft (there, or Discard) moves its server copy to Trash / Deleted Items as Outlook does (`trash_draft`; IMAP finds it by `X-Draft-Id`), and Undo, for as long as Tokushi runs, moves it back with its files and unsaved changes (`restore_draft`; the local files are kept until the next start); a conversation with a draft can be opened even with one message. Replies warn when the message isn't the conversation's latest or you already replied (Open latest / View your reply). Outlook drafts sent or deleted in another app (their server copy now outside Drafts: Graph ids follow the message) are dropped here (`Store::drafts_gone_from_server`, checked when drafts load and after syncs); loaded drafts show their real saved time. The tag list (list row and reading pane) shows the message's tags first, under a line, so one is easy to take off (the order is fixed while it's open; Enter only acts on a search). Settings → Tags in the list: Icon (as before) or Chips (each tag's name in its colour before the preview, as Outlook shows categories). The list puts a pinned message's whole conversation (in that folder) first, not just the pinned message, so a pinned row shows its newest reply even when that reply is older than the first page | ✅ Done 2026-12-03 |
| Compose 5 | Files dragged over a reply show a "Drop to attach" overlay (pictures too; paste or Insert image puts them in the text); on Linux, files dropped from the file manager attach at all now (Tauri's drop handler took the drop and WebKitGTK only shows the page the files' addresses: Tauri's paths are kept in Rust, `src-tauri/src/dropped.rs`, and the draft the drag was over claims them); lists as Outlook makes them while typing (`- `, `* `, `1. `, `1) `, `a. `, `I) ` at a line's start, also after Shift+Enter; `AutoLists` in `editorExtensions.ts`) and list bullets / numbers drawn in the editor; the list buttons give each Shift+Enter line its own item; Tab / Shift+Tab indent paragraphs (`margin-left`, kept when sending) or nest list items; Insert signature is a dropdown (this account's, other accounts' below, Edit signatures); Insert link (Ctrl+K) is a dialog with Display text and Address, works without a selection, and a bar under a link at the cursor opens, edits or removes it | ✅ Done 2026-12-03 |
| Search 2 | Search as Outlook reads it (`crates/core/src/search.rs`): words, phrases, `*` / `?`, `-` / NOT, OR, `from:` (a whole address matches only it), `to:`, `cc:`, `participants:`, `subject:`, `body:`, `attachment:`, `has:attachment`, `is:unread` …, `category:`, `received:` / `before:` / `after:`; `search_mail` (results, close matches for property searches, what matched: text snippet / recipient / files, words to mark), `search_people`, `search_events`; Graph's server search gets KQL. UI: "Search results" header with Clear, tabs (Mail, Attachments, People, Events), scope (all accounts, one, the open folder), marked matches, close matches under their own heading, suggestions while typing (people completing an address, properties, recent searches); clicking the sender in the reading pane searches their mail. Sender icons in the list (Appearance → Sender icons), account letter icons in a colour of their own (changeable; Letters the new default), Mail / Calendar icons in the sidebar title (Appearance → Title icons), tag chips centred on the preview line | ✅ Done 2026-12-03 |
| Translate | Messages in another language get a bar above them, as in the new Outlook: "This message is in French" with Translate to English / Never translate French. Runs on this computer: the language is found with whatlang (`crates/translate/src/detect.rs`, on the sender's own text, without the quoted thread or web / email addresses; with enough Chinese, Japanese or Korean characters, Latin letters are left out, as a few English words outweigh a dense Japanese email; Japanese is taken at whatlang's 0.5 too, kanji-heavy text), and Firefox's Bergamot engine translates in a worker (`public/bergamot/worker.js`; Firefox's glue `bergamot-translator.js` v0.6.0 vendored, MPL-2.0). The engine (`translations-wasm-v2`, major 4) and each language's model (`translations-models-v2`, major 3, desktop filter; pairs other than to / from English go through English) download from Mozilla's Remote Settings the first time they're needed, SHA-256 checked and unzstd'd into `translations/` in the data folder (`crates/translate/src/models.rs`), and are served to the webview on the `tokushi-translations` scheme. The body is translated block by block (each block's inner HTML, so links and bold stay put) and the result goes through the usual cleaning and frame. Settings → Reading → Translation: offer / translate automatically / off, the language to translate into (system language by default), never-translate languages, downloaded languages (size, delete). CSP gains `'wasm-unsafe-eval'` and the scheme. Not yet: model updates once a pair is downloaded (delete it to get the newest), `alt` / `title` text | ✅ Done 2026-12-05 |
| Tag colours | Tags use Outlook's 25 category colours as Outlook 365 / the new Outlook draw them (Red `#dc626d` … Dark pink `#c34e98`; `src/lib/tagColors.ts` and `CATEGORY_PRESETS` in `crates/graph/src/model.rs`, in preset order), so categories look the same here as in Outlook (the old table was approximate; saved colours follow the server's at the next start). The tag list's colour dot changes a tag's colour (`TagColorGrid.svelte`, under the tag; the create row has the same grid); Outlook accounts save it as the category's colour (`update_tag_definition`: Graph PATCH `masterCategories/{id}`, created if missing), others locally, and they can also take any colour (Custom…, the colour picker). Folder colours keep their own muted palette | ✅ Done 2026-12-05 |
| Reading pane | Settings → Appearance → Reading pane: Right (as before) or Fill (picked from small pictures of each): the list fills the window, one line per message (sender, subject, preview, time), and clicking a row opens it over the list (`uiStore.readingOpen`, `src/lib/readingView.ts`) with a bar to go back (Esc; the list keeps its scroll and the row stays selected) and previous / next (Ctrl+, / Ctrl+.); a new email opens there too, and going back or opening a folder keeps a draft as a tab (draft tabs show under the list). Several selected rows get their actions in a bar above the list. A selected row is marked read only once it's opened (`uiStore.messageShown`). UI size is a dropdown, gains 90%, and says sizes are on top of the system's display scale (WebKitGTK applies GNOME's Large Text itself, multiplied with ours, live). New defaults: tag chips, sender icons, title icons. Update and restart looks for the latest release again first, so a stale notice installs the newest. List rows show a reply or forward arrow when your message is the next in the conversation (`MessageSummary::response`, worked out with the thread counts; the list re-reads when Sent changes); a pinned row keeps its unread dot (its pin shows on the right). The mail and calendar sidebars slide open and shut (grid columns transition; content keeps its width) | ✅ Done 2026-12-05 |
| Calendar filter & search | The calendar header has a search box (Ctrl+F; `search_events` over every calendar) whose results take the grid's place, upcoming then past (`EventResults.svelte`, shared with mail search's Events tab); opening one goes to its day with its details, and the words stay in the box to bring the results back (Esc returns to the calendar). A filter menu (funnel) narrows the events shown by type (meetings / appointments), online / in person, recurring / one-time, my response, show as, and categories (`src/lib/calendar/filter.ts`: choices add up within a section, sections narrow each other; for the session) | ✅ Done 2026-12-05 |
| Add to calendar | Any email can become an event: Add to calendar (the reading pane's More menu, or on the bar from Settings → Reading; the list's right-click menu) opens the event form over the calendar, filled in from the email's calendar file, else the meeting its text describes, else its subject and text; Save or Discard goes back to the mail (`event_from_message`; nobody is invited). Meetings in the text (`calendar/meeting_text.rs`, a pasted Zoom invitation): a join link (Zoom, Teams, Meet, Webex, GoTo, ...), the time after "Time:" / "When:" or else near the link (not in a quoted "Sent:" / "… wrote:" header; without a year, the next such date), its zone (names such as "Pacific Time (US and Canada)", abbreviations, UTC offsets, Windows and IANA names, cities), and Zoom's "Topic:"; an hour long unless the text gives an end or a length. The invite bar shows them (`InviteSource::Text`) and calendar files (`File`) with Add to calendar, then Show in calendar once one like it (same start; same title or join link) is in any calendar; it now waits for the body in every account. Calendar files: `.ics` attachments are read in Outlook accounts too (Graph `fetch_body` / `calendar_part`), and without a `METHOD` (IMAP); published events, and invitations the account's calendar can't answer by email (`CalendarProvider::answers_by_email`, false for Graph) are events to add. Import events (calendar sidebar, a calendar's menu, the calendar button on an attached `.ics`): `read_calendar_file` / `read_attachment_calendar` list the events (one per series; cancelled ones and changed occurrences left out), `import_events` adds them to the chosen calendar without attendees, skipping ones already there (same title and start). Migration 031 has emails with an attached `.ics` looked at again. Graph events show Join for a meeting link in their location or description | ✅ Done 2026-12-07 |
| Find & editor menu | Find in the open email: the reading pane's Find button, or Ctrl+F with the focus in the email (its frame, header or toolbar; elsewhere Ctrl+F still searches the mail), opens a find bar above it (`EmailWebView.svelte`, `stores/emailFind.svelte.ts`); the frame's bridge script marks the matches (case and runs of spaces ignored, hidden text skipped, at most 1000) and scrolls to the current one (Enter / Shift+Enter), and the query is kept between emails. The compose editor has its own right-click menu (cut, copy, paste where the system lets the app read the clipboard, bold / italic / underline / strikethrough, highlight and text colour swatches, lists, link, clear formatting, select all; Shift+right-click gives the system's menu); the selection stays marked while it's open. Highlight (`BackgroundColor`: a span's `background-color`, as Outlook sends it) from the toolbar (the last colour, or the arrow's picker), the menu or Ctrl+Shift+H; highlighted text shows dark in the editor whatever the theme. Pasted HTML gets the colours it would be sent with (`normalizeEmailColors`). IMAP drafts now keep their server copy's UID (`drafts.remote_id`, found after APPEND by `X-Draft-Id`): it's no longer listed in its conversation as a second draft "saved elsewhere", Continue editing on it opens the local draft instead of copying it, and save, send, discard and delete reach a taken-over draft's original copy too (it carries another header, or none). Sending removes the draft's server copy unless the provider sent that copy itself (`MailProvider::sends_server_draft`, Graph); before, an IMAP draft with a remote id kept its copy in Drafts. One bar in the reading pane for a conversation's drafts, hidden while the list shows the conversation open | ✅ Done 2026-12-10 |
| Window state | The main window opens at the size, position and maximized state it had last time (`tauri-plugin-window-state`, `src-tauri/src/window_state.rs`; Wayland keeps only the size, as apps can't place windows there). Written when the app exits, and also when the window closes or hides in the tray and when it loses focus (skipped while minimized, where Windows reports it as not maximized), since a Linux logout or installing an update on Windows exits without the plugin's save. Visibility isn't kept, so quitting from the tray doesn't start the next run hidden | ✅ Done 2026-12-11 |
| Spelling | Misspelled words are underlined on Linux too (WebKitGTK's spell checking is off unless asked; WebView2 does it on its own), and the editor's right-click menu starts with corrections for the word clicked and Add to dictionary. They come from the system's spell checker, the one the webview underlines with (`src-tauri/src/spelling.rs`): Enchant, loaded at run time (`libenchant-2.so.2`, which WebKitGTK depends on), for the locale's languages, or Windows' `ISpellChecker` for the display languages. No dictionary for a language: nothing is marked in it | ✅ Done 2026-12-23 |
| Meeting suggestions | An email that suggests a time in its text ("How about 1pm today?", "Are you free Thursday at 2:30?") gets a bar, "Meet today at 1:00 PM?", with clashes, Schedule… (the event form filled in, with the sender invited, or the people you sent it to) and Dismiss. `calendar/meeting_text/suggest.rs`: a time with words that propose or arrange something, in the email's own text; days count from when it was sent, in the zone written with the time, else this computer's; half an hour unless a length or range is given; a reply is read with the email it answers (`MailService::answered`: the newest in the conversation that it quotes, else the quoted text, else the newest from someone else), and gets the bar for the time proposed there (`InviteSource::Answered`) unless it says no; a time of its own comes first, on the day proposed when it names none; not deadlines ("by 5pm"), refusals, newsletters, automatic senders or times gone by. English only. `InviteSource::Suggested`; scheduled and dismissed ones are kept in the `settled_suggestions` pref; off in Settings → Reading → Meetings. Event form: the end time list starts at the start and says how long each makes the event (one past midnight is on the next day), the end always stays after the start, dates say Today, a line warns when the event ends on another day, and with attendees Save is Send, which asks first (`SendMeeting.svelte`: who gets the invitation, changes or cancellation); dragging or resizing a meeting asks the same, or puts it back | ✅ Done 2026-12-23 |
| Printing | Print (the reading pane's More menu, or on its bar through Settings → Reading) and Ctrl+P print the open email instead of the whole window: subject, From, To, Cc, Date and attachment names, then the email in its light colours, translated and with remote images as the reading pane shows it (`src/lib/print.ts`; `printDocument` in `emailHtml.ts` builds a document that prints itself once its images are in, or after 10 s). WebView2 prints it from a hidden sandboxed frame; WebKitGTK can't print a frame, so on Linux the backend loads it in a webview of its own, never shown (`src-tauri/src/print.rs`). Ctrl+P with no email on screen does nothing, and WebView2's right-click menu loses its Print item, which printed the window (`context_menu.rs`) | ✅ Done 2026-12-31 |
| Dark emails | Emails shown dark keep their colours, as in Outlook on the web (`src/lib/dark-reader/inject.js`): only text and backgrounds that would be hard to read on dark change (contrast under 4.5), and then only their lightness, in CIELAB, so a blue stays blue instead of turning pastel. The computed colour decides, so an email's own dark styles are no longer overwritten with lightened versions of its light ones; links, `bgcolor` cells and coloured borders keep the sender's colours too. An email's `prefers-color-scheme` styles and pictures follow the reading pane's Light / Dark (light when printing) instead of the system's theme | ✅ Done 2027-01-01 |
| C1–C6 | Calendar, Outlook-style, for every account (see **Calendar** for the phases) | C1–C4 done 2026-11-29 and released in 0.2.0 without C5; C5 in a later release (needs the Google Cloud client) |

The detailed record of what was delivered is in **Delivered** at the end.

## Phase 5 follow-ups

- Batch flag writes through `/$batch` if bulk actions arrive.

## Calendar

Goal (asked 2026-11-29): a calendar at parity with the new Outlook's,
showing and editing the calendars of every account in one place. Microsoft
365 first (all of it), then Zoho over CalDAV, then Google, with Gmail mail
moving to Sign in with Google at the same time so a Gmail account has one
sign-in.

### Sources

| Account | Calendars from | Auth |
|---|---|---|
| Outlook / Microsoft 365 | Graph `/me/calendars`, `calendarView`, `events` | Microsoft sign-in plus `Calendars.ReadWrite` (`Calendars.ReadWrite.Shared` in C6). Existing accounts sign in again once; until then the `OLDER_GRAPH_SCOPES` step-down keeps mail working and the calendar asks for sign-in |
| Zoho | CalDAV, `https://calendar.zoho.<region>/.well-known/caldav` then `/caldav/` (region from the IMAP host); or each calendar's CalDAV URL (`/caldav/<id>/events/`) set on the account | the account's app password |
| Other IMAP | CalDAV, found through `/.well-known/caldav` on the mail domain and IMAP host (and a few known hosts: iCloud, Yahoo, Fastmail, mailbox.org, Posteo); URL editable in account settings; no calendar when none is found. DNS SRV `_caldavs._tcp` isn't looked up yet | the account's password |
| Gmail | Google Calendar API v3 | Sign in with Google (C5). Google's CalDAV and Calendar API both need OAuth; app passwords don't work for calendars |
| Internet calendar (no account) | `.ics` URL, read-only (C6) | none |

### Design

- **`CalendarProvider`** (`crates/core/src/calendar/`), separate from
  `MailProvider`: Gmail's mail is IMAP but its calendar is the Google API,
  and subscriptions have no mail. `ProviderFactory::calendar(&Account) ->
  Option<Arc<dyn CalendarProvider>>`. Methods: `list_calendars`,
  `sync_calendar(calendar, cursor, window, sink) -> cursor`, `event_body`,
  `create_event`, `update_event(event, scope)`, `delete_event(event, scope)`
  (scope: this occurrence / this and following / the series),
  `respond(event, response, comment, send)`, `free_busy(addresses, range)`,
  `create / rename / delete_calendar`. Defaults refuse with `Invalid`, like
  the folder methods.
- **Store** (migration 023): `calendars` (account, provider id, name,
  server colour, `can_edit`, `is_default`, owner, order), `calendar_events`
  (local `id`, calendar, `remote_id`, `series_id`, kind: single /
  occurrence / exception / series master, `start_utc`, `end_utc`,
  `time_zone` (IANA), `all_day`, title, location, `show_as`, `sensitivity`,
  categories, organizer, attendees (JSON), `my_response`,
  `reminder_minutes`, `recurrence` (JSON, series masters), `online_url`,
  `is_cancelled`, `change_key` / etag), body cached on demand like mail
  bodies, and a cursor per calendar. Which calendars show and local colours
  are prefs (`calendar_prefs`), like folder prefs.
- **Occurrences are stored**, so views just read the events in a date
  range. Graph (`calendarView`) and Google (`singleEvents=true`) expand
  recurrences on the server; CalDAV expands locally (`rrule`, `chrono-tz`).
  Series masters are kept for editing the whole series.
- **Window**: 3 months back to 18 months ahead, moving with time. The
  window is in the cursor, so a moved window starts a new round (like the
  mail sync window).
- **Times** are stored in UTC with the event's IANA zone; all-day events as
  dates. Graph is asked for UTC (`Prefer: outlook.timezone="UTC"`); its
  Windows zone names (`originalStartTimeZone`) map to IANA through the CLDR
  table. The UI shows local time (a chosen zone and a second one in C6).
- **Sync**: a calendar task per account next to the mail engine, with its
  own queue so a long mail back-fill doesn't hold calendars up. Runs at
  start, every 5 minutes (manual accounts: when the calendar is opened),
  right after an edit, and when the Calendar view opens. Emits
  `CoreEvent::CalendarChanged { account_id, calendar_id }`; the view
  re-reads the cache. Graph documents `calendarView/delta` for the primary
  calendar only (v1.0), so each calendar's `calendarView` is listed with
  `$select` and compared by `changeKey` (delta for the primary calendar if
  listing turns out slow). CalDAV: `sync-collection` (RFC 6578) where
  offered, else ctag + etags. Google: `syncToken`.
- **Edits** go to the server first and the cache is updated from the reply
  (no offline queue at first). Deleting has undo, like mail.
- **Reminders**: the core finds the next due reminder in the cache and
  wakes for it; the shell shows it through `notify.rs` (Open / Snooze /
  Dismiss where the platform has actions). Graph `snoozeReminder` /
  `dismissReminder` keep other devices in step; elsewhere dismissal is local.
- **Categories** are the existing tags (Outlook categories already are).
- **Frontend**: `src/lib/stores/calendar.svelte.ts`, components in
  `src/lib/components/calendar/`, date maths in `src/lib/calendar/`
  (`Intl` and small helpers, no calendar library); backend calls through
  `src/lib/api` as usual.

### UI (modelled on the new Outlook)

- Mail / Calendar switcher in the sidebar's title ("Mailboxes" /
  "Calendar"), or an icon bar on the left (a setting); Ctrl+1 / Ctrl+2 as
  in Outlook; the last view is remembered.
- Sidebar: New event, mini month, calendars grouped by account with a
  checkbox in each calendar's colour (right-click: Colour, Show only this,
  Rename, Delete), Add calendar.
- Header: Today, ‹ ›, the range title (click: month picker), Day / Work
  week / Week / Month.
- Time grid: 30-minute rows (time scale setting), working hours shaded, a
  now line, overlapping events side by side, an all-day strip, scrolled to
  the working day. Month: events per day with "+3 more".
- Click an empty slot: quick create (title, time, calendar, More options).
  Click an event: peek (time, location, Join, organizer, responses, RSVP,
  Edit, Delete). Double-click: the full form.
- Drag to create, drag to move (across days, and between the all-day strip
  and the grid), drag an edge to resize; Ctrl-drag copies. Arrow keys move
  the selection, Delete deletes, Enter opens.
- Full form, over the main area like replies: title, attendees, start / end
  / all day / time zone, Repeat (daily / weekly / monthly / yearly, custom),
  location, Teams meeting, reminder, show as, categories, private, calendar,
  description (`RichTextEditor`).
- Mail side: an invite bar in the reading pane (Accept / Tentative /
  Decline, with that day's conflicts) and My Day (C6).

### Phases

| # | Phase | Status |
|---|---|---|
| C1 | Foundation, Microsoft 365 read-only: types, `CalendarProvider`, migration 023, calendar sync task and cache, Graph calendars and `calendarView`, `Calendars.ReadWrite` (sign-in-again prompt for existing accounts), Mail / Calendar switch, sidebar (mini month, calendars by account, show / hide, colours), Day / Work week / Week / Month, peek, demo calendars | ✅ Done 2026-11-29 |
| C2 | Editing (Graph): quick create, full form, all-day, time zones, recurrence (create; edit this / following / series; delete an occurrence), drag to create / move / resize, reminders with notifications, categories, show as, private, delete with undo, create / rename / delete calendars, the full event (description body) | ✅ Done 2026-11-29. Its leftovers ("this and following", Snooze / Dismiss, dragging in Month and the all-day strip) landed with C3 |
| C3 | Meetings (Graph): attendees with autocomplete (addresses from mail and `/me/people`), send / update / cancel invites, RSVP with a message, propose a new time, invite bar for Graph `eventMessage`s, Teams meeting toggle and Join, scheduling assistant (`getSchedule` free / busy grid); editing and deleting meetings you were invited to (read-only until then) | ✅ Done 2026-11-29 (needs `People.Read` consent). 2026-11-30: the invite bar never showed for Outlook (Graph refuses the `/microsoft.graph.eventMessage` cast segment with 400); now selects `microsoft.graph.eventMessage/meetingMessageType` on the message, checked live on a Microsoft 365 invite |
| C4 | CalDAV, Zoho first, then other IMAP accounts: `crates/caldav` (discovery, `PROPFIND` / `REPORT`, sync-collection or ctag + etag, iCalendar read / write, local recurrence expansion), editing and RSVP, iTIP invites by SMTP (`METHOD:REQUEST` / `REPLY` / `CANCEL`), invite bar for `text/calendar` parts | ✅ Done 2026-11-29 |
| C5 | Sign in with Google (replaces phase 6): Gmail mail over IMAP + SMTP XOAUTH2 (the existing IMAP provider with a Google credential source) and calendars through Google Calendar API v3 (`syncToken`, Meet links from `conferenceData`). App-password Gmail accounts keep working and can switch | Later release (0.2.0 shipped C1–C4 without it): needs the Google Cloud client (below) |
| C6 | More parity: internet calendar subscriptions (`.ics` import is done: Add to calendar), My Day pane in mail, event search, split view (calendars side by side), a second time zone, holidays, calendars shared with you and sharing yours (Graph), settings (first day of week, working days and hours, time scale, default reminder and calendar), print | |

Not planned: Copilot, Bookings, room finder, weather, hybrid work location.

### C1 delivered

- **Core** (`crates/core/src/calendar/`): types (`Calendar`, `CalendarEvent`,
  `RemoteEvent`, `Attendee`, `ShowAs`, `ResponseStatus`, ...),
  `CalendarProvider` / `CalendarSink`, `SyncWindow` (90 days back, 550
  ahead, moving daily), `tz.rs` (Windows → IANA from CLDR, local → UTC,
  all-day dates from server instants). `sync.rs`: `CalendarManager`, one
  task per account started next to the mail engine
  (`MailService::start_account`, `ProviderFactory::calendar`, by default
  `MailProvider::calendar()`); syncs at start, every 5–30 minutes (the mail
  interval, clamped; manual accounts on request), on `sync_calendars`.
  `StoreCalendarSink` skips events whose change key is unchanged and, after
  a full listing, removes the ones not seen. A calendar that fails (one
  shared with you you can't read) is skipped; the cycle fails only when the
  list fails or every calendar did. Events: `calendar_status`,
  `calendar_changed`.
- **Store** (migration 023, `store/calendars.rs`): `calendars` (with the
  cursor) and `calendar_events` (FK cascade from the calendar, which
  cascades from the account); `events_between` for a range.
- **Graph** (`crates/graph/src/calendar.rs`): `/me/calendars` (`hexColor`,
  else the named colour), each calendar's `calendarView` over the window
  with `$select` and `Prefer: outlook.timezone="UTC"`, 250 a page; all-day
  events turned into floating dates through `originalStartTimeZone`. The
  `GraphClient` is shared (cloned) with mail, so the 4-request limit covers
  both. `Calendars.ReadWrite` added to the sign-in scopes; existing
  accounts step down to the old set until they sign in again, and the
  calendar sidebar offers **Sign in again** on an `auth` error.
- **Commands**: `list_calendars`, `list_calendar_events(from, to)`,
  `sync_calendars(account?)`, `get_calendar_statuses`.
- **Demo**: `crates/demo/src/calendar.rs` (Outlook account only: Calendar,
  a shared read-only team calendar, Personal), dated around this week.
- **Frontend**: Mail / Calendar switcher in each sidebar's title
  (`ModeSwitcher.svelte`, `src/lib/appMode.ts`; Ctrl+1 / Ctrl+2), or an
  icon bar down the left edge instead (`AppRail.svelte`; Settings →
  Appearance → Layout, `general.modeSwitcher`). Sidebar, message-list and
  calendar headers are all 48 px, so switching doesn't jump. The calendar
  page sits over the mail panes, which stay mounted (`inert`).
  `src/lib/stores/calendar.svelte.ts` (view, date, hidden calendars and
  local colours in the `calendar_prefs` pref; reloads on
  `calendar_changed`; syncs on opening, at most once a minute).
  `src/lib/calendar/dates.ts` (local-time maths, first day of the week from
  the locale, view ranges, titles), `layout.ts` (side-by-side columns in a
  day by real times; lanes for all-day / multi-day and month rows),
  `eventStyle.ts`. Components in `src/lib/components/calendar/`:
  `CalendarPage`, `CalendarHeader` (Today, ‹ ›, Day / Work week / Week /
  Month; Ctrl+Alt+1–4, Alt+← / →), `CalendarSidebar` + `MiniMonth`,
  `TimeGrid`, `MonthView` ("+N more" opens the day), `EventPeek` (time,
  repeats, location, Join via the link check, organizer, attendees and
  responses, reminder, show as, private, categories, preview, calendar).
  Tentative and unanswered events are hatched, free ones outlined,
  cancelled and declined ones struck through.

### C2 delivered

- **Core**: `EventInput`, `Recurrence` (daily / weekly / monthly / yearly,
  interval, days, day of month or "the second Tuesday", until or count),
  `EditScope` (occurrence / series), `EventDetails`.  `CalendarProvider`
  gained `event_body`, `series`, `create / update / delete_event` and
  `create / rename / delete_calendar` (defaults refuse).  `MailService`
  writes through the provider and updates the cache from the reply; a
  series change lists that calendar again before returning.  Editing a
  series from an occurrence shifts the series by as much as that
  occurrence moved (`shift_to_series`).  A single event without attendees
  moves to another calendar of its account by create + delete.
  `Store::lock_calendars` (per account) is held by listings and edits, so a
  listing fetched before an edit can't overwrite it.
- **Graph**: times go out as wall-clock in the event's Windows zone
  (`tz::windows_name`, legacy ICU names aliased; unknown zones: UTC);
  recurrence maps both ways (`recurrence_json` / `parse_recurrence`);
  writes use `/me/calendars/{id}/events/{id}` with `Prefer` UTC so the reply
  parses like a listing.
- **Reminders** (`calendar/reminders.rs`, migration 024): a clock started by
  `MailService::start` finds due reminders in the cache (your own calendars;
  not cancelled, declined or over; all-day events from local midnight) and
  emits `CoreEvent::Reminders` once per event start (`reminders_shown`).
  The shell shows them (`notify::reminders`), even with the window in
  front; clicking opens the calendar on that day (`OpenRequest.event_start`).
  Settings → Notifications → Calendar → Event reminders (`general.eventReminders`).
- **Frontend**: `src/lib/stores/eventEditor.svelte.ts` (draft ↔ `EventInput`,
  quick card, full form, the scope question, delete with Undo for single
  events), `src/lib/calendar/zones.ts` (wall time in any IANA zone with Intl),
  `recurrence.ts` (presets and descriptions).  Components: `EventEditor`
  (title, calendar, start / end / all day / time zone, Repeat, location,
  reminder, show as, private, categories, description: an existing one shows
  in the safe email frame until you choose to edit it), `QuickCreate`,
  `AskScope`, `CalendarDialog` (new / rename / delete calendar),
  `fields/DateField`, `TimeField`, `RecurrenceField`.  The time grid drags
  events (move, also across days; resize by the bottom edge) and drags out
  new ones (15-minute steps, an outline while dragging, optimistic update).
  Meetings you were invited to aren't editable yet (C3).
- **Demo**: demo calendars can be edited (series get ten occurrences).

### C3 delivered (and C2's leftovers)

- **Core**: `EventInput.attendees` (`Invitee`: name, address, required /
  optional / resource) and `online_meeting`; `Calendar.online_meetings`
  (Graph `allowedOnlineMeetingProviders` has `teamsForBusiness`; migration
  025).  `EditScope::Following` splits a series (`MailService::split_series`):
  the series ends the day before the occurrence (`set_recurrence`), and an
  edit creates a new series there with the changes (body and attendees
  carried over; a counted series keeps the count left).  From the first
  occurrence it's the whole series.  Meetings you were invited to change
  only reminder, show as and categories (`update_personal`).  Deleting a
  meeting you organise cancels it with a note (`cancel_event`).  New calls:
  `respond_to_event` (`RsvpInput`: accept / tentative / decline, note,
  send or not, proposed time), `free_busy` (`getSchedule`, 30-minute
  view), `suggest_people` (`Store::address_book` from cached mail, plus
  Graph `/me/people`; `People.Read` added to the sign-in scopes, the C2 set
  first in the step-down), `meeting_invite` (`MailProvider::meeting_invite`:
  Graph `/messages/{id}/microsoft.graph.eventMessage?$expand=event`; other
  mail fails the cast and counts as no meeting), `snooze_reminder` /
  `dismiss_reminder` (`reminders_shown.snooze_until`; the clock wakes for
  snoozes; Graph `snoozeReminder` / `dismissReminder`, best effort).
- **Frontend**: `fields/AttendeesField` (chips, suggestions, typed
  addresses), `SchedulingAssistant`, `AnswerDialog` (note, send, propose a
  time, whole series; mounted in AppShell so the mail bar can use it),
  `AskScope` (this / this and following / series; cancellation note),
  `viewer/InviteBar` (on Outlook meeting emails: answer, clashes, show in
  calendar; cancelled meetings offer Remove from calendar),
  `ReminderStack` + `stores/reminders.svelte.ts` (Join, Snooze, Dismiss).
  The peek answers invitations (and has Cancel meeting for your own).
  Events drag between days in Month and along the all-day strip; only your
  own events (not invitations) can be dragged.
- **Tweaks**: custom colors for folders and calendars (the color row's
  rainbow swatch opens the color picker through `ColorPickerHost`);
  calendar lists fold per account (`calendar_prefs.collapsed`); UI says
  Color.

### C4 delivered

- **Core** `calendar/ical/`: iCalendar parsed into components and
  properties that keep their raw values (other clients' properties survive
  an edit), folded / unfolded, TEXT escaping; `DateValue` (date, floating,
  UTC, TZID), `Zones` (IANA and Windows names, `/mozilla.org/.../Area/City`
  paths, `X-LIC-LOCATION`, else the `VTIMEZONE`'s own rules as a custom
  zone), `vtimezone()` (yearly rules from chrono-tz's changes, checked
  against chrono-tz for several zones); VEVENT ↔ event (organizer /
  attendees / your answer, `TRANSP` + `X-MICROSOFT-CDO-BUSYSTATUS`, `CLASS`,
  alarms, join links from `CONFERENCE` / Teams / Zoom / Meet / Zoho Meeting
  URLs, `X-ALT-DESC` HTML), `RRULE` ↔ `Recurrence` (unsupported patterns
  read as none), iTIP `REQUEST` / `CANCEL` / `REPLY` / `COUNTER` and the
  email text around them.  `CalendarProvider` gains `add_invitation` and
  `apply_reply`; `OutgoingMessage.calendar` (a `text/calendar; method=`
  alternative plus `invite.ics`, built by the SMTP code).
- **`crates/caldav`**: `Dav` (reqwest, Basic auth with the account's
  password, sent only to a host that asks for it (401) and only over HTTPS
  or to this computer, so guessed addresses don't get it; redirects
  followed by hand so the method and body survive, HTTPS never
  downgraded), quick-xml multistatus.  Discovery: the start
  URLs (account setting, else Zoho's or well-known ones), principal →
  `calendar-home-set` → calendars (VEVENT-capable, privileges, Apple
  colour, ctag / sync-token); calendar URLs given one by one work too.
  Ids: a calendar is its collection path, an event its UID, an occurrence
  `uid#<original start in UTC>` (all-day: `uid#YYYYMMDD`).  Sync: the
  calendar's ctag / sync-token is compared with the cursor's (with the
  window), else the window is listed (`calendar-query` with a time range;
  fallbacks: PROPFIND + `calendar-multiget`, then GET one by one), series
  expanded locally with `rrule` in wall-clock time (DTSTART always counts,
  EXDATE / RDATE, own copies by RECURRENCE-ID), etag as every occurrence's
  change key.  The cursor keeps UID → object URL and etag; edits look an
  object up there or by a UID search.  Edits fetch the object, change it,
  and PUT with `If-Match`: an occurrence gets its own copy, a deleted one an
  EXDATE; a new series time or pattern drops the old exceptions, otherwise
  text changes reach copies that matched the series.
- **Meeting emails**: Tokushi sends them itself and marks the events
  `SCHEDULE-AGENT=CLIENT` (attendees on your meetings, the organizer on
  invitations), so a server that schedules (Xandikos claims to, without
  emailing anyone) doesn't send them too: invitations and updates to the
  attendees, cancellations to people taken off, answers and proposals to
  the organizer.  Before deleting a meeting that isn't marked yet on such a
  server, it's marked first.  Free / busy uses the scheduling outbox when
  the server has one; your own busy times come from the cache, others
  without an answer show "Free/busy isn't available".
- **Mail side**: the IMAP parser keeps a message's `text/calendar` part (or
  an attached `.ics` with a `METHOD`) as `messages.calendar_data`
  (migration 026; `''` none, NULL cached before, looked for again only for
  likely invitations).  `meeting_invite` reads it for non-Graph accounts:
  the event in your calendar by UID, else the email's own copy
  (`in_calendar: false`); an answer to your meeting is recorded on it.
  `respond_to_invite` puts an emailed invitation into the account's main
  calendar with your answer (declined: not kept) and tells the organizer.
- **Frontend**: the invite bar works in every account (after the body has
  loaded, for non-Outlook ones), "Not in your calendar yet" until answered;
  Gmail invitations are shown, not answered (C5).  The sidebar shows CalDAV
  password errors and "No calendar server found" with a link to Settings →
  the account → Calendar (`calendar_url`, one or more CalDAV URLs;
  `set_calendar_url` restarts the account's calendar).  IMAP accounts can
  add / rename / delete calendars; Zoho's CalDAV can't add calendars, so
  it's hidden there.
- **Not done**: the sync-collection REPORT (the token only says whether to
  list again), DNS SRV discovery, Digest auth (Baïkal's default; Basic
  works), `RANGE=THISANDFUTURE` exceptions, `VTODO`s.  Open questions about Zoho: whether its well-known URL lists every
  calendar (one report says it no longer does; per-calendar URLs then go in
  the setting), whether it honours `SCHEDULE-AGENT=CLIENT`, and its
  time-range queries.

### Sign in with Google (C5)

- One Google Cloud project for Tokushi with an OAuth client of type
  **Desktop app**, loopback redirect (`src-tauri/src/loopback.rs`) and PKCE.
  Google treats a desktop client's secret as not confidential and requires
  it in the token exchange, so it goes in the repo next to the client ID
  (allow-listed for gitleaks).
- Scopes: `https://mail.google.com/` (IMAP / SMTP; **restricted**),
  `https://www.googleapis.com/auth/calendar` (**sensitive**), `openid email
  profile`.
- Verification is free: verified domain, a homepage and privacy policy on
  it (with the Limited Use disclosure), a demo video and scope
  justifications. Restricted scopes also need a paid yearly third-party
  security assessment (CASA) when an app stores or transmits the data
  through servers. Tokushi only talks to Google from the user's machine
  (no Tokushi server), which should keep it out of the assessment; say so
  plainly in the submission. Google decides during review.
- Until verified, publishing status "In production" (unverified): a warning
  screen and a 100-user cap, but refresh tokens don't expire (Testing mode
  tokens expire after 7 days).
- Before C5 starts: create the project and client, set up the consent
  screen, verify the domain.

## Open-source release

Before making the repo public:

- **License.** ✅ AGPL-3.0-or-later (2026-11-27): `LICENSE`, `license` /
  `authors` / `repository` in the workspace `Cargo.toml`, `package.json`,
  and `bundle.license` / `licenseFile` / `publisher` / `copyright` in
  `tauri.conf.json`.
- **Dependency licenses.** ✅ `scripts/third_party_notices.py` writes
  `THIRD-PARTY-NOTICES.md` (Rust normal dependencies on Linux and Windows +
  non-dev npm packages; one license per dual-licensed package; identical texts merged;
  fails on a license outside its GPLv3-compatible allow-list or a missing
  text). 22 crates ship no license file and get the standard text with
  their authors. The bundles carry `LICENSE` and the notices as resources.
- **README.** ✅ Slim `README.md` (install, build, accounts, license,
  releasing) with screenshots in `docs/screenshots/` (taken in `npm run demo`): `main.png`, `reply.png`, `links.png`, and `themes.webp` built by `scripts/readme_animation.py`.
- **Release workflow.** ✅ `.github/workflows/release.yml`: a `v*` tag
  (must match `tauri.conf.json`'s version) builds deb/rpm/AppImage on
  ubuntu-22.04 and the Windows `.exe` / `.msi` on windows-latest with
  `tauri-action` into one draft release. First run: v0.1.0 (2026-11-28).
  Signed for the updater, with `latest.json` (see **Updates** above); the
  updater only sees a release once it's published, and only while the
  repo is public (GitHub serves private release files only with a token).
  The release notes (Settings → Updates → What's new opens them) are the
  description of the PR that merged the tagged commit into `main` (the
  dev → main release PR), then which download to pick; write that PR as a
  user-facing list of what's new. `tauri-action` 1.0 (since #8) points
  `latest.json` at `api.github.com/.../releases/assets/<id>`: check that an
  update still downloads before relying on it.
  `.github/workflows/ci.yml` runs on PRs into `main` only: `npm run check`,
  `cargo test` and a check that `bindings.ts` and the notices are up to date
  on Linux, and `cargo test` on Windows. `main` requires both to pass.
- **Secrets / history check.** ✅ gitleaks 8.30.1 over all 89 commits:
  no leaks (2026-11-27). Only public OAuth client IDs belong in the repo.
  Check docs for personal details (`commands.md` is a quick reference and stays).
- Versioning: bump `version` in the workspace and `tauri.conf.json` per
  release.

## Later

- **FOLLOW-UP: Sign in with Google for Gmail** (user asked 2026-11-27; now
  planned as C5, see **Calendar**).
  Needs a Google Cloud OAuth client (Desktop app type) created in the
  user's own Google account, publishing status "In production" (Testing
  mode refresh tokens expire after 7 days; unverified apps show a warning
  and are capped at 100 users). Google requires a loopback redirect
  (`http://127.0.0.1:<port>`), not `tokushi://`; reuse
  `src-tauri/src/loopback.rs`. Scope `https://mail.google.com/` for
  IMAP/SMTP XOAUTH2.
- **FOLLOW-UP: Higher contrast themes** (user asked 2026-11-28; first pass in the **Contrast** row). Text should
  be easier to read, mainly in the email list (`MessageListItem.svelte`):
  sender, subject, preview and date. Either raise contrast in the existing
  themes (`src/lib/themes.ts`, tints in `src/app.css`) or add high-contrast
  variants; aim for WCAG AA (4.5:1) on body text in light and dark.
- **Windows code signing** (optional). Unsigned installers get SmartScreen's
  "Windows protected your PC" on first run. Azure Trusted Signing (about
  $10/month, identity verification) or an OV certificate; `tauri-action`
  signs with `bundle.windows.signCommand` or the certificate settings.
- **Gmail OAuth (phase 6, now C5).** See **Sign in with Google (C5)** for
  the client, scopes and verification. Until then Gmail uses an app
  password (requires 2-Step Verification). Consider the
  Gmail IMAP extensions (`X-GM-MSGID`, `X-GM-LABELS`) to dedupe messages that
  appear in several label folders.
- **Zoho OAuth.** Zoho Mail currently uses an app password. Org accounts use
  `imappro.zoho.<region>` / `smtppro.zoho.<region>`; the preset defaults to
  `.com` and is editable under Advanced.
- **Graph push.** Change notifications need a public HTTPS endpoint, so
  Outlook keeps delta polling (Inbox every minute) on desktop.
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
  edit an applied migration (sqlx checksums them).  sqlx runs SQLite
  migrations inside a transaction (even with `-- no-transaction`), where
  `PRAGMA foreign_keys` can't change: a table rebuild that must not trigger
  `ON DELETE CASCADE` goes in `Store::migrate` instead (see
  `unique_by_address_and_kind`).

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
| Browser sign-in (localhost redirect; `tokushi://` deep-link fallback) | `src-tauri/src/oauth.rs`, `loopback.rs` |
| Frontend API | `src/lib/api/index.ts` (+ generated `bindings.ts`) |
| Translation (detection, model downloads; the engine runs in `public/bergamot/`) | `crates/translate/src/`, `src/lib/translate/`, `src/lib/stores/translate.svelte.ts` |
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
  retried using `Retry-After`. Each account has at most 4 requests in
  flight (`MAX_CONCURRENT` in `crates/graph/src/client.rs`; Outlook's
  per-mailbox limit, where every request in a `$batch` counts).
  **Mark all as read** runs in the background (`MailService::mark_folder_read`
  returns once the cache is updated; `mark_read_progress` events, a Stop
  button in the message list): Graph lists the unread ids newest first,
  then PATCHes them in `$batch`es of 4 at most every 0.3 s (under 10,000
  requests per 10 minutes), waiting out throttling. Sign-in asks for `Mail.ReadWrite`,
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
  migration 019) over subject, sender, preview and cached body text.
  `search::ParsedSearch` turns the box into SQL on `messages` (FTS5 for
  words, phrases and column filters; LIKE for inner wildcards, recipients
  and attachment names via `json_each`; dates in local time) and into KQL
  for Graph's `$search`, which caches new hits (pruned later if outside the
  window). Ctrl+F in the UI.
- **IMAP sessions** are replaced after 20 minutes, and a SELECT without
  UIDVALIDITY is treated as a dead connection (a new Zoho account's
  session returned empty replies). A message the pooled connection doesn't
  return is asked for once more on a new connection before it counts as
  gone (Zoho sessions can keep an old view of a folder).
- **Undo.** `delete_message` returns a `DeletedMessage`; `undo_delete` moves
  it back from Trash. The local row (id, tags, body) moves with the message
  (`Store::move_local`): Graph reports the moved id, IMAP finds it in the
  destination by Message-ID (`MailService::move_tracked`). Without a
  Message-ID it re-syncs under a new id. The frontend keeps an undo
  stack (`src/lib/stores/undo.svelte.ts`): Ctrl+Z or the toast.

- **Conversations.** `messages.conversation_id` (migration 020) is Graph
  `conversationId`, or for IMAP the thread's root Message-ID (first entry of
  `References`, else `In-Reply-To`, else its own Message-ID).
  `MessageSummary.thread_count` counts the conversation across folders
  (Sent included; Trash, Junk and Drafts not; copies under several Gmail
  labels once). The list folds messages into one row per conversation
  (`groupConversations` in `src/lib/messageList.ts`); `list_conversation`
  loads the rest for the expanded rows and for "You replied on …" (the next
  message in the conversation, when you sent it). Setting: Reading → Group
  by conversation.
- **Replies quote the original** (`crates/core/src/reply.rs`): Outlook's
  markup (`appendonsend`, `divRplyFwdMsg`) with From / Sent / Subject, then
  the original body with its stylesheets; the original's cached `cid:`
  images go along as inline parts. SMTP replies send `References: <root>
  <parent>`. Graph drafts still come from `createReply`; images it didn't
  copy are added as inline attachments.
- **Inline images** (`crates/core/src/inline.rs`): `data:` images in
  outgoing HTML become `cid:img-<hash>@tokushi` inline parts (SMTP
  `multipart/related`; Graph inline `fileAttachment`s). A picture pasted
  in WebKitGTK isn't in the paste event; the engine pastes it as a
  `blob:` image, which the editor reads back into a `data:` URI
  (`PastedImages`, `editorExtensions.ts`; the app's `connect-src` allows
  `blob:` for that). Sent as `blob:`, Outlook blanked it (`src=""`).

- **All Inboxes.** `folderStore.activeFolder = UNIFIED_FOLDER`; the
  message list's context carries `sources` (one Inbox per included account)
  and reads `list_unified_messages` / `search_unified_messages`. Messages,
  conversations (`threadKey` = account + conversation id), replies and
  drafts all use the message's own `account_id`, not `activeAccountId`.
- **Sidebar prefs.** Which folders are favorites is per account
  (`folder_prefs.favorites`); their order in Favorites is one list across
  accounts (`favorite_order`, keys `<account id>/<folder id>`), independent
  of account order, which only places favorites the list doesn't have yet
  (`mergeFavoriteOrder`). An account's own favorites follow the same order.
  An account's chevron shows its other folders (`moreExpanded`). Account
  order is `account_order`; remembered list groups (`pinned:<account id>`,
  `pinned:unified`) are `list_prefs`.
- **Context menus.** `contextMenu.open(event, items)` (`src/lib/stores/contextMenu.svelte.ts`)
  shows `ContextMenu.svelte` (mounted once in AppShell); the menus are
  built in `src/lib/menus.ts`. Icons: `src/lib/components/ui/icons.ts`.
  Folder colours are `folder_prefs.<account>.colors`.
- **Folder changes** (`MailService::create_folder` / `rename_folder` /
  `move_folder` / `delete_folder`) hold the account's folder lock
  (`Store::lock_folders`), which the sync engine also takes while it lists
  and caches folders, so a list fetched before a rename can't be cached
  over it. IMAP ids are paths: a rename or move returns the changed ids,
  `Store::remap_folder_ids` moves the cached mail, cursors and drafts to
  them, and `FoldersChanged.renamed` carries them to the UI, which moves
  favorites, order, colours and the open folder along
  (`folderStore.applyIdChanges`) before re-reading the list. Mail a running
  sync writes under an old id is dropped by the next `replace_folders`.
  IMAP operations list the mailboxes first, so a retry after a dropped
  connection finds the work done (`crates/imap/src/folders.rs`).
- **Reply quoting.** The quote is never part of the editor's text: the
  compose pane shows `get_reply_quote` (the HTML `quote_original` will
  append) in a frame under the editor, and the backend adds it once when
  saving the server draft and when sending.
- **Outbox.** `send_message` queues (`MailService::send` in `crates/core/src/outbox.rs`) and returns at once; scheduled mail is first handed to the server where the provider `can_schedule` (more than 2 minutes ahead; retried every 5 minutes after a network failure, not after the server refuses the time; Tokushi sends it otherwise), and then only marked sent when due; `cancel_send` / `reschedule_send` take a held message back first (`take_back`). `recover_outbox` runs before the UI starts: interrupted hand-overs and take-backs wait again, interrupted sends fail (listed once by `list_outbox` so the UI can say so); a task per message waits for `send_at` by the wall clock (15 s steps, so a suspended computer doesn't hold it back), claims the row (`queued` → `sending`; `cancel_send` deletes only a `queued` row, so the two can't both win), sends, and reports through `CoreEvent::OutboxChanged`. Sent rows are deleted; failed ones keep the error until the draft is sent again or discarded. Drafts with a waiting or sending row aren't listed, and their server upload is skipped. The frontend matches events to its entries by draft id (events can beat the command's reply).
- **Colours** (`src/lib/emailColors.ts`): outgoing HTML drops black, white
  and near-black/white greys (the reader's default text colour) and darkens
  pale tints, since HTML copied from a dark-mode view bakes in colours that
  vanish on white and that Outlook's dark mode turns dark.
- **Reporting.** `report_message(id, kind)` moves to Junk (junk, phishing)
  or the Inbox (not junk) through `MailProvider::report_message` and returns
  a `DeletedMessage` token, so undo is `undo_delete`. Graph may file a
  report somewhere other than the folder asked for (e.g. phishing in Deleted
  Items): the provider returns where it went, and the service tracks it
  there. Frontend: `messageStore.report` (shares `removeMany`),
  `reportItems` in `src/lib/messageActions.ts`. Phishing reports are also
  forwarded when the account's `phishingReportTo` (settings blob,
  `accounts.<id>`) is set; the backend reads it there, like Block
  attachments.
- **Links.** `openEmailLink` always confirms web links (`LinkWarning.svelte`);
  `src/lib/linkCheck.ts` works out the real destination and the warnings.
  The wrapper's address (Safe Links) is what opens, so its checks still run.
- **Prefs safety.** `writePref` does nothing until `loadPersistedState`
  succeeded, and the stores that save whole blobs (settings, folder prefs,
  tag lists, list prefs) only save once hydrated. A dev hot reload of a
  store module creates a fresh, unhydrated instance; before this guard its
  defaults overwrote the saved settings (a signature was lost and restored).
- **Received attachments.** `messages.attachments` (migration 022) caches
  the file list as JSON (`MessageAttachment`; NULL = not listed yet), filled
  when the body is fetched (`FetchedBody.attachments`) or by
  `list_attachments`; once listed it decides `has_attachments`. Graph lists
  file and item attachments (items download as `.eml`), not inline images;
  IMAP parses the downloaded message and uses each file's position as its
  id, so opening or saving downloads the message again. IMAP sync guesses
  `has_attachments` from a top-level `multipart/mixed` until the message is
  opened. "Open" writes to `<cache>/attachments/<message id>/` (cleared at
  start) and opens with the default app (executable kinds are refused:
  `src-tauri/src/files.rs`); "Save" writes to Downloads with a free name.
- **Older mail on request.** At the end of a fully loaded folder whose
  server count (`folders.server_total`, from IMAP EXISTS / Graph
  `totalItemCount`) is above what's cached, the list offers "Load older
  messages from the server": `fetch_older` gets 50 messages older than the
  oldest cached one, stored with `keep_until` = now + 1 day so prunes leave
  them until then.
- **IMAP drafts.** Found by `X-Draft-Id` and by the UID kept in
  `drafts.remote_id` (a draft taken over from elsewhere starts with its
  copy's UID). After APPEND the copy is found by its header, flagged
  `\Seen \Draft` (async-imap's APPEND takes no flags and doesn't return
  the UID) and its UID kept; sending or discarding removes it
  (`discard_draft`, after any upload in progress).
- **Draft bar.** Shows the drafts being worked on. Closing one with Save
  sets `drafts.closed` (`set_draft_closed`): it leaves the bar but stays in
  Drafts and its conversation, and opening it again puts it back. A new
  email only saved here (no recipient or subject yet, or not uploaded)
  stays in the bar, the only place to open it.
- **Attachments.** Files are stored in `draft_attachments` (no foreign key:
  a file can be attached before the draft is first saved) and loaded by
  draft id when saving the server draft or sending. Graph keeps the server
  draft's files in step by name (`sync_files`); messages with files are
  always sent through a draft. Forward copies the original's files onto the
  draft (`forward_attachments`, provider `fetch_attachments`).
- **Recipients.** `messages.to_addresses` / `cc_addresses` (`Name <addr>,
  ...`, see `format_addresses` / `parse_addresses`) come from Graph
  `toRecipients` / `ccRecipients` and the IMAP envelope; reply-all uses them
  (`src/lib/addresses.ts`) and the quote header shows them.
- **Email display security** (`src/lib/emailHtml.ts`). Bodies are parsed
  and cleaned (never regex), then wrapped with a per-frame
  Content-Security-Policy: `script-src 'nonce-…'` (only Tokushi's bridge,
  dark-mode and height scripts), `connect-src`/`frame-src`/`form-action`
  `'none'`, and remote `img`/`style`/`font`/`media` sources only when
  `messageStore.remoteAllowed` (setting, trusted sender, "Show images",
  or your own mail). The frame bridge only forwards trusted (`isTrusted`)
  input. Links open through `openEmailLink`: http(s) in the browser (with
  the mismatch warning in `linkGuard`), `mailto:` as a new email, anything
  else ignored. `srcdoc` frames also inherit the app's CSP, so
  `tauri.conf.json` sets `dangerousDisableAssetCspModification` for
  `script-src` and `style-src`: in release builds Tauri otherwise adds
  hashes/nonces there, which turns off `'unsafe-inline'` and blocks the
  frame's theme styles and scripts (dev builds don't do this, so it only
  showed once installed).
- **Tray** (`src-tauri/src/tray.rs`). Tauri's `tray-icon` (Linux:
  libayatana-appindicator, a deb dependency). The frontend sends Settings →
  Window & tray (`closeToTray`, default on; `minimizeToTray`, default off)
  with `set_window_behavior`; `on_window_event` hides the main window on
  close, and on minimize where it's reported (a `Resized` event with
  `is_minimized`). GTK on Wayland is never told about minimizing, so the setting is disabled there (`window_support`). Without a
  tray icon the window closes normally. Linux trays only show the menu (no
  click events). Tray Quit, Ctrl+Q (`quit_app`) quit; launching again shows
  the hidden window (single-instance).
- **Window state** (`src-tauri/src/window_state.rs`). `tauri-plugin-window-state`
  keeps the main window's size, position and maximized state in
  `.window-state.json` in the app's config folder (not visibility). The
  plugin writes it on exit; `on_window_event` also writes it on close and
  on focus loss, except while minimized.
- **Color themes** (`src/lib/themes.ts`, tints in `src/app.css`). Light /
  dark is `data-theme` on `<html>`, the tint `data-tint` (none for Washi).
  Each tint overrides the surface, text and accent variables in a dark block
  (`:root[data-tint=…]`) and a light one (`:root[data-theme="light"][data-tint=…]`);
  values come from the Foundry app's palettes. Emails shown dark get the
  tint's background, text and link colors (`EmailFrameOptions.palette`,
  read by the dark reader as `window.__tokushiTheme`). `index.html`
  paints last session's background (`localStorage['tokushi.paint']`).
- **Dark emails** (`src/lib/dark-reader/inject.js`), after Outlook on the
  web. Each element's computed text colour is compared with the dark
  background, then its background with that text; a pair under 4.5:1 gets
  its lightness mirrored in CIELAB (a and b kept). White becomes the tint's
  background and black its text colour. All colours are read before any is
  written. Unlike Outlook, pale borders are dimmed and ones darker than the
  background lightened, unless the email has dark styles of its own
  (`window.__tokushiOwnDark`). `settleColorScheme` in `emailHtml.ts` turns
  the email's `prefers-color-scheme` queries into always / never true ones,
  as the webview answers them with the system's theme.
- **Block attachments.** `general.blockAttachments` in the `settings`
  pref. The viewer lists names only (`AttachmentBar` `blocked`), forward
  skips the original's files, and `MailService::attachment_file` /
  `forward_attachments` refuse while it's on (an unreadable pref counts as
  on). IMAP still downloads the whole message to show its body
  (attachments included, in memory only); nothing is written to disk.
- **Demo mode** (`crates/demo`, `src-tauri/src/demo.rs`). `npm run demo`
  builds with the `demo` feature and `src-tauri/tauri.demo.conf.json`
  (identifier `com.tokushi.mail.demo`, so its own data folder and
  single-instance lock). It refuses to start under any other identifier,
  seeds two accounts into an empty database, keeps secrets in memory and
  gives every account a `DemoProvider`: an in-memory server where flags,
  tags, moves, deletes, drafts and sending work until the app quits. Each
  launch re-dates the mail relative to now. `demo:reset`
  (`TOKUSHI_DEMO_RESET`) deletes the demo's data folder first. A
  `compile_error!` stops a release build with the feature. All names use
  `.example` domains (a test checks).
- **Store transactions** start with `BEGIN IMMEDIATE` (`Store::write_tx`):
  with a deferred `BEGIN`, a transaction that read before writing failed
  at once when another connection had written meanwhile, despite
  `busy_timeout`.
- **Push (IMAP IDLE)** (`crates/core/src/sync/push.rs`,
  `crates/imap/src/idle.rs`). `SyncManager::start` spawns a push task
  next to each engine when the provider `supports_push` and the account
  isn't manual. It calls `wait_for_change(inbox)` in a loop and sends
  `Trigger::Inbox` on a change, which the engine runs as the quiet Inbox
  sync (also mid-cycle, even if the cycle already did Inbox). The IMAP side
  keeps a third connection with Inbox EXAMINEd, re-enters IDLE every
  5 minutes (so a dead connection is noticed), and after a reconnect
  compares EXISTS with the last count to catch mail that arrived while
  disconnected. A server without IDLE stops push for that account (polling
  only); failures back off 15 s → 5 min.
- **Packaging.** `src-tauri/tokushi.desktop` is the desktop entry template
  for deb and rpm (`Exec=tokushi %u` so `tokushi://` links reach the app).
  Dev builds write `~/.local/share/applications/tokushi.desktop` (no
  `StartupWMClass`, so an installed `Tokushi.desktop` wins). Dev and
  installed builds share the same data, keyring entries and
  single-instance lock: run one at a time.
- **WebKitGTK on Wayland.** The app sets `WEBKIT_DISABLE_DMABUF_RENDERER=1`
  unless it's already set: with the DMABUF renderer the window could stay
  blank (the page rendered, nothing reached the screen).

Tests: `cargo test --workspace` covers the store (including migration 016 on
old-shape data), the sync engine with a fake provider, IMAP sync helpers,
pool error handling, SMTP message building, and auth token handling. There is
also an ignored test to check migrations against a copy of a real database:
`TOKUSHI_DB_COPY=/dir/with/db cargo test -p tokushi-core real_db -- --ignored --nocapture`.

Known gaps:

- IMAP's paperclip is a guess until the message is opened (signed mail with
  files is missed; `multipart/mixed` without files shows one).
- IMAP downloads the whole message to open or save one file.
- Files save to Downloads (no "Save as" dialog: that needs
  `tauri-plugin-dialog`).
- Older mail loaded on request is pruned a day later (or by a fresh Graph
  delta round).
