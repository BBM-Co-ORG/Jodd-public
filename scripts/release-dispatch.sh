#!/usr/bin/env bash
#
# release-dispatch.sh — build a release on Jodd-public, then sign it (and, for
# a real release, publish it) from the private repository.
#
# Run it from the private repository, AFTER:
#   1. the release commit is on main and its tag vX.Y.Z is pushed, and
#   2. public-mirror-prep/scripts/sync-to-public.sh vX.Y.Z has pushed that
#      tag's snapshot to Jodd-public's main (interactive — it force-pushes).
#
# Usage:
#   scripts/release-dispatch.sh v0.39.0 --dry-run   # draft v0.39.0-dryrun.N, signed, NOT published
#                                                   # (+ the signed APK early, see below)
#   scripts/release-dispatch.sh v0.39.0             # real release: builds, signs, PUBLISHES
#
# Running it without --dry-run is the publication approval, as pushing the tag
# was before 2026-10-26; the gates in release.yml and release-sign.yml still
# stop anything that fails them. The waiting happens here, with `gh run watch`
# on your machine, so no runner is billed for it.
#
# A dry run also signs the APK EARLY: as soon as the build's build-android job
# and its Android encryption proof have passed, release-sign.yml runs with
# apk_only and the signed APK lands in $JODD_EARLY_APK_DIR (default
# ${TMPDIR:-/tmp}/jodd-early-apk/<draft tag>), ~15 minutes before the desktop
# builds finish — enough to start the phone check (RELEASE.md §5). If that
# step fails, the script says so and carries on; the full signing run still
# puts the APK in the draft.
#
# Needs: gh, authenticated as someone who can dispatch workflows on both
# repositories. Dispatches nothing until every local check has passed.
set -euo pipefail

PUB="${PUB:-BBM-Co-ORG/Jodd-public}"
PRIV="${PRIV:-BBM-Co-ORG/Jodd}"

die() { echo "ERROR: $*" >&2; exit 1; }
usage() { echo "usage: $0 vX.Y.Z [--dry-run]" >&2; exit 2; }

TAG="${1:-}"
[[ "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || usage
case "${2:-}" in
  "") DRY=false ;;
  --dry-run) DRY=true ;;
  *) usage ;;
esac
[[ $# -le 2 ]] || usage

# --- 1. What is on Jodd-public's main, and is it the release asked for? -----
SNAP_SHA="$(gh api "repos/$PUB/commits/main" --jq .sha)"
UPSTREAM="$(gh api "repos/$PUB/commits/$SNAP_SHA" --jq .commit.message \
  | grep -oE 'commit [0-9a-f]{40}' | head -1 | cut -d' ' -f2 || true)"
[[ -n "$UPSTREAM" ]] || die "$PUB main ($SNAP_SHA) is not a sync-to-public.sh snapshot."
echo "→ $PUB main $SNAP_SHA is a snapshot of $UPSTREAM"

if [[ "$DRY" == false ]]; then
  TAG_SHA="$(gh api "repos/$PRIV/commits/$TAG" --jq .sha 2>/dev/null || true)"
  [[ -n "$TAG_SHA" ]] || die "$TAG is not on $PRIV. Push it first: git push origin $TAG"
  [[ "$TAG_SHA" == "$UPSTREAM" ]] \
    || die "$TAG is $TAG_SHA, but $PUB main is a snapshot of $UPSTREAM. Run: public-mirror-prep/scripts/sync-to-public.sh $TAG"
else
  echo "  (dry run: the private tag is not checked; the build is of that snapshot)"
fi

# Runs that existed before we dispatch, so the new one can be told apart
# without trusting clocks.
existing_ids() { gh run list -R "$1" -w "$2" -e workflow_dispatch -L 50 --json databaseId --jq '[.[].databaseId]'; }

# find_new_run <repo> <workflow> <ids-before> <title-prefix>
find_new_run() {
  local repo="$1" wf="$2" before="$3" prefix="$4" id=""
  for _ in $(seq 1 30); do
    id="$(gh run list -R "$repo" -w "$wf" -e workflow_dispatch -L 20 \
      --json databaseId,displayTitle \
      --jq "[.[] | select((.databaseId as \$i | $before | index(\$i)) == null) | select(.displayTitle | startswith(\"$prefix\"))] | first | .databaseId // empty")"
    [[ -n "$id" ]] && { echo "$id"; return 0; }
    sleep 4
  done
  return 1
}

# watch_run <repo> <run-id> <interval>
# `gh run watch --exit-status` also exits non-zero when ONE request to GitHub
# times out, which read as "the build failed" while the build ran on
# (v0.41.0, 2026-10-29). Ask the run itself before believing it: 0 = success,
# 1 = the run ended any other way. A run we cannot reach is waited on, not failed.
watch_run() {
  local repo="$1" run="$2" interval="$3" state=""
  while :; do
    gh run watch "$run" -R "$repo" --exit-status --interval "$interval" && return 0
    state="$(gh run view "$run" -R "$repo" --json status,conclusion \
      --jq '"\(.status) \(.conclusion)"' 2>/dev/null || true)"
    case "$state" in
      "completed success") return 0 ;;
      completed*) return 1 ;;
    esac
    echo "  (lost track of run $run — ${state:-GitHub unreachable}; watching again in 30 s)" >&2
    sleep 30
  done
}

# wait_for_android <repo> <run-id>
# 0 once the run's build-android job and its Android SQLCipher proof have both
# succeeded; 1 as soon as either (or the run) ends any other way.
wait_for_android() {
  local repo="$1" run="$2" state=""
  while :; do
    state="$(gh api "repos/$repo/actions/runs/$run/jobs?filter=latest&per_page=100" --jq '
      def job(p): [.jobs[] | select(.name | p)] | first;
      [job(. == "build-android"), job(endswith("Android SQLCipher round-trip proof"))]
      | map(if . == null then "missing" elif .status != "completed" then "running" else .conclusion end)
      | join(" ")' 2>/dev/null || true)"
    case "$state" in
      "success success") return 0 ;;
      *failure*|*cancelled*|*timed_out*|*skipped*|*action_required*) return 1 ;;
    esac
    # A run that ended before both jobs appeared is not coming back.
    [[ "$(gh run view "$run" -R "$repo" --json status --jq .status 2>/dev/null || true)" == completed && "$state" == *missing* ]] && return 1
    sleep 30
  done
}

# early_apk <public-run-id> <draft-tag>
# Dry runs only. Never fatal: the full signing run is the one that counts.
early_apk() {
  local run="$1" tag="$2" before sign_run dir
  echo "→ Waiting for build-android and the encryption proof (the desktop builds go on)"
  if ! wait_for_android "$PUB" "$run"; then
    echo "  (the Android build or its proof did not pass; no early APK)" >&2
    return 0
  fi
  before="$(existing_ids "$PRIV" release-sign.yml)"
  echo "→ Dispatching release-sign.yml on $PRIV main (tag $tag, apk_only)"
  gh workflow run release-sign.yml -R "$PRIV" --ref main \
    -f tag="$tag" -f public_run_id="$run" -f publish=false -f apk_only=true
  sign_run="$(find_new_run "$PRIV" release-sign.yml "$before" "Sign + APK only $tag")" \
    || { echo "  (no APK-only signing run appeared; no early APK)" >&2; return 0; }
  echo "  https://github.com/$PRIV/actions/runs/$sign_run"
  if ! watch_run "$PRIV" "$sign_run" 15; then
    echo "  (APK-only signing failed: https://github.com/$PRIV/actions/runs/$sign_run)" >&2
    return 0
  fi
  dir="${JODD_EARLY_APK_DIR:-${TMPDIR:-/tmp}/jodd-early-apk/$tag}"
  mkdir -p "$dir"
  if gh run download "$sign_run" -R "$PRIV" --name android-apk-signed --dir "$dir"; then
    echo "✓ Signed APK, early: $(ls "$dir"/*.apk)"
    echo "  Install it over the released app (never uninstall): adb install -r \"$(ls "$dir"/*.apk)\""
  else
    echo "  (signed, but the download failed — the artifact is on https://github.com/$PRIV/actions/runs/$sign_run)" >&2
  fi
}

# --- 2. Build on Jodd-public --------------------------------------------------
BEFORE="$(existing_ids "$PUB" release.yml)"
echo "→ Dispatching release.yml on $PUB main (tag $TAG, dry_run $DRY)"
gh workflow run release.yml -R "$PUB" --ref main \
  -f tag="$TAG" -f upstream_sha="$UPSTREAM" -f dry_run="$DRY"
RUN="$(find_new_run "$PUB" release.yml "$BEFORE" "Release $TAG")" \
  || die "dispatched, but no new run appeared on $PUB within 2 minutes — check its Actions tab."
echo "  https://github.com/$PUB/actions/runs/$RUN"
if [[ "$DRY" == true ]]; then
  early_apk "$RUN" "$TAG-dryrun.$(gh run view "$RUN" -R "$PUB" --json number --jq .number)"
  echo "→ Waiting for the rest of the build"
fi
watch_run "$PUB" "$RUN" 30 \
  || die "the build failed: https://github.com/$PUB/actions/runs/$RUN — nothing was published."
echo "✓ Built and staged"

if [[ "$DRY" == true ]]; then
  NUMBER="$(gh run view "$RUN" -R "$PUB" --json number --jq .number)"
  RELEASE_TAG="$TAG-dryrun.$NUMBER"
  PUBLISH=false
else
  RELEASE_TAG="$TAG"
  PUBLISH=true
fi

# --- 3. Sign (and publish) from the private repository ------------------------
BEFORE="$(existing_ids "$PRIV" release-sign.yml)"
echo "→ Dispatching release-sign.yml on $PRIV main (tag $RELEASE_TAG, publish $PUBLISH)"
gh workflow run release-sign.yml -R "$PRIV" --ref main \
  -f tag="$RELEASE_TAG" -f public_run_id="$RUN" -f publish="$PUBLISH"
# release-sign.yml's run-name.
if [[ "$PUBLISH" == true ]]; then
  SIGN_TITLE="Sign + publish $RELEASE_TAG"
else
  SIGN_TITLE="Sign + stage $RELEASE_TAG"
fi
SIGN_RUN="$(find_new_run "$PRIV" release-sign.yml "$BEFORE" "$SIGN_TITLE")" \
  || die "dispatched, but no new run appeared on $PRIV within 2 minutes — check its Actions tab."
echo "  https://github.com/$PRIV/actions/runs/$SIGN_RUN"
watch_run "$PRIV" "$SIGN_RUN" 15 \
  || die "signing failed: https://github.com/$PRIV/actions/runs/$SIGN_RUN — read its summary before re-running."

if [[ "$PUBLISH" == true ]]; then
  echo "✓ Published: https://github.com/$PUB/releases/tag/$RELEASE_TAG"
  echo "  Check both Actions tabs, and that the release lists 8 assets (latest.json included)."
else
  echo "✓ Signed into draft $RELEASE_TAG (not published): https://github.com/$PUB/releases"
  echo "  Delete it when done: gh release delete $RELEASE_TAG -R $PUB --yes"
fi
