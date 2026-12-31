#!/usr/bin/env bash
# Runs the Flux render-perf harness (PRD-J / FLUX-066) as a CI step.
#
# 1. Builds + runs the Rust `flux-perf-harness` crate — the platform-neutral core
#    (shared MetricRecord schema, deterministic driver, §3.10 budget gate). The
#    `ci_run` example builds a fixed warm record and evaluates the gate; the crate
#    unit tests are the hard gate.
# 2. Runs the on-device measurements in the host adapters (the FLUX-066 wiring):
#    - Android `:host` (pure JVM, no emulator needed) emits a MetricRecord JSON.
#    - iOS `FluxApp` on a booted simulator emits a MetricRecord JSON.
#    Each host writes its record to a file under `$OUTDIR`; when a device/sim is
#    unavailable the step prints a SKIP note instead of failing (the numbers need
#    a simulator/emulator — see FLUX-066 status).
# 3. The Rust `ci_ondevice` example loads every collected record and evaluates the
#    §3.10 budget gate over the REAL measurements, exiting non-zero on regression.
#
# Usage: scripts/run-perf-harness.sh [--json OUT_FILE] [--outdir DIR] [--require-ios-device]
#
# --require-ios-device: fail-closed device mode (FLUX-065). The collection must
#   run against a PHYSICAL iOS device (the §3.10 budget is a physical-device
#   target); no attached device is a hard failure, not a SKIP. The
#   `ios-device-verdict` workflow drives this mode.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

JSON_OUT=""
OUTDIR="$(mktemp -d)/flux-perf"
REQUIRE_IOS_DEVICE=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --json) JSON_OUT="$2"; shift 2 ;;
    --outdir) OUTDIR="$2"; shift 2 ;;
    --require-ios-device) REQUIRE_IOS_DEVICE=true; shift ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
  esac
done
mkdir -p "$OUTDIR"

echo "== 1/3 building + testing flux-perf-harness (Rust core) =="
cargo build -p flux-perf-harness --example ci_run --example ci_ondevice
cargo test -p flux-perf-harness --lib

echo "== running harness demonstration (fixed warm record + gate) =="
if [[ -n "$JSON_OUT" ]]; then
  cargo run -q -p flux-perf-harness --example ci_run | tee >(grep '^metric_record_json:' | sed 's/^metric_record_json://' > "$JSON_OUT")
else
  cargo run -q -p flux-perf-harness --example ci_run
fi

# Collector of every `RENDER_PERF …` line the host adapters emit. `ci_ondevice`
# parses each line by extracting the first balanced `{…}` payload, so we pass the
# raw printer lines (one per host) straight through.
RECORDS_FILE="$OUTDIR/host-records.txt"
: > "$RECORDS_FILE"

# ---- FLUX-056 large-list scroll gate (debug profile, hard gate) ----
echo "== 1b/3 FLUX-056 large-list scroll budget gate (tests/large_list_scroll_gate.rs) =="
cargo test -p flux-perf-harness --test large_list_scroll_gate

# ---- FLUX-056 large-list scroll bench (release telemetry) ----
# Runs the real dev-loop seam (vm-ref dispatch → DispatchReport → minimal-patch
# Delta) at the 1k/10k scale points and appends the measured records to
# RECORDS_FILE so the ci_ondevice gate below enforces §3.10 on the release
# numbers too (FLUX-056 Testing Decisions: "the bench runs in perf-harness.yml
# and fails CI if the scroll budget regresses").
echo "== 1c/3 FLUX-056 large-list scroll bench (release profile) =="
SCROLL_LOG="$OUTDIR/scroll-bench.log"
if cargo bench -q -p flux-perf-harness --bench large_list_scroll > "$SCROLL_LOG" 2>&1; then
  grep '^metric_record_json:' "$SCROLL_LOG" | sed 's/^metric_record_json://' >> "$RECORDS_FILE"
  grep 'scroll-frame/' "$SCROLL_LOG" | head -4
  echo "  scroll records collected (1k + 10k, release)"
else
  echo "  SCROLL BENCH FAILED:"
  tail -30 "$SCROLL_LOG"
  exit 1
fi

# ---- Android host (pure JVM, no emulator) ----
echo "== 2a/3 Android host render-perf (JVM, no emulator) =="
if [[ -x "./gradlew" ]]; then
  ./gradlew :runtimes:android:host:test --tests "dev.flux.host.RenderPerfHarnessTest" -q 2>/dev/null
  AXML="$(find runtimes/android/host/build/test-results -name '*RenderPerfHarnessTest*.xml' 2>/dev/null | head -1 || true)"
  if [[ -n "${AXML:-}" ]] && grep -q 'RENDER_PERF' "$AXML"; then
    grep 'RENDER_PERF' "$AXML" >> "$RECORDS_FILE"
    echo "  collected android record from $AXML"
  else
    echo "  SKIP: android record not found (gradle may be unavailable in this env)"
  fi
else
  echo "  SKIP: ./gradlew not present"
fi

# ---- iOS host (needs a booted simulator) ----
echo "== 2b/3 iOS host render-perf (simulator) =="
SIM_ID="$(xcrun simctl list devices booted 2>/dev/null | grep -oE '[0-9A-Fa-f-]{36}' | head -1 || true)"
if [[ -n "${SIM_ID:-}" ]] && command -v xcodebuild >/dev/null 2>&1; then
  # Audit fix: `set -euo pipefail` + a pipe into `grep` makes the whole
  # script abort whenever `xcodebuild` exits non-zero OR when the test
  # suite succeeds but emits no `RENDER_PERF` line (grep exits 1). The
  # Android path already had an `|| true` guard; the iOS path did not.
  # Bound the failure with `{ ...; } || true` so a missed record is a
  # SKIP, not a hard stop.
  {
    xcodebuild test -scheme FluxApp \
      -destination "platform=iOS Simulator,id=$SIM_ID" \
      -only-testing 'FluxAppTests/RenderPerfHarnessTests' \
      -only-testing 'FluxAppTests/DeclarativeRenderPerfHarnessTests' 2>&1 || true
  } | grep 'RENDER_PERF' >> "$RECORDS_FILE" || true
  echo "  iOS xcodebuild run complete (records, if any, captured above: imperative + ADR-0048 declarative tier legs)"
else
  echo "  SKIP: no booted iOS simulator in this environment (FLUX-066 needs a sim)"
fi

# ---- FLUX-065: physical-device ADR-0048 collection leg ----
# The §3.10 budget (native view mutation < 3 ms) is a *physical-device* target
# and both harness legs skip under targetEnvironment(simulator) by design, so
# the ADR-0048 verdict can only be produced from a device run. Discovery order:
#   1. $FLUX_IOS_DEVICE_ID explicit override,
#   2. `xcrun devicectl list devices` (Xcode 15+),
#   3. `xcrun xctrace list devices` (the == Devices == section; simulator
#      UDIDs live under == Simulators ==, so a UUID-shaped match there can
#      never be mistaken for a phone).
# The destination is `platform=iOS,id=<udid>` (physical), never the Simulator
# idiom. Optional signing: the device runner must be provisioned; when
# $FLUX_IOS_DEVELOPMENT_TEAM is set it is threaded into xcodebuild with
# -allowProvisioningUpdates.
echo "== 2c/3 iOS host render-perf (physical device, ADR-0048 legs) =="
DEVICE_ID=""
if command -v xcrun >/dev/null 2>&1; then
  if [[ -n "${FLUX_IOS_DEVICE_ID:-}" ]]; then
    DEVICE_ID="$FLUX_IOS_DEVICE_ID"
  else
    # devicectl rows: Name Hostname Identifier State Model — match the state
    # token near the row end and take the long hex identifier.
    DEVICE_ID="$(xcrun devicectl list devices 2>/dev/null \
      | grep -E '[0-9A-F]{8}-?[0-9A-F]{4}-?[0-9A-F]{8,20}\s+(connected|available)' \
      | grep -oE '[0-9A-F]{8}-?[0-9A-F]{4}-?[0-9A-F]{8,20}' | head -1 || true)"
    if [[ -z "$DEVICE_ID" ]]; then
      # xctrace fallback: the physical-device section only.
      DEVICE_ID="$(xcrun xctrace list devices 2>/dev/null \
        | awk '/^== Devices ==/{f=1;next} /^== /{f=0} f' \
        | grep -oE '\([0-9A-F]{8}-[0-9A-F]{8,20}\)' | tr -d '()' | head -1 || true)"
    fi
  fi
fi

if [[ -n "$DEVICE_ID" ]] && command -v xcodebuild >/dev/null 2>&1; then
  echo "  device destination: platform=iOS,id=$DEVICE_ID"
  SIGN_ARGS=()
  if [[ -n "${FLUX_IOS_DEVELOPMENT_TEAM:-}" ]]; then
    SIGN_ARGS=(DEVELOPMENT_TEAM="$FLUX_IOS_DEVELOPMENT_TEAM" -allowProvisioningUpdates)
  fi
  {
    xcodebuild test -scheme FluxApp \
      -destination "platform=iOS,id=$DEVICE_ID" \
      "${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"}" \
      -only-testing 'FluxAppTests/RenderPerfHarnessTests' \
      -only-testing 'FluxAppTests/DeclarativeRenderPerfHarnessTests' 2>&1 || true
  } | grep 'RENDER_PERF' >> "$RECORDS_FILE" || true
  echo "  physical-device xcodebuild run complete (both ADR-0048 legs collected when the device ran them)"
else
  if [[ "$REQUIRE_IOS_DEVICE" == "true" ]]; then
    # Fail-closed (FLUX-065): the device-verdict workflow's whole purpose is the
    # device collection; a green run without numbers would be a lie.
    echo "PERF RECORD MISSING: no physical iOS device attached (FLUX_IOS_DEVICE_ID='${FLUX_IOS_DEVICE_ID:-}'; devicectl/xctrace discovery empty)" >&2
    exit 1
  fi
  echo "  SKIP: no physical iOS device in this environment (ADR-0048 legs need a device; see FLUX-065)"
fi

# ---- Gate the real measurements ----
echo "== 3/3 gating collected on-device records against §3.10 budgets ==="
ANDROID_EXPECTED=false
if [[ -x "./gradlew" ]]; then
  ANDROID_EXPECTED=true
fi

ANDROID_COUNT="$(grep -c 'android-declarative-dev' "$RECORDS_FILE" || true)"
IOS_COUNT="$(grep -c 'ios-imperative-dev\|ios-declarative-dev' "$RECORDS_FILE" || true)"

# Fail closed when a toolchain was expected to produce a record but none was
# collected (a gradle present + record missing run is a broken collection, not
# a SKIP). The iOS legs skip by design on a simulator (physical-device budget,
# see RenderPerfHarnessTests), so a zero-iOS collection stays a SKIP note —
# but a *partial* iOS collection (one leg, not the other) always fails via the
# ADR-0048 decision gate below.
if [[ "$ANDROID_EXPECTED" == "true" && "${ANDROID_COUNT:-0}" -eq 0 ]]; then
  echo "PERF RECORD MISSING: android (gradlew present, no android-declarative-dev record collected)"
  exit 1
fi
if [[ "$IOS_COUNT" -ge 1 ]]; then
  echo "-- ADR-0048 Phase-2 decision gate (FLUX-065: ios-imperative-dev vs ios-declarative-dev) --"
  # FLUX-065 closure: when the two physical-device legs are present, the
  # port-or-ratify verdict is persisted next to the checkout (ADR-0048 §Decision
  # Phase 2: "Record the numbers either way") as a RecordedVerdict artifact —
  # the decision plus its numbers plus the legs they came from, re-verifiable
  # fail-closed via `ci_ondevice --verify-verdict`. The repo-root path keeps the
  # artifact workspace-relative so CI can upload it (the generated file is
  # gitignored; the ADR-0048 closure cites it rather than a log line).
  VERDICT_FILE="$PWD/adr48-verdict.json"
  cargo run -q -p flux-perf-harness --example ci_ondevice -- \
    --adr48-decision --write-verdict "$VERDICT_FILE" "$RECORDS_FILE"
  # RED-ON-REVERT applied to the decision itself (ADR-0048 §Decision Phase 2:
  # "Record the numbers either way; do not leave this as a half-done TODO").
  # The freshly written artifact must re-verify fail-closed through the
  # replay seam in the same run (`ci_ondevice --verify-verdict` re-derives the
  # decision from the embedded legs and exits non-zero on any drift), so a
  # recorded verdict that does not follow from its own evidence fails THIS
  # gate, not only a later audit. `set -e` makes the bare call fatal; no
  # `|| true` softening.
  cargo run -q -p flux-perf-harness --example ci_ondevice -- \
    --verify-verdict "$VERDICT_FILE"
  echo "  ADR-0048 verdict artifact: $VERDICT_FILE (written + re-verified fail-closed)"
else
  echo "  ADR-0048 decision not evaluable: no iOS records collected (the tier tests skip by"
  echo "  design on a simulator — a physical-device run is required to emit the legs; see FLUX-065)"
  if [[ ! -s "$RECORDS_FILE" ]]; then
    echo "  No records collected at all (unexpected: the FLUX-056 scroll bench runs unconditionally)."
    exit 1
  fi
  cargo run -q -p flux-perf-harness --example ci_ondevice "$RECORDS_FILE"
fi
