# Sapu

A free, open-source system cleaner, built with Rust and [GPUI](https://gpui.rs).

Sapu shows system health, previews and removes safe-to-delete caches and logs, and helps you find what is filling up your disk. Nothing is deleted until you review a preview and confirm.

## Features

- **Status**: health score, CPU, memory, disks, battery and top processes.
- **Clean**: scans caches, logs and app leftovers, shows a full preview, then cleans on confirmation.
- **Disk Usage**: browse folders by size, reveal items in the file manager, or move them to the Trash.

## Platforms

| System | State |
|---|---|
| macOS 14 or later, Apple silicon | Works |
| macOS 14 or later, Intel | Builds, not yet tried on a real Intel Mac |
| Windows, Linux | Planned, see [the strategy](docs/cross-platform.md) |

## Build

There are no downloads yet.

Requires Xcode's command line tools with the Metal toolchain, [rustup](https://rustup.rs) and Go.

```bash
scripts/bundle-macos.sh           # build/Sapu.app for Apple silicon and Intel
scripts/bundle-macos.sh --debug   # faster, for this Mac only
open build/Sapu.app
```

Run the tests with `cargo test --workspace`. They use a stand-in engine and never delete anything.

## Project layout

| Path | Contents |
|---|---|
| `crates/sapu/` | The interface, written with GPUI |
| `crates/sapu-core/` | Runs the engine and reads its output, for every operating system |
| `engine/` | The macOS cleanup engine, a git subtree of [Mole](https://github.com/tw93/Mole) |
| `scripts/bundle-macos.sh` | Builds the app and bundles the engine with it |
| `docs/cross-platform.md` | How one app covers three operating systems |
| `scripts/update-engine.sh` | Pulls the latest upstream engine |

## Credits and license

Sapu's cleanup engine is [Mole](https://github.com/tw93/Mole) by tw93 and its contributors, used under the GNU General Public License v3.0. Sapu is an independent project and is not affiliated with or endorsed by the Mole project. "Mole" is a trademark of the Mole project.

The interface uses [GPUI](https://github.com/zed-industries/gpui) and [GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), and [Lucide](https://lucide.dev) icons (ISC).

Sapu is free software, licensed under the [GNU General Public License v3.0](LICENSE).
