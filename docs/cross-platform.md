# Cross-platform strategy

Sapu is one Rust app for macOS (Apple silicon and Intel), Windows and Linux. macOS comes first; the other two follow without a second code base.

## Layers

```
crates/sapu        Interface (GPUI). Knows no operating system.
crates/sapu-core   Runs the engine and reads its output. All differences live in `os.rs`.
engine/            Upstream cleanup engine, one per operating system.
```

The interface asks for a status, a folder's contents, a preview or a clean. `sapu-core` turns that into a process, and turns the output back into the same types on every system.

## How differences are handled

1. **As data, not `cfg`.** `Os` is an ordinary value. The Windows and Linux commands, wording and parsing are therefore compiled and tested on every machine, including a Mac. Only starting and stopping processes, and the trash, use `cfg`.
2. **By asking the framework.** Folder picker, "reveal in file manager", dialogs, shortcuts (`secondary` is Command or Control), window buttons and light/dark mode come from GPUI.
3. **By leaving values out.** What a system does not report is `None` and is not drawn, such as the load average on Windows.

| | macOS | Windows | Linux |
|---|---|---|---|
| Rendering (GPUI) | Metal, Intel GPUs included | DirectX 11 | wgpu (Vulkan/GL), X11 and Wayland |
| Engine source | upstream `main` | upstream `windows` | upstream `linux` |
| Clean | `mole clean` (Bash) | `clean.ps1` (PowerShell 5.1) | `mole clean` (Bash) |
| Status, disk usage | `mole … --json` | `status.exe`, `analyze.exe` | `mole … --json` |
| Stopping | SIGTERM to the process group | `taskkill /T /F` | SIGTERM to the process group |
| Removed files go to | Trash | Recycle Bin | Trash (freedesktop.org) |
| Sizes | 1 GB = 1000³ | 1 GB = 1024³, like Explorer | 1 GB = 1000³ |

## Safety rules on every system

- Clean is offered only after a finished preview, and runs only after an explicit yes.
- A line the parser does not understand counts as "would be cleaned". A preview may list too much; it must never call something skipped that is then deleted. `report.rs` tests every wording the engines use.
- A stopped preview is thrown away.
- The app reports "stopped", and quits, only after the engine has exited.

## Status

| | macOS | Windows | Linux |
|---|---|---|---|
| `sapu-core` compiles | yes | yes | yes |
| Parser tested against the engine's wording | yes | yes, from its source | yes, from its source |
| Interface built and run | Apple silicon: yes. Intel: built only | not yet | not yet |
| Engine included | yes | no | no |
| Package | `scripts/bundle-macos.sh` | not yet | not yet |

## Adding Windows, then Linux

1. Get CI green for the interface on that system.
2. Add the engine as its own subtree next to `engine/`, from the upstream branch in the table: `engine-windows/`, `engine-linux/`. Extend `scripts/update-engine.sh` to take the system as an argument.
3. Run preview, clean, stop and quit against the real engine in a disposable virtual machine. On Windows check in particular that the symbols arrive as UTF-8, and that a forced stop leaves nothing half done.
4. Package it: an installer for Windows, an AppImage or Flatpak for Linux. A Flatpak sandbox hides most of what a cleaner needs to see, so AppImage is the likelier choice.

## Risks

- **GPUI is pre-1.0.** Its API changes between releases. `gpui-kit` is pinned to an exact version and `Cargo.lock` is committed; upgrades are deliberate and separate.
- **The engines print text for people.** `clean` has no JSON output, so an upstream change in wording can change what Sapu shows. The proper fix is to propose `clean --json` upstream.
- **Three engines age separately.** The Windows and Linux engines have their own versions and features.
