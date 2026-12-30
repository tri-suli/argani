# Contributing to Argani

## Building and checking

The bundled SQLite is compiled from C, so a C compiler is needed. On Linux the release binary is built for a
musl target, which also needs `musl-gcc` (package `musl-tools` on Debian and Ubuntu). On arm64 Linux, set
`CC_aarch64_unknown_linux_musl=musl-gcc`, because that package has no `aarch64-linux-musl-gcc`.

| Command | What it does |
|---------|--------------|
| `cargo xtask build` | Builds the frontend and the release binary, and copies them into the plugin |
| `cargo xtask check` | Runs the checks of every pull request |
| `cargo xtask check --stage <stage>` | Runs one stage, for example `structure` |

The benchmarks (`cargo xtask benchmark`) and the stage model (`cargo xtask stage-model`) are not part of
`cargo xtask check`; they run separately. The conformance of the implementation with the stage model
is the `stage_conformance` test target: `cargo xtask check` runs it at budget 0, and
`cargo xtask stage-model --human-steps <n> --conformance-steps <m>` at a larger one.

Run `cargo xtask` from the repository root or from `src/` and its subfolders, not from `plugins/argani/`,
`docs/`, or `sample-projects/`. It does not work from `src/tests/server/fuzz/` either, which is a workspace of
its own.

`cargo xtask nightly --part fuzzing` runs each target of that workspace for about 17 minutes, of which 15 must
be CPU time; `--group 2/3` runs the second third of them. It needs Linux, a C++
compiler, the nightly toolchain, and `cargo-fuzz`.

Run plain Cargo commands, such as `cargo build`, from `src/`. The workspace manifest is there, so they fail
at the repository root.

Some parts of the stages of `cargo xtask check` wait for a later part of the product. Each stage prints the
parts that it does not check yet; the list is `src/xtask/data/deferred-checks.toml`.

The versions of the development tools are listed in `src/xtask/data/tool-versions.toml`.

## Commits

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/). Versions
follow [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html).

## Tests and fixes

A test that proves a requirement carries a one-line marker comment directly above it, such as
`// req: FR-ART-018 AC 12, NFR-ART-001`. A regression test names its issue with `// bug: #142`.

The body of a `fix:` commit names the issue it repairs, and a test marked `bug:` with that number must exist.
A fix that needs no test says why in its body with `Fix-exempt: <reason>`. A commit that is already pushed
is corrected by a follow-up commit with one of these trailers:

- `Fix-reference: <sha> #<n>` names the issue of the earlier commit.
- `Fix-exempt: <sha> <reason>` says why the earlier commit needs no test.

`cargo xtask requirements-trace` checks the markers and these commits, as the `traceability` stage does.

## Branches

- `main` is the protected default branch. `develop` is the development branch.
- Branch names are `feature/<slug>`, `bugfix/<slug>`, `release/v<X.Y.Z>`, and `hotfix/v<X.Y.Z>`.
- `marketplace/v<X.Y.Z>` and `sync/<slug>` are outside these four kinds and are merged with a merge commit.
- The release workflow creates `marketplace/v<X.Y.Z>-rc.<n>` to test a candidate. It does not merge that
  branch, and it deletes it itself.
- Merged branches are deleted by hand. Delete a release or `hotfix` branch only after the marketplace pull
  request of that release is merged, because it is still needed when the final release fails.

## Everyday work

- Before release 1.0.0, ordinary work goes directly to `develop` without a pull request. Release fixes are
  the exception and always use a pull request.
- After release 1.0.0, the project uses Git-Flow with `feature`, `bugfix`, `hotfix`, and `release` branches.
  Every merge goes through a pull request, except the merge back from `main`, or when the owner explicitly
  says otherwise. A written exception is stated per change.
- Ordinary `feature` and `bugfix` branches start from `develop` and are merged into `develop` with a merge
  commit. `develop` is not frozen during a release.
- `cargo xtask check` must pass locally before a direct push to `develop`. A `develop` that fails in CI is
  fixed before any other work.

## Releases and hotfixes

- `release/v<X.Y.Z>` starts from `develop`. `hotfix/v<X.Y.Z>` starts from `main`, and its fixes are committed
  on that branch. Both are merged into `main` through a pull request with a merge commit. Squash and rebase
  are not used.
- A release branch has commits of its own: the version increase, the CHANGELOG, the release notes, and release
  fixes. The preparation commit is made directly on the release branch, before the first candidate. After
  1.0.0 the release notes are written as part of that preparation.
- A release fix is made on a `bugfix/<slug>` branch that starts from the release branch and is merged back into
  it through a pull request with a merge commit, also before 1.0.0. Then the candidate `rc.<n+1>` is created.
- A release branch is not merged into `develop`. Its content reaches `develop` through the merge back from
  `main`.
- `main` must not have a commit that the candidate branch lacks when its pull request is merged.
- Candidate tags are created on a commit of the candidate branch. Final tags are created on the merge commit
  in `main`.

### Keeping `develop` in step with `main`

After every merge into `main` (release, `marketplace.json`, `hotfix`, or synchronization), merge `main` into
`develop` directly, without a pull request, with `git merge origin/main`, so that `main` stays an ancestor of
`develop`. This applies before and after 1.0.0.

After every such merge, `CHANGELOG.md` on `develop` must be as follows:

- Every versioned section, from the first `## [X.Y.Z]` heading to the end of the file, is identical to the one
  on `main`.
- Entries that are not released yet are under `## [Unreleased]`.

Fix any difference, including one that merged without a conflict, in the merge commit before pushing it.

### A hotfix while a release branch is open

When a `hotfix` is merged into `main` while a release branch is open, the release branch must receive the fix
and its candidate is repeated:

1. Create `bugfix/<slug>` from the release branch and run `git merge origin/main` on it. Resolve the version
   conflict with the release version, and keep both CHANGELOG entries.
2. Open a pull request into the release branch. Merge `main` into `develop` too, and repeat the candidate.

Do this after the marketplace pull request of the `hotfix` is merged, so that the candidate is not repeated
twice.

### A final release that fails

When a final release fails and the code must change, fix the same version `X.Y.Z` on a `bugfix/<slug>` branch
from the same release branch. That branch also merges `main`, so that `main` is an ancestor of the release
branch. Then create the candidate `rc.<n+1>` and a second release pull request.

### After a release

The version on `develop` is increased to `X.(Y+1).0-dev` through a pull request from a `feature/<slug>`
branch, after the marketplace pull request of the release is merged and `main` is merged back.

## Who may merge and tag

- The owner merges into `main` by hand, unless the owner explicitly tells an automated agent to do it.
- An automated agent may merge into `develop` (pull requests and merges from `main`) and into a release
  branch.
- Automated agents use a GitHub token of their own, set up by the owner.
- Release tags follow the rule of `main`: the owner creates them, unless the owner explicitly tells an
  automated agent to do it.

## Documents

Documentation for users and contributors is written in English. Diagrams are separate `.mmd` files under
`docs/diagrams/`, linked from Markdown.
