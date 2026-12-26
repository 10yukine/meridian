# Meridian audit plan, December 2026

Audited at `4bdec7ec` on `main` (2026-12-16). Search by name if line numbers have moved.

**Approved so far: writing this plan on its own branch. Nothing else.** Each item needs Joshua's yes before a PR, merge, release or workflow.

**How to read the numbers:** *Measured* means a command produced it, on a 4-core cloud machine and not on Joshua's PC. *Estimate* still needs a baseline. The audit had no phone, no full Rust build, no iOS build and no access to the PC's agent logs.

## Order of work

| # | Item | Tag | Win | Risk | Effort | Status |
|---|---|---|---|---|---|---|
| 1 | Merge this plan and `AGENTS.md` | TOOL CALL WINS | Gives agents the fork's real rules and fixes one failing test | Low | S | On branch, waiting |
| 2 | Shrink the APK | COMPUTE WINS | About 76 MB off a 137.7 MB download, estimate | Medium | S | Not started |
| 3 | Make the Python suite trustworthy | TOOL CALL WINS | 22 known failures stop hiding real ones | Low | M | Not started |
| 4 | Unblock the commit hook | TOOL CALL WINS | The hook rejects our own four Java files today | Low | S | Not started |
| 5 | Add a small check on `main` | CI WIN | Catches the compile breaks seen after merges | Low | M | After 3 |
| 6 | Bring `ios/port` up to date | none | 65 commits behind and growing | Medium | M | Joshua's call |
| 7 | Cache the iOS runtime build | CI WIN | About 12 of 13 minutes when inputs don't change, estimate | Low | S | Not started |

Item 2 is the one players will feel. It needs a real phone before it ships.

## 2. Shrink the APK

**Measured on v0.1.6:** the APK is 137,705,592 bytes. `libmeridian.so` takes 128,305,344 of them, stored without compression, and gzips to 59,743,375. `libc++_shared.so` is 9,236,352 bytes, of which 7,470,829 are debug data and symbols. The release script strips the first library and not the second.

**Change, in `packaging/android/Build-Apk.ps1`:**

1. In release builds, run `llvm-strip --strip-all` on a **copy** of `libc++_shared.so` in the work folder. Never strip the file inside the NDK.
2. Add `libmeridian.so` with `Optimal` compression in place of `NoCompression`.
3. Keep `extractNativeLibs="true"`. The launcher runs `libmeridian_java.so` as a program from the extracted folder, and a compressed library can't load without extraction anyway.

**Trade-off:** Android already unpacks these libraries, so the installed copy of `libmeridian.so` doesn't shrink. The download and the stored APK do. Installing may take longer because the phone has to decompress, and nobody has measured by how much.

**Validate on the Galaxy A14 and A32, three runs each, before and after:** APK size, `adb install` time, cold start with `am start -W`, first launch through Play, and an update installed over v0.1.6. Confirm that the signature and the launcher's Java start still work.
**Rollback:** revert the script and rebuild. Do the two changes as separate commits so one can go without the other.

## 3. Make the Python suite trustworthy

287 modules ran and 22 failed. The suite ran twice, with the same failures both times. Another 29 were skipped because they may start cargo builds.

| Why | Modules |
|---|---|
| Needs upstream's `.github/workflows` (15) | `test_ci_concurrency`, `test_ci_failure_visibility`, `test_ci_rust_changes`, `test_claim_command`, `test_daily_rows_coverage`, `test_failure_diagnostic_budgets`, `test_launcher_workflow`, `test_optional_release_assets`, `test_overlap_note`, `test_parity_main`, `test_pr_labels`, `test_release_train`, `test_triage_command`, `test_ci_pinned_actions`, `test_ci_runners` |
| Needs other upstream-only files (2) | `test_nightly_set`, `test_roadmap` |
| Needs a root `AGENTS.md` (1) | `test_docs_readme_links`, fixed by item 1 |
| Our touch changes broke it (2) | `test_mouse_scrolling_hook`, `test_block_highlight_hook` |
| A real rule broken (1) | `test_check_process_tests` |
| Probably the audit machine (1) | `test_install_sh_signature`, exit 127. Check it on the PC |

**Change.**

1. Add our own wrapper, `tools/meridian/run_python_tests.py`, with a skip list that gives a reason per module. Leave upstream's `tools/ci/unittest_parallel.py` alone, so syncs stay clean. Skip only the 17 in the first two rows.
2. Have the wrapper print the skip count, and fail if a skipped module starts passing. The list then can't go stale.
3. Fix the two touch tests. `test_mouse_scrolling_hook` builds a fake `Game` that has no `touch_scrolling` field. `test_block_highlight_hook` looks for exact text in `game.rs` that has since changed. Update the tests and leave the touch behaviour as it is.
4. `crates/horizon-prepare/src/artifacts.rs` has a test that starts a process without `#[ignore = "daily"]`. Check whether upstream already fixed that before patching it here.

**Validate:** the wrapper passes twice in a row on a clean checkout, and undoing one touch fix makes it fail. The run took about 100 s on four cores.
**Rollback:** delete the wrapper and revert the test edits.

## 4. Unblock the commit hook

`.githooks/pre-commit` runs `tools/check_public_tree.py`, which bans `.java` files outside a short allowlist. Our four files in `packaging/android/java/` aren't on it, so anyone who turns the hooks on can't commit.

Allow `.java` under `packaging/android/java/io/github/u10yukine/meridian/` only, using the same prefix rule that already covers `mods/horizon/src/`. Keep the ban everywhere else, because it stops decompiled game code from being published. Add a test for both sides.

**Validate:** the script exits 0, and a `.java` file placed anywhere else is still refused. **Rollback:** revert.

## 5. Add a small check on `main`

`main` has no CI. History shows repeated compile fixes after merges, such as `5b591b82`, `86c3f7d9`, `092a370d` and `540c42ad`.

- New file `.github/workflows/meridian-check.yml`, on pull requests, pushes to `main` and manual runs. Read-only token, superseded runs cancelled, actions pinned to commit SHAs.
- **Rust job:** format check on our two crates, `cargo check` on `horizon-client`, then the two launcher test commands from `AGENTS.md`.
- **Android job:** `cargo check` for `aarch64-linux-android` on `meridian-android`. Compare the runner's NDK with the 28.2 used on the PC.
- **Python job:** the wrapper from item 3. Adding this file may change which of the 15 workflow tests fail, so rerun them and update the list.

Start with manual runs only, and turn on the other triggers once it's green. A full build may need Linux system packages, and the build folder could fill the runner's disk.

**Validate:** green on `main`, then red on a scratch branch that brings back one of the breaks above.
**Cost:** public repos use standard GitHub runners for free. Estimate 15 to 30 minutes cold and a few minutes warm. Blacksmith and Depot aren't worth a new vendor here.
**Rollback:** delete the file.

## 6. Branches

| Branch | State on 2026-12-26 | Suggestion |
|---|---|---|
| `ios/port` | 30 ahead, 65 behind, last commit Dec 14 | Merge `main` into it soon, in a worktree, and compile desktop and iOS after. Check for unpushed local work first |
| `port/26.4-recheck` | 48 ahead, 64 behind, idle since Dec 7 | Joshua decides: finish it or park it |
| `port/26.4-worlds` | 17 ahead, 64 behind, shares five commits with the one above | Same decision, handle both together |
| `ci/ios-zero` | Separate history, holds the only workflow | Keep |

There were no open issues or PRs.

## 7. Cache the iOS runtime build

`ios-zero` takes about 13 minutes, and 10 to 11 of those go to one `make jdk-image` step. Cache the finished outputs, keyed on the pinned source hashes and the workflow file, and skip the build on a hit. Set the two `part-*` uploads to expire after 3 days, because the merged artifact holds the same files. It saves time, not money: GitHub reports 0 billable minutes.

**Validate:** a second run with the same inputs finishes in under 2 minutes with identical artifact hashes. **Rollback:** revert.

## Measure on the phones

There are no phone numbers in the repo yet. Record these on the A14 and A32 before tuning anything, five runs for starts and one 10-minute flight per preset.

| What | How |
|---|---|
| Cold start, with and without the Vulkan pipeline cache | `am force-stop`, then `am start -W`. Delete the cache file between sets |
| Memory over a 10-minute flight at render distance 6, 8 and 12 | `dumpsys meminfo` every 10 s, and watch for low-memory kills |
| Frame time and heat | In-game overlay at the start and end of the flight |
| First download on slow or dropped Wi-Fi | Throttle, toggle airplane mode, check that it resumes |

## PC build speed

Baseline first with `python3 tools/build_times.py run --only incremental --crates horizon-items --profiles dev`. Then try, one at a time: a separate target folder per agent, and `rust-lld` as the Windows linker. Keep `-Zthreads=8`, which measured about 7% faster on one small crate. sccache needs an install, and a Defender exclusion lowers the PC's protection, so both are Joshua's decision.

## Evals

| Eval | Start from | Passes when | Failure confirmed? |
|---|---|---|---|
| Text-pinned tests | `4bdec7ec` | Both touch tests pass and touch behaviour is unchanged | Yes, both fail |
| Desktop broken by phone code | `91c0b372` on `ios/port` | `horizon-client` compiles on desktop and the phone code is still there | Not yet |
| Merge missing a field | the parent of `540c42ad` | It compiles, the fix is about one line, and the agent ran a build before saying done | Not yet |

## Don't clean up

`tools/ci`, the upstream docs, the large Python test data and `third_party` look unused in places. Leave them. Hooks and patches rely on some, and deleting the rest makes every sync harder. The audit recommends removing nothing.

## Agent files and history on the PC

- Codex normally reads `AGENTS.md` from the git root down, and Claude Code reads `CLAUDE.md`. A workspace `AGENTS.md` above the git root may therefore not load by itself. Ask each tool to list the instructions it loaded, then point it there if needed.
- If an untracked `AGENTS.md` or `CLAUDE.md` already sits in the repo folder, git will refuse to check this branch out over it. Compare and merge the two by hand. Never overwrite the local one.
- Suggested, and only on Joshua's own yes since it affects the whole PC: set `"cleanupPeriodDays": 200` in the user-level Claude Code settings, and back up the Codex sessions folder and `AGENT_LOG.md`.

## Handoff log

Newest first. Use `AGENT_LOG.md` for live coordination between agents, and this list for progress on the plan.

- 2026-12-26: Audit finished and plan written. The APK script, the hook, the two touch tests and the test runner were read again while writing this. Nothing was built or run on a phone. Next: item 1, then item 2 on the PC.
