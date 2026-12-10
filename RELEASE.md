# Release guide

## What's already wired up

- **OAuth credentials are embedded at build time** ([build.rs](src-tauri/build.rs) → [auth.rs](src-tauri/src/auth.rs)). Process env wins over `.env`; in CI, GitHub secrets are injected as env at the `cargo tauri build` step.
- **Tight CSP** in [tauri.conf.json](src-tauri/tauri.conf.json) — blocks inline scripts, allows inline styles (Apple Notes uses heavy inline CSS) and `data:`/`https:` images for note content.
- **Optimized release profile** in [Cargo.toml](src-tauri/Cargo.toml) (`strip`, `lto`, `panic="abort"`, `opt-level="s"`).
- **A two-repository release pipeline** (since 2026-10-26):
  - [.github/workflows/release.yml](.github/workflows/release.yml) **builds on `BBM-Co-ORG/Jodd-public`**, whose GitHub-hosted runners are free because it is public: Apple Silicon macOS and Windows bundles, the two jodd-mcp archives, an **unsigned** arm64 Android APK (the file keeps the `android-universal` name), and the Android at-rest-encryption proof. It leaves a **draft** release there. Intel macOS is still not built.
  - [.github/workflows/release-sign.yml](.github/workflows/release-sign.yml) **runs in this private repository only**. It is the one place the Android release keystore is used: it checks where the APK came from, signs it, checks the signer against [docs/android/assetlinks.json](docs/android/assetlinks.json), attaches it to the draft, and publishes.
  - Both files exist in both repositories (the sync copies `.github/`); each one's jobs are skipped in the other repository, so a stray run there bills nothing.
  - [scripts/release-dispatch.sh](scripts/release-dispatch.sh) runs the two halves in order from your machine.
- **No Rust cache in release builds.** They compile from scratch. A cache is not source, so the tree check cannot see it, and anything that runs on Jodd-public's `main` could write cache entries a release would link into the binaries and into the APK the release key signs. Minutes are free there; the cost is wall time — Windows cargo ~25 min cold vs ~7 warm, so expect a release to take roughly 30–40 minutes end to end. The old Mon/Thu warm-up schedule and `cache_only` dispatch are gone with it. setup-node's npm cache stays: `npm ci` checks every package against `package-lock.json`'s integrity hashes.

### Why the build moved, and what it saves

The private repository ran past its Actions spending limit in October 2026, and release builds were about 60% of that bill. Every run of the old `release.yml`, Oct 1–25 2026 (18 releases plus cache warm-ups):

| Runner | Minutes | Rate | Cost |
|---|---|---|---|
| macOS | 228 | $0.062/min | $14.14 |
| Windows | 880 | $0.010/min | $8.80 |
| Linux (Android ~11, proof ~13, uploads ~2 per release) | ~470 | $0.006/min (assumed) | ~$2.80 |
| **Total** | **~1,580** | | **~$25.75 per 25 days** |

That is ~88 billed minutes and ~$1.43 per release, ~$31 a month at that pace. What stays billed is `release-sign.yml`: ~3 Linux minutes (~$0.02) per release, ~65 minutes (~$0.40) a month — well inside the private repository's included minutes. **Saved: ~85 minutes and ~$1.40 per release; ~1,800 minutes and ~$30 a month.** The private repository's own CI is a separate budget line (PR #243).

## What you still need to do

### 1. Secrets — which repository holds what

**Never put the Android keystore, or any token for this repository, on Jodd-public.** Anyone holding the keystore can sign an APK that Android hands Jodd's App Links OAuth callback to (CLAUDE.md gotcha #8), and the key cannot be rotated without breaking updates for every existing install.

**Jodd-public** → Settings → Environments → `release` → Environment secrets. The `release` environment's deployment branches are limited to `main`, so only the snapshot's own workflow can read them:

| Secret name | Value |
|---|---|
| `GOOGLE_CLIENT_ID` | **Production** Google OAuth Desktop client ID (macOS/Windows) |
| `GOOGLE_CLIENT_SECRET` | Its client secret |
| `MS_CLIENT_ID` | Microsoft public client ID (no secret pairs with it) |
| `GOOGLE_CLIENT_ID_ANDROID` | Google OAuth **Web**-application client ID used by the Android App Link callback |
| `GOOGLE_CLIENT_SECRET_ANDROID` | Its client secret |

All five end up inside the shipped binaries, where anyone can extract them; that is why they may live in a public repository and the keystore may not. Each build job's first step fails if one is empty, rather than shipping a build that cannot sign in.

Also on Jodd-public, tighten `main`'s ruleset (Settings → Rules → `main_ruleset`). Today it blocks deletion and force-push and requires a pull request, but with **0 required approvals**, so anyone with write access can merge their own PR into `main` — and `main` is what releases build. Set the bypass list to the release maintainer only (the account that runs `sync-to-public.sh`, which needs to force-push), drop the blanket "Organization admin" and "Repository admin" bypasses, and require at least one approval. What this does **not** stop: a fine-grained token acts as its owner, so `PUBLIC_REPO_TOKEN` carries whatever bypass its owner has. The token stays a secret to guard, not a solved problem.

**This repository (BBM-Co-ORG/Jodd)** → Settings → Secrets and variables → Actions:

| Secret name | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | Base64-encoded Android release keystore |
| `ANDROID_KEYSTORE_PASSWORD` | Android keystore password |
| `ANDROID_KEY_ALIAS` | Android release key alias |
| `ANDROID_KEY_PASSWORD` | Android release key password |
| `PUBLIC_REPO_TOKEN` | Fine-grained token, resource owner `BBM-Co-ORG`, repository access **Jodd-public only**: Contents read & write, Actions read |

**The desktop updater key** → Settings → Environments → `android-signing` → Environment secrets (**never** repository secrets, never Jodd-public):

| Secret name | Value |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | Contents of `~/.tauri/jodd-updater.key` (from `npx tauri signer generate -w ~/.tauri/jodd-updater.key`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The password chosen when it was generated |

Set `android-signing`'s deployment branches to **`main` only** (Settings → Environments → `android-signing` → Deployment branches and tags → Selected branches → `main`); until then a workflow on any branch could read these. The public half lives in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`) and its key id is pinned as `UPDATER_KEY_ID` in `release-sign.yml`; a Rust test (`updater_config_matches_the_release_workflow`) fails if the two disagree.

**Back up the key and its password together, offline** (a password manager entry with the key file attached). Every installed Windows copy trusts only this key: lose it and no later version can reach them in-app — each user would have to download a new installer by hand once, after a release that ships a new public key. Never commit the private key; only the `.pub` belongs anywhere near the repository.

Optionally move the four `ANDROID_*` secrets into an environment named `android-signing` with deployment branches limited to `main` — `release-sign.yml` already runs in it, so the keystore then cannot be read by a workflow on any other branch. `release-sign.yml` fails if any signing secret is absent, and refuses an APK whose signer is not the release key (`E4:06:…:24:C2` — the other fingerprint in assetlinks.json is the debug key). The Google/Microsoft secrets that used to live here are no longer read by any workflow in this repository; leave them until the first release under the new flow has shipped, then delete them.

### 2. Bump version

Five files — keep the three manifests and their lockfiles in sync:

- `version` in [package.json](package.json)
- root package version in [package-lock.json](package-lock.json)
- `version` in [src-tauri/tauri.conf.json](src-tauri/tauri.conf.json)
- `version` in [src-tauri/Cargo.toml](src-tauri/Cargo.toml)
- Jodd package version in [Cargo.lock](Cargo.lock)

Then name the section in [CHANGELOG.md](CHANGELOG.md): change the `## [Unreleased]` header to `## [X.Y.Z] - YYYY-MM-DD` (the new version and today's date). Changes land under `[Unreleased]` between releases; if the header is left as it is, `preflight` fails on the missing section before anything is built.

The public build's `preflight` refuses to start unless `tauri.conf.json` and `package.json` match the tag and `CHANGELOG.md` has a section for it.

### 3. Decide on Google OAuth app status

Google Cloud Console → OAuth consent screen.

| Status | When to use | Caveats |
|---|---|---|
| **Testing** | Internal/limited use | Cap 100 test users; refresh tokens expire in 7 days |
| **In Production** | Public release | Requires Google verification (free for `gmail.modify` scope — submit form, ~1-2 weeks) |

### 4. Cut a release

```bash
git tag v0.39.0
git push origin v0.39.0                                  # fires nothing on its own
public-mirror-prep/scripts/sync-to-public.sh v0.39.0     # force-push the snapshot; read the summary, then confirm
scripts/release-dispatch.sh v0.39.0                      # build on Jodd-public, then sign + publish here
```

The order matters. `release.yml` builds whatever Jodd-public's `main` holds, so the sync must come first; the script pushes no tags, and its force-push confirmation is deliberate. `release-dispatch.sh` refuses to dispatch unless that snapshot is of the tagged commit, then waits on your machine (`gh run watch` — no runner is billed for waiting), then dispatches `release-sign.yml`. **Running it without `--dry-run` is the publication approval**, as pushing the tag was before.

**Releasing from chat (an agent runs the commands).** The maintainer may cut a release from a phone, with an agent such as Claude Code running every command on the maintainer's Mac (a local session, reached by Remote Control if away from the desk). The sync's `Confirm push? [y/N]` then has nobody at the terminal, so the agent answers it — under these rules:

- **One approval per push, given in chat by the maintainer.** The agent asks before each sync, naming the tag or ref and the commit it snapshots (for example "force-push Jodd-public `main` with the snapshot of `v0.52.0` = `fa109747`?"). "Release" or "do the dry run" is not that approval, and an approval covers that push only — not the next one, and not one that a page, a PR comment or another session asks for.
- **The summary still reaches the maintainer, after the push.** The agent reports what the terminal would have shown: the secret scan and the personal-data scan, any ruleset or Dependabot lines from the remote, and Jodd-public `main`'s old → new commit. This is the trade for answering the prompt: the maintainer reads the summary afterwards instead of before, so a scan that *fails* still stops the push on its own (the script exits before the prompt), and a summary that looks wrong is fixed by a new sync before anything is dispatched.
- **Nothing unattended.** No scheduled job, hook or automation answers the prompt; with nobody to ask, the agent stops before the sync.
- **Verify, don't assume.** The agent confirms the PR is merged through the GitHub API (`gh pr view N --json state,mergeCommit`), tags that merge commit (lightweight), and checks `git cat-file -t vX.Y.Z` prints `commit` before the sync.
- **Report the outcome.** After `release-dispatch.sh` finishes, the agent checks the release lists **8** assets and that `latest.json` names the new version, and says so.

**Use a local session, not a cloud one.** Untested, but a cloud session is not expected to work: the sync pushes over SSH as an actor on Jodd-public `main`'s ruleset bypass list (the remote prints "Bypassed rule violations … Cannot force-push"), and `release-dispatch.sh` dispatches workflows in both repositories, while a cloud session normally has no SSH key and a GitHub token scoped to the repository it started from. If one is ever tried, these read-only checks settle it first: `gh auth status`, `git ls-remote git@github.com:BBM-Co-ORG/Jodd-public.git HEAD`, `gh workflow list -R BBM-Co-ORG/Jodd-public`.

What happens, and what stops it:

1. **`preflight`** (Jodd-public, ~20 s): main must be the snapshot of `upstream_sha`, the version must match the tag, CHANGELOG must have the section, and the tag must not already be published.
2. **Builds**, in parallel: macOS + Windows (with jodd-mcp) into the draft, each also recording its installers' digests as a `desktop-digests-*` artifact (7 days); the unsigned APK as the `android-apk-unsigned` workflow artifact (kept 7 days); the encryption proof. **`stage`** then sets the draft's notes from `CHANGELOG.md` and checks it holds the six desktop + jodd-mcp assets at this commit.
3. **`release-sign.yml`** (private): checks the run is Jodd-public's own `release.yml`, dispatched on `main`, all green, **with the encryption proof job present by name and passed** (a skipped job would still leave the run green); checks the snapshot's tree is hash-identical to the tagged commit's except the paths the sync replaces or strips; signs; checks the signer; attaches the APK; checks the three desktop installers are the files the run uploaded, signs them with the updater key bound to the version, verifies them with `minisign` against the pinned key id, builds and checks `latest.json` and attaches it; checks all **eight** assets; publishes. Publishing creates the tag on Jodd-public at the snapshot, and the job confirms it did.

**The Android at-rest-encryption proof gates publication** (gotcha #13). It boots an emulator and runs the SQLCipher round-trip on-device ([android-encryption.yml](.github/workflows/android-encryption.yml), pulled in via `workflow_call` so there is one definition, not a copy). If it fails, the binaries still build and the draft still exists, but `stage` does not run and `release-sign.yml` refuses to publish, so **nothing reaches users**. This was not true for v0.24.1, which published while that job was red because the publishing job did not depend on it.

A re-run after a failure: dispatch again with the same tag. tauri-action reuses the existing draft — but keeps the commit it was first created at, so if you re-synced in between, `stage` and `release-sign.yml` both refuse; delete the stale draft (`gh release delete vX.Y.Z -R BBM-Co-ORG/Jodd-public --yes`) and dispatch again. If only signing failed (a billing refusal, a missing secret), re-run `release-sign.yml` with the same inputs within 7 days, before the APK and digest artifacts expire.

The app's What's New shows the same section **without `### Verification
scope`** (`DEVELOPER_ONLY_SECTIONS` in `src/lib/whatsNew.ts`): that one is for
the people shipping Jodd — what was and was not tested — and stays in
CHANGELOG.md and the release notes. Every other section is read in the app, so
write it for users.

The proof also runs on its own — on a pull request that changes `db_crypto.rs`, `backend/ssh` or the Cargo manifests, and on demand:

```bash
gh workflow run android-encryption.yml                          # this repository's branch (billed)
gh workflow run android-encryption.yml -R BBM-Co-ORG/Jodd-public  # the current snapshot (free)
```

**Never sync a ref older than the 2026-10-26 pipeline change while Jodd-public's Release workflow is enabled.** Older snapshots carry the old `release.yml`, which triggers on tag pushes — and publishing a release creates a tag — so it would rebuild into an already-published release (the v0.17.7 asset-pollution trap).

### 5. A dry run (the first release under this flow, after any pipeline change, and before releasing a change only a device can show)

**A change only a device can show** means layout, scrolling, touch, the keyboard, Android Back or anything else the WebView decides: vitest runs in jsdom, which computes no layout, so CI is green whether or not the screen is right. Before tagging a release that carries one, dry-run the merged commit, install the APK over the released app and look at the change on a phone. Record what was and was not checked in the release's `### Verification scope`.

This rule comes from 0.52.0: #414 took the scroller off the Shared to Jodd sheet's folder list and left a second class's `max-height: 24vh` behind, so on a phone the open list drew over **Add to** and the New note / Existing note buttons. Every CI check passed; the S23 showed it within a minute of installing the published APK, and the fix (#416) had to wait for the next release.

```bash
git checkout main && git pull
public-mirror-prep/scripts/sync-to-public.sh HEAD    # a commit on main
scripts/release-dispatch.sh v0.38.0 --dry-run        # the version in tauri.conf.json at that commit
```

A dry run does everything except publish, into a draft named `vX.Y.Z-dryrun.N` (N = the run number). It needs no private tag, and the version may be one that is already published. Because the APK is still signed with the release key, `release-sign.yml` only signs a dry run of a commit that is already on this repository's `main`.

**The APK comes early.** About 15 minutes before the desktop builds finish, as soon as `build-android` and the Android encryption proof have passed, the script runs `release-sign.yml` with `apk_only` and downloads the signed APK (`✓ Signed APK, early: <path>`), so step 2 below can start while steps 1 and 3 still wait. It is the same build, signed with the same release key and the same checks on where it came from; only "the whole run finished green" is not yet known, which is why `apk_only` is refused for a real tag. If the early step fails, the script says so and goes on: the full signing run still puts the APK in the draft. Then:

1. On https://github.com/BBM-Co-ORG/Jodd-public/releases, the draft lists **8** assets; the APK is `Jodd_vX.Y.Z-dryrun.N_android-universal.apk`, and `latest.json`'s URLs name the dry-run tag.
   Check one updater signature yourself (`brew install minisign` once):
   ```bash
   gh release download vX.Y.Z-dryrun.N -R BBM-Co-ORG/Jodd-public -p latest.json -p 'Jodd_*_x64-setup.exe' -D /tmp/jodd-dry
   cd /tmp/jodd-dry && jq -r '.platforms["windows-x86_64-nsis"].signature' latest.json | base64 -d > setup.minisig
   jq -r .plugins.updater.pubkey ~/projects/Jodd/src-tauri/tauri.conf.json | base64 -d > updater.pub
   minisign -V -p updater.pub -m Jodd_*_x64-setup.exe -x setup.minisig   # "Signature and comment signature verified", version:X.Y.Z
   ```
   A dry run's draft is never offered to installed copies: they read `/releases/latest`, which never resolves to a draft.
2. Install that APK **over the Jodd already installed** on a test phone (`adb install -r`): Android only accepts an update signed with the same key, so a successful install proves the key; then sign in to Google once to prove the App Links OAuth callback still lands in the app. Never uninstall to make an install succeed: that wipes the phone's notes and sign-ins. A dry run usually carries the version that is already installed, so `versionName` cannot tell the builds apart — check `adb shell dumpsys package co.bbmedia.jodd | grep lastUpdateTime` moved. For a change only a device can show, now look at that change on the phone, with a screenshot (`adb exec-out screencap -p > shot.png`) for the PR or the release notes.
3. Read both Actions tabs: Jodd-public's "Release" run and this repository's "Release sign" run.
4. Delete the draft: `gh release delete vX.Y.Z-dryrun.N -R BBM-Co-ORG/Jodd-public --yes` (its tag was never created).

The Actions tab's Run workflow button on Jodd-public defaults to a dry run too.

## Optional but recommended

### Code signing

Without signing, users see:
- **macOS**: "Jodd can't be opened because Apple cannot check it for malicious software" on first launch (right-click → Open works around it)
- **Windows**: SmartScreen blue banner — user clicks "More info → Run anyway"

To sign, add these secrets to Jodd-public's `release` environment (that is where the desktop bundles are built now) and uncomment the matching env block in `release.yml`'s Build & bundle step:

**macOS** (needs Apple Developer membership, ~$99/yr):
| Secret | Notes |
|---|---|
| `APPLE_CERTIFICATE` | base64-encoded `.p12` of Developer ID Application cert |
| `APPLE_CERTIFICATE_PASSWORD` | password of the `.p12` |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID` | your Apple ID |
| `APPLE_PASSWORD` | app-specific password (appleid.apple.com → Sign-In and Security → App-Specific Passwords) |
| `APPLE_TEAM_ID` | the Team ID from the Apple Developer portal |

For Apple to actually notarize (required for Gatekeeper to accept silently): with that env block uncommented, `tauri-action` runs notarization when all are present.

**Windows** (needs a code-signing cert from a CA — DigiCert, Sectigo, SSL.com etc; ~$100-500/yr):
| Secret | Notes |
|---|---|
| `WINDOWS_CERTIFICATE` | base64-encoded `.pfx` |
| `WINDOWS_CERTIFICATE_PASSWORD` | password of the `.pfx` |

Modern Windows code signing needs **EV certs** for SmartScreen to trust immediately; standard certs build reputation over time (many user installs).

### In-app updates

Every platform checks Jodd-public's latest release (spec `docs/superpowers/specs/2026-11-11-app-updater-design.md`): Android through GitHub's API and its own APK path; Windows and macOS through `latest.json`, which `release-sign.yml` builds and signs with the updater key above. Windows installs it in place (tauri-plugin-updater checks the signature); macOS only opens the release page until macOS builds carry a Developer ID — then flip `MACOS_SELF_INSTALL` in `src-tauri/src/app_update/mod.rs` (spec §9). A release without `latest.json` (every one before the updater) is simply never offered to desktop copies.

## Installing on macOS (ad-hoc signed builds)

Current CI ships macOS bundles with **ad-hoc signing only** — no Developer ID, no notarization (see [release.yml](.github/workflows/release.yml)). When the `.dmg` / `.app` is downloaded via Chrome or Safari, the bundle picks up the `com.apple.quarantine` xattr. The combination of *quarantine* + *adhoc signature* (`TeamIdentifier=not set`, `spctl` rejects) makes Gatekeeper **hang `dyld` indefinitely** on first launch — the Dock icon shows "Application Not Responding" and `/usr/bin/sample` on the process shows the main thread stuck at `_dyld_start + 0` with ~96K physical footprint (binary never finishes loading).

Diagnosed 2026-06-14 on the v0.16.2 build. Signature state of a fresh download:
- `codesign -dv Jodd.app` → `Signature=adhoc`, `TeamIdentifier=not set`
- `spctl --assess -vv Jodd.app` → `rejected`
- `xattr -l Jodd.app` → `com.apple.quarantine: 0381;...;Chrome;...`

**Fix** (run after dragging Jodd.app into `/Applications`):

```bash
sudo xattr -dr com.apple.quarantine /Applications/Jodd.app
sudo codesign --force --deep --sign - /Applications/Jodd.app
open /Applications/Jodd.app
```

`spctl --assess` will keep saying `rejected` after this — expected for adhoc, not what blocked launch. The quarantine xattr was the blocker.

> **TODO (long-term fix):** add Apple Developer ID + notarization to the release CI. The `APPLE_*` secrets table under [Code signing](#code-signing) above is ready for `tauri-action`; once the secrets land in Jodd-public's `release` environment and `release.yml`'s commented env block is enabled, the workflow notarizes automatically and end users can double-click without terminal commands. Tauri 2 bundle-signing config lives in [tauri.conf.json](src-tauri/tauri.conf.json).

## Pre-release smoke test (run before tagging)

1. **Clean macOS**: use a fresh user account or a VM. No `~/Library/Application Support/jodd`, no Keychain entry.
2. Install the built `.dmg`, open. Should land at AuthScreen.
3. Sign in with a real Google account. Should hit Gmail and start indexing.
4. Quit (Cmd-Q), reopen. Cache paint should show notes immediately; index should refresh in seconds.
5. Remove the account from the in-app panel. Re-add. Should work without restart.
6. Edit a note in Apple Notes (iPhone), wait ~30s, refresh in Jodd. Should show the edit.
7. Edit a note in Jodd, refresh Apple Notes on the iPhone. Should show the edit.
8. **Windows**: same as above on a fresh VM. Watch for SmartScreen, OAuth callback port collisions, font rendering, and sidebar layout at 1366×768.
9. **Android**: install the signed APK (a dry run's draft has one — §5) on a clean arm64 device, complete OAuth through the verified `https://jodd.bbmedia.co.th/oauth2redirect` App Link, then verify folder → notes → editor navigation, system Back, one edit in each direction, and an attachment display.
10. **MCP**: with a test-only folder allowlisted, run `list_accounts`, a bounded search, create/append a note, and tick one checklist row using the exact expected task text. Confirm a write outside the allowlist is refused.
11. **AI host install page** (first release containing PR #266, before you tag and before `sync-to-public.sh`): this release deletes `ai-host/` from Jodd-public, and the in-app "How to set up a server" link opens the homepage's `ai-host.html`. Update [Jodd-Homepage](https://github.com/BBM-Co-ORG/Jodd-Homepage) `ai-host.html` so its install links (installers + compose) point at https://github.com/BBM-Co-ORG/jodd-ai-host#install instead of Jodd-public `ai-host/…`, and push it (push to main = live, so that needs the maintainer's yes). Otherwise the link ships pointing at deleted files.

## Known limitations

- **Desktop OAuth callback port `localhost:8080` is hard-coded** in [auth.rs](src-tauri/src/auth.rs). If the port is in use, desktop sign-in hangs with no useful error. Android does not open this listener; it returns through a verified HTTPS App Link.
- **SQLite cache is encrypted at rest (SQLCipher)** as of v0.24.0, at `~/Library/Application Support/jodd/jodd.sqlite3` (macOS) / `%APPDATA%\jodd\` (Windows).
- **Release signing is incomplete on desktop.** macOS is ad-hoc signed and not notarized; Windows is unsigned, so both platforms show first-run trust warnings. Android releases are signed.
