<p align="center"><img src="src-tauri/icons/128x128.png" width="96" alt=""></p>

# Tokushi

A desktop email and calendar client for Linux and Windows. It supports Outlook / Microsoft 365 (through Microsoft Graph), Gmail, Zoho and any IMAP/SMTP mailbox, and the calendars of Microsoft 365, Zoho and other CalDAV servers.

Built with Tauri 2, Svelte 5 and Rust.

![Tokushi with two accounts: favorites and folders on the left, the Inbox grouped by day, and a newsletter with images open on the right](docs/screenshots/main.png)

<table>
  <tr>
    <td width="33%" valign="top">
      <img src="docs/screenshots/themes.webp" alt="The same window in light and dark and in each color theme, then the Settings pages">
      <br><sub>Light and dark, eight color themes, and settings</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/screenshots/reply.png" alt="A reply open over the reading pane, with the quoted original underneath">
      <br><sub>Replies open over the reading pane, quoting the original</sub>
    </td>
    <td width="33%" valign="top">
      <img src="docs/screenshots/links.png" alt="A dialog asking whether to open a link, showing the site it really goes to">
      <br><sub>Every link shows where it really goes before it opens</sub>
    </td>
  </tr>
</table>

Screenshots are of `npm run demo` (fictional accounts). The theme animation is built with `scripts/readme_animation.py`.

## Features

- Several accounts in one window, with a unified inbox and favorite folders across accounts.
- Conversation view, full-text search, tags (Outlook categories, IMAP keywords) and pins.
- Compose with Cc/Bcc, attachments, signatures, reply all and forward.
- New Inbox mail arrives instantly on IMAP accounts (IDLE).
- Safe email display: scripts are stripped and remote images are blocked until you allow them. Links whose text names a different site trigger a warning.
- Undo for deletes and read changes, a tray icon, and light and dark themes.
- The calendars of all your Microsoft 365, Zoho and CalDAV accounts in one view (Day, Work week, Week, Month): create and edit events and repeating series, drag to move or resize, invite people and answer invitations, with reminders as desktop notifications.

Mail is cached locally in SQLite. Passwords and tokens are kept in the system keyring.

## Install

Download from [Releases](https://github.com/Amnesiac9/email-tokushi/releases), or build from source:

- **Linux:** the `.deb` (Debian/Ubuntu), `.rpm` (Fedora/openSUSE) or AppImage.
- **Windows 10/11:** the `-setup.exe` installs for your user only, without admin rights. For a machine-wide install (all users, or IT deployment), use the `.msi`. Neither is code-signed yet, so SmartScreen warns on first run: choose **More info → Run anyway**.

Tokushi checks for new releases at startup and once a day, and asks before installing one (Settings → Updates; the check can be turned off there). Updating a `.deb` or `.rpm` install asks for your password.

## Build from source

You need Rust (stable), Node.js 20+, and Tauri's system libraries.

On Debian/Ubuntu:

```sh
sudo apt install build-essential curl wget file libssl-dev libxdo-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
```

On Windows: the [Microsoft C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) ("Desktop development with C++"), and Rust installed with [rustup](https://rustup.rs) (its default MSVC toolchain). WebView2 comes with Windows 10/11.

For other distros, see [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev       # run in development
npm run tauri build     # installers in target/release/bundle/ (.deb, .rpm, AppImage; .exe, .msi on Windows)
npm run install-deb     # build the .deb and install it
npm run demo            # fictional accounts, for screenshots (demo:reset starts fresh)
```

Tests: `cargo test --workspace` and `npm run check`.

Passwords and tokens go in the system keyring: on Linux a Secret Service keyring such as GNOME Keyring or KWallet, on Windows Credential Manager.

## Accounts

- **Outlook / Microsoft 365:** sign in through your browser.
- **Gmail and Zoho:** use an app password. Google requires 2-Step Verification before it will issue one. Zoho calendars use the same password; Gmail calendars need Sign in with Google, which is coming in a later release.
- **Other IMAP/SMTP:** enter the server settings under Advanced.

## Development

`docs/PLAN.md` describes the architecture and the roadmap.

## License

[GNU Affero General Public License v3.0 or later](LICENSE). You can use, study and change Tokushi freely, including for your own private use. If you distribute a modified version, or let others use one over a network, you must share its source under the same license.

Third-party licenses are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Regenerate it with `python3 scripts/third_party_notices.py` after changing dependencies (CI checks it).

## Releasing

Bump `version` in `Cargo.toml`, `package.json` and `src-tauri/tauri.conf.json`, then push a matching tag (`git tag v0.2.0 && git push origin v0.2.0`). GitHub Actions builds the packages into a draft release, signed for the in-app updater with the `TAURI_SIGNING_PRIVATE_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) repository secrets. Installed copies are offered the update once the draft is published.

The release notes (what the app's "What's new" link opens) are the description of the pull request that merged the tagged commit into `main`, so write that description as a list of what's new for people using the app.
