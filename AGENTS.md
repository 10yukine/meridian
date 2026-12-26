# Meridian: notes for coding agents

Read this first, then `docs/meridian/2026-12-audit-plan.md` for ranked work, its status and handoff notes.

Joshua also keeps an `AGENTS.md` and `AGENT_LOG.md` in the workspace folder on his PC. If you can see them, follow them too. **Where they disagree with this file, the workspace files win**, and `AGENT_LOG.md` stays the shared log between agents.

## What this repo is

An Android port, with iOS in progress, of Horizon, a Rust version of Minecraft: Java Edition. Most files belong to upstream Horizon and get synced every few days. See `CONTRIBUTING.md`.

**Ours, edit freely:** `crates/meridian-android`, `crates/meridian-launcher`, `crates/horizon-client/src/mobile_launcher`, `packaging/android`, `docs/meridian` (new, holds the plan), `tools/meridian` (doesn't exist yet; plan item 3 creates it).
**Upstream's:** nearly everything else. Change it only where a phone needs it, keep the edit tiny, and never delete or tidy it. Every extra change is a conflict at the next sync. Gate phone-only code with `cfg`, and check that desktop still compiles.

## Docs that don't apply here

`docs/ci-runners.md`, `docs/release-flow.md` and `docs/operations.md` describe upstream's machines and workflows. This fork has none of them. Don't push `try/` branches and don't run `gh workflow run checks`. The only workflow is `ios-zero`, on the `ci/ios-zero` branch.

## Commands

| Goal | Command |
|---|---|
| Launcher tests | `cargo test --locked -p meridian-launcher` |
| Mobile launcher tests | `cargo test --locked -p horizon-client-lib --lib mobile_launcher` |
| Desktop still compiles | `cargo check --locked -p horizon-client --lib` |
| Android build | `packaging/android/README.md` |
| One Python module | `python3 -m unittest tests.<module>` |

Prefer `cargo check -p <crate>` to a workspace build. Run a real compile before you call a merge or a `cfg` change done, because this repo's history has several "compile fix" commits right after merges.

## Python tests that already fail

On a clean checkout of `4bdec7ec`, 22 modules failed for reasons you didn't cause. The plan lists them. Compare against that list before you chase a failure.

## Rules

- Get Joshua's yes before you open or merge a PR, publish a release, delete branches, enable a workflow or install software.
- This repo is public. Never commit game files, decompiled code, signing keys, account IDs or tokens.
- Test Android changes on a phone and name the phone.
- Don't bypass a failing hook with `--no-verify`. Find out why it failed.

## Save your context and the PC

- `gfx.rs`, `realms.rs` and `game.rs` run from 11,000 to 15,700 lines. Search with `rg -n`, then read a range.
- About 15 Python tests read `game.rs` as text. After you edit it, find them with `git grep -l 'horizon-client/src/game.rs' -- 'tests/*.py'` and run them.
- Setting `RUSTFLAGS` replaces the repo's `-Zthreads=8` and builds a second copy of everything. Leave it unset.
- Agents sharing one `target` folder wait on each other's build lock. Use one git worktree and one `CARGO_TARGET_DIR` per agent, if the disk has room.
