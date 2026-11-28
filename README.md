<p align="center"><img src="src-tauri/icons/128x128.png" width="96" alt=""></p>

# Tokushi

A desktop email client for Linux. It supports Outlook / Microsoft 365 (through Microsoft Graph), Gmail, Zoho and any IMAP/SMTP mailbox.

Built with Tauri 2, Svelte 5 and Rust.

## Features

- Several accounts in one window, with a unified inbox and favorite folders across accounts.
- Conversation view, full-text search, tags (Outlook categories, IMAP keywords) and pins.
- Compose with Cc/Bcc, attachments, signatures, reply all and forward.
- New Inbox mail arrives instantly on IMAP accounts (IDLE).
- Safe email display: scripts are stripped and remote images are blocked until you allow them. Links whose text names a different site trigger a warning.
- Undo for deletes and read changes, a tray icon, and light and dark themes.

Mail is cached locally in SQLite. Passwords and tokens are kept in the system keyring.

## Install

Pre-built `.deb`, `.rpm` and AppImage packages will be published on the Releases page. Until then, build from source.

## Build from source

You need Rust (stable), Node.js 20+, and Tauri's system libraries. On Debian/Ubuntu:

```sh
sudo apt install build-essential curl wget file libssl-dev libxdo-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
```

For other distros, see [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev       # run in development
npm run tauri build     # .deb, .rpm and AppImage in target/release/bundle/
npm run install-deb     # build the .deb and install it
```

Tests: `cargo test --workspace` and `npm run check`.

At runtime it needs a Secret Service keyring, such as GNOME Keyring or KWallet.

## Accounts

- **Outlook / Microsoft 365:** sign in through your browser.
- **Gmail and Zoho:** use an app password. Google requires 2-Step Verification before it will issue one.
- **Other IMAP/SMTP:** enter the server settings under Advanced.

## Development

`docs/PLAN.md` describes the architecture and the roadmap.

## License

Not yet chosen.
