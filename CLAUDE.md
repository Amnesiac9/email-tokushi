# Tokushi

Desktop email client: Tauri 2 shell, Svelte 5 frontend, Rust backend.

**Read `docs/PLAN.md` first.** It holds the architecture, phase status, and the
next phase's task list. Update its status table when a phase lands.

## Commands

- Run in dev: `npm run tauri dev` (Vite on :1420; Rust changes rebuild automatically)
- More logs: `RUST_LOG=warn,tokushi_core=trace,tokushi_imap=trace,tokushi_graph=trace npm run tauri dev`
- Build installers: `npm run tauri build` (`.deb`, `.rpm`, AppImage in `target/release/bundle/`); `npm run install-deb` builds and installs the `.deb`
- Demo with fictional accounts (screenshots): `npm run demo`, fresh start `npm run demo:reset` (own data folder; never in releases)
- Rust tests: `cargo test --workspace`
- Frontend type-check: `npm run check`
- Regenerate TS bindings after changing commands/DTOs: `cargo test -p tokushi export_bindings` (dev runs also regenerate them)

## Layout

`crates/core` (no Tauri: types, store, sync engine, provider traits), `crates/imap`
(IMAP/SMTP provider), `crates/graph` (Microsoft Graph provider for Outlook),
`crates/auth` (OAuth, keyring), `src-tauri` (thin shell),
`src/lib/api` (the only frontend module that talks to the backend).

## Notes

- App data: `~/.local/share/com.tokushi.mail/tokushi.db` (folder `0700`, database
  `0600`); debug builds use `com.tokushi.mail.dev` so they never share a database
  with an installed release. Tokens and passwords in the system keyring under the
  service `tokushi-mail`.
- Branch off `dev` for each feature and open a PR into `dev` (squash-merged).
  `dev` reaches `main` through a PR merged with a merge commit; `main` only takes
  PRs with passing checks (CI runs only on PRs into `main`).
- No Claude attribution in commits or PRs: no `Co-Authored-By: Claude`
  trailer, no "Generated with Claude Code" line.
- Never write what was tested, checked or tried (or not), headless, in the
  app or against a live server, in PR descriptions, commit messages,
  `docs/PLAN.md` or summaries: no "Checked" / "Testing" sections, no
  "(UI headless)" status notes. Describe what changed and why.
