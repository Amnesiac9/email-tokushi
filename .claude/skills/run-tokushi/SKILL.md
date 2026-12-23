---
name: run-tokushi
description: Run, drive and screenshot the Tokushi email client (mail and calendar views) headlessly. Use when asked to run the app, take a screenshot, check a UI change, see the calendar or mail view, or confirm a frontend change renders. Starts Vite, mocks the Tauri backend with demo data and drives it with Playwright Chromium, or with WebKitGTK (the Linux app's engine) offscreen for WebKit-only behavior.
---

# Run Tokushi (headless screenshots)

Tokushi is a Tauri 2 desktop app (Svelte 5 frontend, Rust backend). The real
window can't be driven from an agent session (Wayland, no xvfb / xdotool),
so the agent path runs **the real frontend** in headless Chromium with the
Tauri bridge (`window.__TAURI_INTERNALS__`) replaced by `mock.js`, which
serves fictional accounts, mail, calendars and events dated around today.
`driver.mjs` starts Vite, runs a list of steps (switch views, click, press
keys) and saves screenshots.

Paths below are relative to the repo root.

## Prerequisites (once per machine)

Playwright lives outside the repo, so `package.json` doesn't change:

```bash
npm install --prefix ~/.cache/tokushi-run playwright@1.49.1
PLAYWRIGHT_BROWSERS_PATH=~/.cache/tokushi-run/browsers ~/.cache/tokushi-run/node_modules/.bin/playwright install chromium
```

(about 100 MB; another location: set `TOKUSHI_RUN_HOME`). The repo's own
`node_modules` must be installed (`npm install`) for Vite.

## Run (agent path)

```bash
node .claude/skills/run-tokushi/driver.mjs
```

With no steps it saves `mail.png` and `calendar.png` (week view) to
`$TMPDIR/tokushi-shots/` (`--out DIR` for elsewhere). **Look at the
screenshots** (Read the PNG).

Steps run in order, e.g. open a message, then the calendar, an event's peek
and the month view:

```bash
node .claude/skills/run-tokushi/driver.mjs \
  shot:mail 'click:.msg-item >> nth=0' shot:mail-open \
  calendar shot:week 'click:.ev.block:has-text("Brand workshop")' shot:peek \
  key:Escape view:month shot:month
```

The mock has three accounts: Outlook (`kumostudio`, Graph calendars), Gmail
(`hoshi`, no calendars yet) and Zoho (`riveradesign`, CalDAV calendars, and
an emailed invitation in its Inbox that isn't in the calendar yet:
`'click:text=riveradesign >> nth=0' 'click:text=Portfolio review >> nth=0'`
shows the invite bar; Accept puts it in the calendar). Two Outlook emails
offer Add to calendar: `Zoom link` (a Zoom invitation pasted as text) and
`Your ticket: Type & Layout workshop` (an attached `workshop.ics`; its
calendar button opens Import events). `Roadmap for January` suggests a time in
its text (the bar offers to schedule it). In the editor, `teh`, `recieve`,
`tomorow` and `zxqv` (no corrections) count as misspelled. A French email in the
Outlook Inbox (`'click:.msg-item:has-text("Devis pour le salon") >> nth=0'`)
shows the translate bar; the engine is faked (a phrasebook), and the first
translation "downloads" for about a second.

Light theme, another size, and mock flags (`?rail` = icon bar setting,
`?autherror` = calendar sign-in errors on Outlook and Zoho, `?empty` = no accounts,
`?senddelay` = the Outlook account delays sending by 10 s, `?signature` = the
Outlook account has a signature, for new emails only, `?senders` = 40 senders
whose remote images always load, `?pinthread` = a pinned message with a newer
reply in its conversation, `?g.KEY=VALUE` = any general setting, e.g.
`?g.tagStyle=chips`, values read as JSON when they parse):

```bash
node .claude/skills/run-tokushi/driver.mjs --scheme light --size 1280x720 \
  --query '?rail&autherror' calendar key:Control+Alt+4 shot:rail-auth-month
```

Steps: `shot:NAME` (or `shot:NAME@x,y,w,h` to clip), `mail` / `calendar`
(Ctrl+1 / Ctrl+2), `view:day|workweek|week|month`, `click:SEL`, `rclick:SEL`,
`hover:SEL`, `key:COMBO`, `type:TEXT`, `wait:MS|SEL`, `eval:JS` (prints
JSON; `window.__calls` lists the backend commands the page called),
`drag:SEL@dx,dy` (press, move by dx,dy px, release; `@dx,dy@px,py` grips
at px%,py% of the element, e.g. `@0,48@50,95` for an event's bottom edge),
`hold:SEL@dx,dy` + `release` (to screenshot mid-drag).  In an `eval:`
step, `window.__emit(payload)` sends a core event to the page, e.g. a due
reminder (see the top of `mock.js`), and `window.__emitTauri(name, payload)`
any Tauri event, e.g. a file dropped from the file manager on Linux:
`__emitTauri('tauri://drag-drop', { paths: ['/home/a/report.docx'], position: { x: 0, y: 0 } })`
after a `text/uri-list` drag over the draft.
Selectors are Playwright's (`:has-text()`, `>> nth=0`). Useful ones:
`.msg-item` (message rows), `.ev.block` / `.ev.bar` (timed / all-day
events), `.cal-row` (calendar checkboxes), `.switch-btn` (Mail / Calendar
switcher), `.view-btn`.

Search (Ctrl+F) uses a small stand-in for the backend's parser (words,
`from:`, `to:`, `subject:`, `has:attachment`, `is:unread`; close matches
for `from:`), so the result tabs, highlights and suggestions can be seen;
the real parsing is tested in `cargo test -p tokushi-core search`.

Sending goes through the mock's outbox: queued, sending, then a copy in
Sent (its `folder_changed` comes 1.5 s later); a To address containing
`fail` fails instead.  "Re: Sprint retro agenda" is a two-message
conversation (`.msg-thread-toggle` expands it).

The driver exits 1 on an uncaught page error and prints console errors
(`TOKUSHI_STACK=1` prints page errors with their stack).
It stops the Vite it started; `--keep-server` leaves it up for faster
repeat runs (it prints the `kill -- -PID` to stop it), and a later run
reuses a server already on the port.

## Real WebKitGTK (the Linux app's engine)

`driver.mjs` is Chromium. For what only WebKit shows (selection painting,
list markers, CSS support, drag and drop quirks), `webkit.py` loads the same
page (Vite + `mock.js`) in WebKitGTK 4.1, the engine of the Linux app, in an
offscreen GTK window: nothing appears on screen, but GTK needs the desktop
session's display to start (not for CI). Needs `python3-gi` and
`gir1.2-webkit2-4.1` (there with Tauri's Linux build dependencies).

```bash
python3 .claude/skills/run-tokushi/webkit.py --out $TMPDIR/wk \
  'click:.compose-btn' wait:800 \
  "js:const ed = document.querySelector('.ProseMirror').editor; ed.commands.setContent('<p>Hi</p><ol><li><p>one</p></li></ol>'); ed.commands.focus(); ed.commands.selectAll(); 'ok'" \
  wait:200 shot:selection
```

Steps: `js:CODE` (evaluates it, prints the last statement's value as
JSON), `click:CSS` (`document.querySelector(CSS).click()`), `wait:MS`,
`shot:NAME`. Options as the driver's: `--out`, `--query`, `--size`,
`--scheme dark|light` (Adwaita, so the desktop's theme doesn't decide),
`--port`, `--keep-server` (it starts Vite when nothing is on the port, and
reuses a running one). Exits 1 when a step throws or the page reports an
uncaught error.

- There's no real mouse or keyboard: drive the page from `js:` steps. The
  compose editor's TipTap instance is `document.querySelector('.ProseMirror').editor`
  (`setContent`, `setTextSelection`, `commands.*`).
- Screenshots are at the desktop's scale (2880x1800 for 1440x900 on a 2x
  screen): crop at twice the CSS pixels.
- Events such as `selectionchange` arrive after a step returns: read their
  effect in a later step (after a `wait:`).
- Snapshots are software-rendered (`WEBKIT_DISABLE_COMPOSITING_MODE`,
  set by the script: without it WebKitGTK can't create a GL context
  offscreen).

## When the frontend calls a new command

`mock.js` answers by command name (snake_case, as in
`src/lib/api/bindings.ts`); anything without a handler returns `[]`
(`list_*`, `load_*`) or `null`. If a screen comes up empty or the driver
prints `Cannot read properties of null`, add a handler for that command
with the shape from `bindings.ts`. Argument names are the camelCase ones
from `bindings.ts` (`get_message_body` gets `{ messageId }`, not `{ id }`).
After changing Rust commands or DTOs, regenerate the bindings first:
`cargo test -p tokushi export_bindings`.

## A real CalDAV server (backend)

The CalDAV provider (`crates/caldav`) has a test that works against a real
server; a local Radicale in Docker is enough (it accepts any password with
this config):

```bash
mkdir -p ~/.cache/tokushi-run/radicale && printf '[server]\nhosts = 0.0.0.0:5232\n\n[auth]\ntype = none\n\n[rights]\ntype = owner_only\n\n[storage]\nfilesystem_folder = /data/collections\n' > ~/.cache/tokushi-run/radicale/config
docker run -d --name tokushi-radicale -p 127.0.0.1:5232:5232 -v ~/.cache/tokushi-run/radicale/config:/config/config:ro tomsquest/docker-radicale:latest
TOKUSHI_CALDAV_URL=http://127.0.0.1:5232/ cargo test -p tokushi-caldav --test live -- --ignored --nocapture
docker rm -f tokushi-radicale
```

The test makes a calendar, creates / moves / deletes events and
occurrences, answers invitations (the meeting emails are caught, not
sent), and deletes the calendar again.

## Run (human path)

`npm run demo` opens the real app with fictional accounts (own data
folder); `npm run tauri dev` with real accounts. Both open a window on the
desktop; neither can be driven from here.

## Test

```bash
cargo test --workspace
npm run check
```

## Gotchas

- `driver.mjs` is Chromium, not the app's WebKitGTK. Layout and CSS match
  closely (`color-mix`, grid, `inert` all work), but a WebKit-only quirk
  won't show there: check it with `webkit.py` (above), or say so when
  reporting.
- Only the frontend is real. Sync, Graph / IMAP and the database aren't
  exercised; use `cargo test` for those.
- Don't stop Vite with `pkill -f "vite --port 1440"` from the Bash tool:
  the pattern matches the tool's own shell command line and kills it
  (exit 144, later commands in that call never run). Use the driver's
  lifecycle or `kill -- -PID`.
- Port 1420 is `npm run tauri dev`'s (`strictPort`); the driver uses 1440
  so both can run.
- The mock's week starts on the Monday shown in an en-US (Sunday-first)
  week view: on a Sunday that's tomorrow. Events built from "this week's
  Monday" would otherwise land in last week.
- Prefs are empty unless a flag sets them, so settings are defaults and
  Mode is System: `--scheme` decides light or dark.
- `playwright install` prints "your OS is not officially supported ...
  downloading fallback build for ubuntu20.04-x64" on this Ubuntu; that
  build works.
- Small digits in screenshots can show coloured fringes (subpixel
  antialiasing); that's not the app's colour.
