<div align="center">

# DeskPaw

**A lightweight Rust desktop pet that chases your cursor—or lounges anywhere on your desktop.**

[简体中文](README.md) · English

[![Release v1.0.1](https://img.shields.io/badge/release-v1.0.1-0D1520?style=flat-square)](https://github.com/lthero-big/deskpaw/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square)](#download--install)
[![Rust](https://img.shields.io/badge/built%20with-Rust-EA580C?style=flat-square)](#architecture--docs)
[![License](https://img.shields.io/badge/license-MITNC--1.1-475569?style=flat-square)](LICENSE)

<br/>

[![Download Windows v1.0.1](https://img.shields.io/badge/%E2%AC%87%EF%B8%8F%20Download%20Windows%20v1.0.1-0D1520?style=for-the-badge)](https://github.com/lthero-big/deskpaw/releases/latest)&nbsp;&nbsp;[![Try Live at lthero.cat](https://img.shields.io/badge/%F0%9F%8C%90%20Try%20Live%20at%20lthero.cat-3AA8FF?style=for-the-badge)](https://lthero.cat/)

**[Latest Release](https://github.com/lthero-big/deskpaw/releases/latest)** · **[Windows x64 ZIP (v1.0.1)](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/DeskPaw-1.0.1-windows-x64.zip)** · **[Portable EXE (v1.0.1)](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/deskpaw-1.0.1.exe)** · **[Live Web Playground](https://lthero.cat/)**

[Download & Install](#download--install) · [Screenshots](#screenshots) · [Features](#features) · [Privacy & Security](#privacy--security) · [Architecture & Docs](#architecture--docs) · [Attribution & License](#attribution--license)

<br/>

![DeskPaw live rendering preview: built-in animals, mix-and-match outfits, and idle animations](docs/assets/deskpaw-preview.gif)

</div>

## Download & Install

| Option | Details | Link |
|---|---|---|
| **GitHub Releases (Recommended)** | Always points to the latest release & changelog | [releases/latest](https://github.com/lthero-big/deskpaw/releases/latest) |
| **Windows x64 ZIP (`v1.0.1`)** | Standard archive—unzip and run, no installer | [DeskPaw-1.0.1-windows-x64.zip](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/DeskPaw-1.0.1-windows-x64.zip) |
| **Windows x64 Portable EXE (`v1.0.1`)** | Single-file executable—double-click to launch | [deskpaw-1.0.1.exe](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/deskpaw-1.0.1.exe) |
| **Live Web Playground** | Real-time WebGL2 dress-up & interaction in browser | [https://lthero.cat/](https://lthero.cat/) |

- **Requirements**: Windows 10 / 11 (64-bit), DirectX 12 by default with automatic fallback when no GPU is present (macOS port in progress).
- **Quick Start**: Unzip and run `deskpaw.exe` to launch your pet and Settings window; toggle visibility anytime via tray icon or `Ctrl+Alt+Shift+C`.
- **First Content Pack**: Adds Beaver, Shark, Crocodile, Panda, and Cabbage Dog—requires `v1.0.1`; click "Updates" in the app to install.
- **SmartScreen Notice**: The executable is currently unsigned. If Windows SmartScreen warns on first launch, click **More info → Run anyway**.

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/ui-characters.png" alt="Character selector and coat color editor" width="100%" /><br/>
      <strong>21 Built-In Animals · Category Filters &amp; Coat Colors</strong>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/ui-wardrobe.png" alt="Visual wardrobe and theme sets" width="100%" /><br/>
      <strong>46 Garments &amp; 6 Theme Sets · Visual Wardrobe &amp; Live Preview</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/ui-actions.png" alt="Idle moves and interactive previews" width="100%" /><br/>
      <strong>6 Idle Moves &amp; 4 Toys · Per-Move Toggles &amp; Instant Try</strong>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/ui-settings.png" alt="Display, outline, and behavior settings" width="100%" /><br/>
      <strong>Cursor / Desktop Modes · Size, Outline &amp; Behavior Controls</strong>
    </td>
  </tr>
</table>

## Features

| Area | Highlights |
|---|---|
| **Pets & Coat Colors** | **21 built-in animals** (cats, dogs, Call Duck, Sleepy Duck, fox, bunny, bear, hamster, and more) with category filters, per-area fur recoloring, outline width/color controls, and direct hex/numeric input. |
| **Visual Wardrobe** | **46 mix-and-match garments** across 7 slots (head, eyes, ears, neck, body, back, feet) + **6 theme sets** (Maid, Wizard, Pirate, Musketeer, Knight, Merchant) with click-to-wear cards and named saved looks. |
| **Dual Modes & Play** | Follow Cursor (paw taps, rolls, purrs, dizzy) or Desktop Pet mode (custom right-click menu); feed dried fish, toss a yarn ball, pick from 4 idle toys, toggle 6 idle moves, and leave snow/wet/mud footprints. |
| **Smooth & Lightweight** | Fluid motion transitions with zero hard cuts; redraws only the small area around your pet for minimal CPU/GPU footprint. |
| **7-Type Content Updates** | Signed app auto-updates plus independent content packs for animals, garments, theme sets, idle moves, sounds, toys, and footprints—no full reinstall needed. |
| **Out of Your Way** | 6 customizable global hotkeys, optional per-user launch at startup (no admin privileges), and optional 15-zone privacy-first keyboard interaction. |
| **Fewer interruptions (Windows)** | Sound starts off. A foreground fullscreen window hides the pet on that display by default. Optional typing avoidance uses only last-input time and mouse activity in follow mode, with keyboard interaction off. |

## Privacy & Security

- **Online Only for Updates**: Zero analytics, zero telemetry, zero user uploads. Turn off auto-update anytime in Settings so DeskPaw connects only when you manually click "Check for updates".
- **Ed25519 Signature Verification**: Both app updates and all 7 content-pack types are cryptographically verified before applying, with automatic rollback on failure.
- **Zero-Keylogging Keyboard Mode**: Off by default (no keyboard listener registered). When enabled, keystrokes map only to ~15 rough physical zones to animate the mini keyboard—the actual key is discarded immediately and never stored, logged, or uploaded.

## Architecture & Docs

Platform-independent core crates (`cat-core` / `cat-render`) power the Windows desktop app, the in-progress macOS port, and the WebAssembly + WebGL2 landing page at [lthero.cat](https://lthero.cat/):

```mermaid
flowchart LR
  Core["crates/core · Rig / Acts / Catalog"]
  Render["crates/render · wgpu Renderer & Atlas"]
  Effects["crates/effects · FX / Food / Yarn / Keyboard"]
  Audio["crates/audio · CC0 Audio & Synth SFX"]
  Settings["crates/settings · Local Config & Migration"]
  Update["crates/update · Ed25519 Signed Updater"]
  App["crates/app · Windows Release / macOS WIP"]
  Site["site/ · WASM + WebGL2 at lthero.cat"]

  Core --> Render
  Core --> Effects
  Core --> App
  Render --> App
  Effects --> App
  Audio --> App
  Settings --> App
  Update --> App
  Core --> Site
  Render --> Site
```

| Directory | Responsibility |
|---|---|
| `crates/core` | Platform-independent core: acts, rig, follower, animals, garments, theme sets, idle moves, toys, and footprints |
| `crates/render` | `wgpu` character renderer and build-time website thumbnail atlas generator (`web_thumbs`) |
| `crates/effects` | CPU vector effects, food, yarn ball, idle toys, and mini-keyboard rendering |
| `crates/audio` | Verified CC0 / public-domain animal audio loading and synthesized interaction SFX |
| `crates/settings` | Local settings storage (`%LOCALAPPDATA%\DeskPaw`) and legacy config migration |
| `crates/update` | Signed app auto-update & 7-type Ed25519 content-pack updater (verify, swap, rollback) |
| `crates/app` | OS integration & UI: transparent window, cursor replacement, global hotkeys, tray, Settings studio |
| `site` | Landing page at [lthero.cat](https://lthero.cat/) (WebAssembly + WebGL2 live rendering + thumbnail atlas) |

**Developer Guides**: [Add a Character](docs/add-character.md) · [Add a Garment](docs/add-outfit.md) · [Add an Idle Move](docs/add-move.md) · [7-Type Content Packs](docs/content.md) · [Auto-Update Guide](docs/update.md) · [Upstream Porting Notes](docs/porting.md) · [Performance & Regression Checks](docs/performance.md)

<details>
<summary><strong>Usage Tips & Command-Line Options</strong></summary>

- **Quick Controls**: Double-click the tray paw icon or launch `deskpaw.exe` again to bring up Settings; customize 6 global hotkeys under Settings → Hotkeys (Show/Hide defaults to `Ctrl+Alt+Shift+C`).
- **Desktop Pet Mode**: Uncheck "Follow Cursor" in the tray menu to drag and park your pet anywhere (position persists); right-click the pet for Feed, Yarn Ball, Random Outfit, Follow Cursor, or Settings.
- **Launch at Startup**: Off by default; toggle under Settings → Startup (per-user registry entry, no admin rights, starts silently in the background).
- **CLI Options**:
  ```text
  deskpaw.exe [--display wgpu|layered] [--follow 24] [--follow-drag 40]
  deskpaw.exe --background   Start without opening Settings (combinable with flags above)
  deskpaw.exe --quit         Exit the running instance
  deskpaw.exe --restore      Exit and force-restore the system arrow cursor
  ```
- **Data & Logs**: Settings live in `%LOCALAPPDATA%\DeskPaw` (auto-migrated from `CatCursorRs` if present); logs write to `%TEMP%\deskpaw.log`.

</details>

<details>
<summary><strong>Build from Source & Testing</strong></summary>

```sh
cargo test --workspace --locked                         # Render tests require a GPU or Linux mesa-vulkan-drivers
cargo run -p cat-render --bin sheet -- sheet.png        # Render overview sheet of all characters × all acts
cargo run -p cat-render --bin outfits                   # Render single-garment & mix-and-match overview sheets
npm --prefix site ci && npm --prefix site run build     # Build website assets, WebAssembly, and thumbnail atlas
```

- Offscreen Settings screenshots (Linux with Noto Sans CJK): `STUDIO_SHOTS=./studio cargo test --locked -p cat-cursor studio::tests::screenshots`
- Real Windows desktop E2E test (moves real cursor, ignored by default): `cargo test -p cat-cursor --test desktop -- --ignored --exact works_on_a_real_desktop`

</details>

## Attribution & License

- **Upstream Attribution**: Originally referenced and ported from [brocketdesign/cat-cursor](https://github.com/brocketdesign/cat-cursor) (baseline `v1.4`, commit `f4417f81`). Upstream declares no license; ported portions are excluded from this repository's license. See [NOTICE.md](NOTICE.md) and [docs/porting.md](docs/porting.md).
- **Audio**: `crates/audio/sounds/` contains no upstream audio; animal sounds are edited from verified CC0 / public-domain recordings and interaction SFX are synthesized. See [crates/audio/sounds/README.md](crates/audio/sounds/README.md).
- **License**: Original code written for DeskPaw is licensed under [MITNC-1.1](LICENSE) (MIT + No Capture; source-available, not an OSI open-source license).
