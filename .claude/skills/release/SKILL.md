---
name: release
description: Publish a gb-cycle release, from choosing the version to checking the packages and the GBEmulatorShootout runs. Use when asked to prepare, publish, verify or repair a release.
---

# Release gb-cycle

`release.yml` does the mechanical part: version bump, release PR, required checks, squash merge, tag, GitHub Release with generated notes, and the ROM reports page. This skill covers what comes before and after it. How each workflow works is documented in [`docs/info/DESKTOP.md`](../../../docs/info/DESKTOP.md#release-packages); do not repeat its steps by hand.

Commands for this repository use the REST API because `gh` subcommands are not available in every environment. The shootout forks may reject a dispatch with a 403 when the token has no access to them. In that case, ask the maintainer to run the command, or run it on their machine with their permission.

## 1. Agree on the scope and the permissions

1. List what is new: `git fetch origin main --tags && git log --oneline <last tag>..origin/main`. Stop if there is nothing to ship.
2. Check that the last commit of `main` is green, and look for open pull requests that should go in first.
3. Propose a version and wait for the maintainer's explicit approval. The approval to release covers the squash merge that `release.yml` does. It covers nothing else.
4. In the same message, ask for approval to publish the results of both shootout forks (step 5), because it changes their public pages. Asking now avoids stopping the work halfway.

## 2. Test `main` as a nightly

The shootout downloads the Windows package of a release, so it cannot see `main` until there is one. Publish `main` as the rolling `nightly` pre-release, which never becomes the latest release:

```bash
gh api -X POST repos/pakitovic/gb-cycle/actions/workflows/release-windows.yml/dispatches \
  -f ref=main -f 'inputs[nightly]=true'
```

When it finishes, check that the `nightly` release names the expected commit. Then run the shootout against it from the fork's `feat/gbcycle-release-tag` branch, the only one with the `gbcycle_release` input. A run with that input never publishes:

```bash
gh workflow run ci-all.yml --repo pakitovic/GBEmulatorShootout-vulc --ref feat/gbcycle-release-tag \
  -f emulator=gb-cycle -f test=all -f gbcycle_release=nightly
```

The log of its `run-emulator` job prints most verdicts, but some `INFO` tests print none. Continue only if there is no `FAIL` and the `PASS` count matches the previous release, unless new tests explain the difference. Investigate any difference before releasing. Commits that touch only documentation do not need a new nightly.

## 3. Publish

Run it from `main`, with the version without the `v`:

```bash
gh api -X POST repos/pakitovic/gb-cycle/actions/workflows/release.yml/dispatches \
  -f ref=main -f 'inputs[version]=X.Y.Z'
```

If it fails before the tag exists, fix the cause and run it again: it reuses the release branch and pull request. An error about `RELEASE_PAT` means that the token expired and only the maintainer can renew it. If the tag exists, never move it.

## 4. Check the packages

The tag starts `release-linux.yml`, `release-windows.yml` and `release-macos.yml`. The release must end with three assets. Download each one and check its contents, not only that it exists:

| Asset | Check |
| --- | --- |
| `gb-cycle-windows-x86_64.zip` | The only DLLs are `SDL3.dll` and `vcruntime140.dll`. |
| `gb-cycle-linux-x86_64.tar.gz` | It has `gb-desktop` and any `libSDL3*.so*` that it needs. |
| `gb-cycle-macos-aarch64.zip` | `Info.plist` has the new version. The executable and SDL3 declare a minimum of macOS 11.0. |

Compare the sizes with the previous release and explain any large change. Check also that the generated notes start at the previous version and that `rom-reports-pages.yml` succeeded.

The macOS package comes from the GitHub runner, like the other two. If GitHub assigns no runner, the job is cancelled after about 15 minutes ("not acquired by Runner"), which is not a code failure. Tell the maintainer, who decides what to do for that release. A package built by hand is an occasional exception, not part of this process.

## 5. Update the shootout forks

With the approval from step 1, and only when the Windows asset is attached, run `ci-all.yml` from `main` in both forks. These runs use the latest release and publish the fork's page:

```bash
for repo in GBEmulatorShootout GBEmulatorShootout-vulc; do
  gh workflow run ci-all.yml --repo "pakitovic/$repo" --ref main -f emulator=gb-cycle -f test=all
done
```

Check that both runs have no `FAIL`, then compare `gb-cycle.json` in each `gh-pages` branch with its previous commit. Compare only `result` and `screenshot` for each test: the time fields change in every run. Report every verdict or screenshot that changed.

## 6. Report

Give the maintainer the release link, what it contains, the shootout totals compared with the previous release, and anything that did not go as expected. If a step of this skill was wrong or missing, propose the change to this file in a pull request.
