# Sapu agent guide

Sapu is a Rust app (`crates/`, GPUI) on top of an upstream cleanup engine (`engine/`). macOS first, then Windows and Linux: read `docs/cross-platform.md` before touching anything platform-specific.

## Rules

- `engine/` is a git subtree of https://github.com/tw93/Mole. Do not edit it in place; update it only with `scripts/update-engine.sh`. If the app needs an engine change, propose it upstream first.
- `engine/AGENTS.md` and `engine/.claude/` belong to the upstream project. Their release, sync and GitHub workflows do not apply here, but their safety rules still describe how the engine behaves.
- Never use the name "Mole" or its logo for Sapu's branding, UI copy or marketing. Credit it as the upstream engine only (README, About window).
- The whole repo is GPL-3.0. Keep `LICENSE` and the upstream credit intact.
- Destructive actions in the UI must show a preview and require explicit confirmation. Prefer the Trash over permanent deletion.
- Run the engine only through `sapu_core::Engine`. It has no terminal or input, so it never prompts; anything needing administrator rights is skipped.
- Differences between operating systems belong in `crates/sapu-core/src/os.rs` as data on `Os`, not behind `cfg` in the interface.
- An unknown line in a preview counts as "would be cleaned". When the engine is updated, compare its wording with the tests in `report.rs`.
- Tests must use a stand-in engine and a stand-in trash, never the real ones.
- `gpui-kit` is pinned to an exact version. Upgrade it in a change of its own.

## Build

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
scripts/bundle-macos.sh --debug && open build/Sapu.app
```

`rust-toolchain.toml` selects the Rust version through rustup; Homebrew's Rust ignores it and has no Intel target. Also needed: Go, for the engine's helpers.
