# Tokushi

Desktop email client: Tauri 2 shell, Svelte 5 frontend, Rust backend.

**Read `docs/PLAN.md` first.** It holds the architecture, phase status, and the
next phase's task list. Update its status table when a phase lands.

## Commands

- Run in dev: `npm run tauri dev` (Vite on :1420; Rust changes rebuild automatically)
- More logs: `RUST_LOG=tokushi_lib=trace npm run tauri dev`
- Rust tests: `cargo test --workspace`
- Frontend type-check: `npm run check`

## Notes

- App data: `~/.local/share/com.tokushi.mail/tokushi.db`; tokens and passwords
  in the system keyring under the service `tokushi-mail`.
- Commit directly to `main` for now (no PRs until the app is stable).
