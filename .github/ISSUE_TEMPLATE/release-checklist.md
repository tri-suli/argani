---
name: Release checklist
about: Track the checks of one release, from the first candidate to the post-release checks
title: "Release checklist: vX.Y.Z"
labels: "release:checklist"
---

- Fill in the result and the evidence of every item. The result is `pass`, `fail`, or `n/a` with a reason.
- Items marked (1.0.0) apply to the 1.0.0 release only; use `n/a` for later releases.
- Do not link private evidence; record only its result and date.
- Close this issue after all three groups are filled in.

## 1. Before the final tag (on the candidate)

Do not create the final tag while an item in this group is empty or failed.

| # | Check | Requirement | Result | Evidence |
|---|-------|-------------|--------|----------|
| 1 | All CI and version checks pass on the candidate tag | `req: FR-REL-006 AC 1, NFR-REL-001` | | |
| 2 | The version increase matches the `Unreleased` entries (after 1.0.0) | `req: FR-REL-007 AC 1` | | |
| 3 | The CHANGELOG section and the release notes are complete | `req: FR-REL-011 AC 2, FR-REL-012` | | |
| 4 | The manual WCAG 2.2 AA checklist for the office passes 100% in both languages and both themes: one row per level A and AA success criterion, with the result `automated` (naming the scanner rule that covers it), `pass`, `fail`, or `not applicable` with a reason; 100% means no `fail` and no empty row | `req: NFR-UXF-001` | | |
| 5 | Checked with one screen reader on Linux and one on macOS, on any architecture: open the board, read one card, send one answer | `req: NFR-UXF-004` | | |
| 6 | Changed catalog translations are reviewed in both languages | `req: NFR-UXF-007` | | |
| 7 | The candidate installs on a clean machine or a clean Claude Code configuration directory on all four platforms, the digest of the installed binary matches the zip, and the binary runs on macOS; from the second release on, the update from the previous release is tested too | `req: NFR-DST-005, M-OVR-06` | | |
| 8 | A real-model `/argani:init` session is run on each platform with written steps | `req: FR-DST-005 AC 2` | | |
| 9 | File permissions in the plugin cache are recorded before and after the first command | `req: FR-DST-002 AC 3` | | |
| 10 | TK-01 to TK-17 pass or their limitation is documented, including interactive TK-07, TK-15, and TK-17 | `req: FR-AGT-018 AC 1` | | |
| 11 | The office opens without the outdated-browser message in Firefox 128 (exactly this version, from the Mozilla release archive) and in Safari 16.4; if Safari 16.4 is not available, use the oldest Safari available to the tester and record its version under `Known limitations` in the release notes | `req: FR-TEC-022 AC 6, NFR-TEC-003` | | |
| 12 | The binary size of all four targets is within the limit | `req: NFR-TEC-001` | | |
| 13 | The duration of the `structure` stage is read from the last five `check.yml` runs on `develop` | `req: NFR-STR-001` | | |
| 14 | No milestone or issue contains phase status notes | `req: FR-STR-015 AC 3` | | |
| 15 | `git ls-files '*.py'` lists no file outside the allowed fixture folders, and every row of the mapping from the old Python modules is resolved | `req: FR-ARC-018 AC 1` | | |
| 16 | The minimum Claude Code version is the same in the binary, the documentation, the requirements, and `engines` | `req: FR-AGT-017 AC 1` | | |
| 17 | (1.0.0) The owner accepts the virtual office improvements | `req: FR-OFC-028 AC 1` | | |
| 18 | (1.0.0) The required references are in the README and the release notes | `req: FR-REL-013 AC 1` | | |
| 20 | (1.0.0) The repository address is the same everywhere | `req: FR-REL-014 AC 1` | | |
| 21 | (1.0.0) The trial conversion of the pilot data is recorded | `req: FR-REL-020 AC 1` | | |
| 22 | (1.0.0) M-REL-04 is met, and every use of the Python version after the self-hosting milestone is recorded | `req: M-REL-04, FR-REL-005 AC 2` | | |
| 23 | (1.0.0) The Python repository is archived and offers no marketplace | `req: FR-REL-015 AC 2` | | |
| 24 | (1.0.0) Every other Must requirement with manual verification has evidence, listed per ID, including FR-QAS-031 AC 4 once on Linux and once on macOS | `req: FR-REL-009 AC 1, NFR-OVR-006, FR-REL-001, FR-REL-002, FR-REL-019, FR-QAS-031 AC 4` | | |
| 25 | (1.0.0) All requirement documents of the 1.0.0 package are approved at the current package version | `req: FR-REL-009 AC 1, M-OVR-09` | | |
| 26 | (1.0.0) All metrics with a target are met, with the location of the evidence | `req: FR-REL-009 AC 1` | | |
| 27 | (1.0.0) 100% of the Must requirements pass on the minimum Claude Code version, and M-AGT-06 is 0 | `req: M-OVR-07, M-AGT-06` | | |
| 28 | (1.0.0) The end-to-end test of a non-code project without version control passes | `req: FR-OVR-012, FR-REL-009 AC 1` | | |
| 29 | `main` is an ancestor of the candidate branch, the release branch has changed only through pull requests since `rc.1`, and `candidate-install-test` is `success` on the chosen candidate | `req: FR-REL-016 AC 3, FR-REL-016 AC 11, FR-REL-018 AC 6` | | |
| 30 | Every repository setting that is due is enabled, including `main-checks` | `req: FR-REL-022 AC 1` | | |
| 31 | `.github/` on `main` is in sync with `develop` | `req: FR-REL-017 AC 4` | | |
| 32 | (1.0.0) `SECURITY.md` exists, and the README states that only the latest release receives fixes | `req: FR-REL-022 AC 3, FR-REL-021 AC 3` | | |

## 2. After the final tag, before the marketplace pull request is merged

Do not merge the marketplace pull request while an item in this group is empty or failed.

| # | Check | Requirement | Result | Evidence |
|---|-------|-------------|--------|----------|
| 1 | The tree of the final tag is the same as the candidate that passed | `req: FR-REL-009 AC 2` | | |
| 2 | `SHA256SUMS` is the same as the candidate's, and there are exactly two assets | `req: FR-REL-009 AC 3, FR-REL-008 AC 2` | | |
| 3 | The pull request only changes the `marketplace.json` entry, with `version` `X.Y.Z`, the `url` of the final tag, and the `sha256` from `SHA256SUMS` | `req: FR-REL-011 AC 4, FR-REL-018 AC 7` | | |
| 4 | The installation test passes on all four platforms with the URL of the pull request branch | `req: NFR-DST-005, FR-REL-009 AC 4` | | |

## 3. After the release

| # | Check | Requirement | Result | Evidence |
|---|-------|-------------|--------|----------|
| 1 | The digest of the file at `url` on `main` matches the `sha256` of the entry | `req: FR-DST-004 AC 1` | | |
| 2 | Installation from `main` passes; the update from the previous release passes (after 1.0.0) | `req: NFR-DST-005, FR-DST-004 AC 4` | | |
| 3 | `main` is merged back into `develop`, the versioned CHANGELOG sections are the same on both, and `develop` entries that are not part of this release are under `Unreleased` | `req: FR-REL-016 AC 1, FR-REL-016 AC 2, FR-REL-016 AC 12, FR-REL-011 AC 5` | | |
| 4 | Pull requests to `main` were merged in the right way and by the right person | `req: FR-REL-016 AC 5, FR-REL-016 AC 7` | | |
| 5 | The version on `develop` is increased through a pull request after the marketplace change of this release is merged back | `req: FR-REL-016 AC 13` | | |
