# Backer

**Back up your folders to a NAS on a schedule, and never delete anything on it without asking.**

[![CI](https://github.com/howardcrow3/Backer/actions/workflows/ci.yml/badge.svg)](https://github.com/howardcrow3/Backer/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/howardcrow3/Backer?label=release)](https://github.com/howardcrow3/Backer/releases/latest)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows-1C1C1C)

Backer is a desktop app for macOS and Windows. You pick the folders, pick a folder on your NAS, and choose when it should run. A small background service does the rest, even when the window is closed. Your backups are ordinary files in the same folder layout, so you can browse and restore them with Finder or File Explorer.

Backer costs $4.99, once, after a free 14-day trial. More at [turtlebox.studio/backer](https://turtlebox.studio/backer/).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/jobs-dark.png">
    <img alt="The Backer jobs list showing five backup jobs with their status, schedule and next run, and a notice about files deleted on the computer" src="docs/images/jobs-light.png" width="860">
  </picture>
</p>

<p align="center"><sub>Screenshots use sample data.</sub></p>

## Features

- **Backs up to a NAS.** Connect directly over SMB, NFS or SFTP, or use any share your operating system has already mounted as a folder. Developed against a Synology NAS.
- **Flexible schedules.** Run on demand, every few minutes or hours, daily, on chosen weekdays, or monthly. If the computer was asleep or off at the scheduled time, Backer can catch up at the next opportunity.
- **Back up when files change.** Backer can watch a job's folders and run a few minutes after changes settle, at least every 10 minutes while changes keep coming, with a full check once a day in case an event was missed.
- **Built for big folders.** Designed for well over 100,000 files. Each run compares size and modification time and copies only what changed.
- **Safe copies.** Each file is written to a temporary file next to its destination, checked with a BLAKE3 checksum, then renamed into place. Leftovers from an interrupted run are cleaned up.
- **Check the NAS copies.** **Check now** reads every file on the NAS back and compares it with the checksum saved when it was copied, so bit rot or a failing disk shows up. It can run weekly or monthly on its own and only notifies you when something is wrong. It never changes anything on the NAS.
- **Browse and restore.** Open a job's backup inside the app, tick files or folders, and restore them to where they came from or to another folder. Backer lists any file that already exists and replaces it only if you say so. Restoring only reads the NAS, and still works after the trial ends.
- **Never deletes without asking.** Files you delete on your computer stay on the NAS and appear under **Deleted files**. Backer removes one from the NAS only after you select it and confirm.
- **Won't write to the wrong place.** A marker file in the NAS folder proves the share is really mounted, so an unmounted NAS can't fill your local disk.
- **Clear run summaries.** Every run records what was copied, skipped or couldn't be read, with per-folder numbers, problems grouped by cause, and a searchable file log you can export as CSV.
- **Options.** Skip files above a size limit, and exclude patterns such as `*.tmp` or `node_modules/`. Junk such as `.DS_Store` and `Thumbs.db` is left out automatically.
- **Retries and alerts.** If the NAS is unreachable, Backer retries and then notifies you. Each job can also alert you if it has gone a chosen number of days without a successful backup.
- **Lives in the tray.** Closing the window keeps backups running. The tray (menu bar) icon opens the app, runs all jobs, or quits and stops backups after asking.
- **Updates itself, with your OK.** When a new version is out, a banner offers **Install and restart**. Updates are signed and checked before anything is replaced.
- **Works with AI assistants.** An opt-in local [MCP](#connecting-an-ai-assistant-mcp) server lets an assistant you approve check on jobs and start them.
- **Private.** No account, no cloud service for your files. The app and the service talk to each other only on your computer, and fonts are bundled. Besides your NAS, Backer only goes online to check for updates, activate a license key, and send feedback when you choose to.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/run-dark.png">
    <img alt="The Backer run summary: a warning banner, six statistics tiles, a needs-attention list grouped by cause, and a table of per-folder results" src="docs/images/run-light.png" width="860">
  </picture>
</p>

## Supported systems

| System | Supported | Notes |
|---|---|---|
| macOS | 13 or later, Apple silicon | `.dmg`. Signed with a Developer ID and notarized when the release is built with the Apple secrets; otherwise ad hoc signed. The service starts at login as a LaunchAgent. |
| Windows | 10 and 11, 64-bit | Per-machine MSI that installs to Program Files, not yet code signed (see [docs/windows-signing.md](docs/windows-signing.md)). The service starts at login as a scheduled task. |
| Intel Mac, Linux | Not packaged | The core crates build and are tested on Linux in CI. |

## Download

<!-- latest-build:start -->
**Latest build: [v0.9.4](https://github.com/howardcrow3/Backer/releases/tag/v0.9.4)** (2026-11-29)

| Platform | Download |
|---|---|
| macOS, Apple silicon | [Backer_0.9.4_aarch64.dmg](https://github.com/howardcrow3/Backer/releases/download/v0.9.4/Backer_0.9.4_aarch64.dmg) |
| Windows 10/11, 64-bit | [Backer_0.9.4_x64_en-US.msi](https://github.com/howardcrow3/Backer/releases/download/v0.9.4/Backer_0.9.4_x64_en-US.msi) |

The Mac build is ad hoc signed, not notarized: right-click the app, choose Open, then Open again. The Windows MSI is code-signed; while the certificate builds reputation SmartScreen may still warn on the first downloads, in which case choose More info, then Run anyway. Older builds are on the [releases page](https://github.com/howardcrow3/Backer/releases).
<!-- latest-build:end -->

## Getting started

1. **Open Backer and choose New job.** Pick the folders to back up.
2. **Pick the NAS.** Connect directly over SMB, NFS or SFTP (Backer lists the shares it finds), or choose a folder on a share your computer has already mounted. Then choose a schedule and any options, and review. Backer places a small marker file, `.backer-destination`, in the NAS folder.
3. **Let it run.** The first run copies everything. Later runs copy only what changed. Open a job, then a run, to see how it went.

Settings, About shows the app and service versions, your license and the data folder, and **Copy details** copies them for a support email. The [user guide](docs/user-guide.md) covers restore, the integrity check and troubleshooting.

Each backed-up folder lands under the NAS folder you chose, with the same structure as on your computer. Changed files replace the earlier copy on the NAS. Backer doesn't keep version history yet.

## Price and license

- **$4.99, one time.** One key covers every 1.x version and works on 2 computers. Buy at [turtlebox.studio/backer](https://turtlebox.studio/backer/#pricing); checkout is handled by Paddle, the merchant of record (seller: High Turtle LLC). Refunds are available for 14 days.
- **14-day trial with every feature.** When it ends, scheduled backups stop. History, verify, the integrity check and restore keep working, so you can always get your files back.
- Enter the key under Settings, License. The app checks its signature offline, then activates it online once.

A Mac App Store edition is in progress: paid up front, no trial, updated by the App Store. See [docs/mac-app-store.md](docs/mac-app-store.md).

## Connecting an AI assistant (MCP)

Nothing can use it until you add it to an assistant and then allow that assistant under Settings, AI assistants. Assistants launch `backer-agent mcp-bridge` (Settings, "Connect an assistant" shows the exact JSON). The bridge only copies JSON-RPC lines between stdio and the service. The service identifies the program that launched the bridge (macOS: its code-signing requirement) and answers only after you allow it in the app.

An approved assistant has twelve tools: `list_jobs`, `get_job`, `list_runs`, `get_run_summary`, `get_run_log`, `test_connection`, `run_job`, `set_schedule`, `pause_job`, `resume_job`, `delete_job` (it must give the job's exact name, and NAS files are never touched) and `create_job` (it only asks you to set one up; you choose the folders, NAS and times). It cannot delete files from the NAS or choose folders or destinations. `crates/backer-agent/tests/bridge_e2e.rs` runs a real service and a real bridge end to end.

## Build from source

You need the [Rust toolchain](https://rustup.rs). On a Mac, also run `xcode-select --install`.

```sh
cargo test --workspace && ./scripts/check-crate-graph.sh   # the core crates, on any OS
cargo build --release -p backer-agent
cd app/src-tauri && cargo install tauri-cli --version "^2" --locked
cargo tauri icon ../icon-source.png                        # generates the platform icons, once
cargo tauri build                                          # produces the .app and .dmg (or the Windows installer)
```

Copy `target/release/backer-agent` next to the app binary (`Contents/MacOS/` on a Mac) so the app can install it as the background service. CI runs the unit and integration tests on macOS, Windows and Linux on every push and pull request, and builds both installers only after they pass; see `.github/workflows/ci.yml`.

## Project layout

| Path | What |
|---|---|
| `crates/backer-core` | shared types, job validation |
| `crates/backer-store` | SQLite state: jobs, runs, run logs, file records, the deleted-files list |
| `crates/backer-connector` | destination access; `Connector` has no delete; `Eraser` is separate |
| `crates/backer-engine` | scan, diff, copy (temp file, verify, atomic rename), flag missing files |
| `crates/backer-removal` | the only code that can delete from the NAS, and only reviewed files |
| `crates/backer-restore` | browse a job's backup and copy files back; reads the NAS only and never replaces a local file the user didn't confirm |
| `crates/backer-sched` | schedule maths, DST-safe, catch-up after sleep |
| `crates/backer-license` | license key format and signature check, activation tokens, the `backer-keygen` seller tool |
| `crates/backer-mcp` | MCP server logic; cannot depend on engine, removal or store |
| `crates/backer-agent` | background service: scheduler, local sockets, approvals, login start-up |
| `app/` | Tauri 2 tray app and UI (built separately from the workspace; CI builds it for macOS and Windows) |
| `tools/key-issuer` | AWS Lambda that issues license keys after a purchase |
| `tools/update-hosting` | AWS template for the update feed (private S3 bucket behind CloudFront) |

## Docs

| Doc | What |
|---|---|
| [user-guide.md](docs/user-guide.md) | using Backer, restore, integrity check, troubleshooting |
| [licensing.md](docs/licensing.md) | license keys, activation and the key issuer |
| [updates.md](docs/updates.md) | the update feed and releasing an update |
| [windows-signing.md](docs/windows-signing.md) | Windows code signing |
| [mac-app-store.md](docs/mac-app-store.md) | the Mac App Store edition |
| [FEEDBACK_API.md](docs/FEEDBACK_API.md) | the feedback endpoint |

## Platform notes

- **Windows.** The service listens on loopback TCP with a random token kept in `%LOCALAPPDATA%\Backer`. Windows can't tell which program is on a local port, so MCP approval there is one shared "unverified" identity.
- **Design.** The UI follows the Turtlebox design system, the same one turtlebox.studio uses: warm neutrals (ivory, warm white, charcoal), one gold accent, Inter only (bundled in `app/ui/fonts`, SIL OFL), square corners and 1px rules instead of shadows. Status is a dot beside a word: a filled gold dot means backed up or running, a hollow ring means paused or waiting, and the danger colour means it needs attention. Tokens are at the top of `app/ui/style.css`, and light and dark follow the operating system. The "Refresh" icon keeps its two looping arrows, now charcoal on a warm-white tile with a gold centre. Screens: [Backer app redesign](https://claude.ai/artifact/2dNdoQ8ML1kFtPT86Q6uyC).

## Status and roadmap

Backer is early software. Backing up over SMB, NFS and SFTP, scheduling and folder watching, browse and restore, the integrity check, the deleted-files review, run summaries, licensing, updates and the tray work on macOS and Windows.

Not built yet: version history, the Mac App Store release, Windows code signing (wired up, waiting on Azure identity validation), an Intel Mac build, and rename detection. SFTP key login is not available on Windows. The service writes its own log to `agent.log` in its data folder (`~/Library/Application Support/Backer` on a Mac, `%LOCALAPPDATA%\Backer` on Windows); see [docs/user-guide.md](docs/user-guide.md).
