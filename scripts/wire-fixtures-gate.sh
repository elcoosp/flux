#!/usr/bin/env bash
# T-505: three-decoder wire-fixture version gate (FLUX-083).
#
# Decodes every `fixtures/wire/*.bin` through all THREE host decoders
# (Rust flux-ir-serde, Kotlin FrameDeserializer, Swift FrameDeserializer)
# and exits non-zero if any decoder disagrees.
#
# Each decoder has its own fixture-loading test (see README.md). This script
# runs them and checks they all exit 0. When a native toolchain is missing,
# the corresponding decoder is reported as SKIPPED (not a failure) so CI on
# a minimal runner still catches drift in the decoders it *can* run.
#
# `--require-all` (the release-gate mode) flips that contract: every decoder
# leg MUST run, and a skipped leg fails the gate — this is what makes the
# T-507 exit criterion ("the three-decoder gate runs without skips") machine-
# enforced. The release-gate.yml `wire-fixture-gate` job runs the script with
# all three toolchains present and this flag; any environment drift that hides
# one of them reds the gate instead of reporting a green partial pass.
#
# Toolchain probes are overridable via FLUX_GATE_CARGO / FLUX_GATE_GRADLE /
# FLUX_GATE_XCODEBUILD (explicit binary paths for hermetic environments and
# the fail-closed self-test in crates/flux-ir-serde/tests/wire_fixtures_gate.rs;
# an override that is not executable disables that leg outright).
set -euo pipefail

REQUIRE_ALL=0
for arg in "$@"; do
    case "$arg" in
        --require-all) REQUIRE_ALL=1 ;;
        *)
            echo "usage: wire-fixtures-gate.sh [--require-all]" >&2
            echo "unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

REPO="$(cd "$(dirname "$0")/.." && pwd)"
FIXTURES="$REPO/fixtures/wire"
EXIT=0
RUST_OK=0
KOTLIN_OK=0
SWIFT_OK=0

# resolve_tool <command-name> <override-var> — print the tool path, or nothing.
# An explicit override wins; an override pointing at a non-executable path
# yields nothing (the leg skips), which the self-test pins to a /nonexistent
# path to exercise the fail-closed decision deterministically.
resolve_tool() {
    local name="$1" var="$2" val
    val="${!var:-}"
    if [ -n "$val" ]; then
        if [ -x "$val" ]; then
            printf '%s\n' "$val"
        fi
        return
    fi
    command -v "$name" 2>/dev/null || true
}

# ---------------------------------------------------------------------------
# 0. Fixture presence — the three decoder files must exist (T-505 source).
# ---------------------------------------------------------------------------
for f in init_v2.bin delta_v2.bin init_v3.bin delta_v3.bin unsupported-version.bin; do
    if [ ! -f "$FIXTURES/$f" ]; then
        echo "FAIL: fixtures/wire/$f missing" >&2
        EXIT=1
    fi
done
if [ "$EXIT" -ne 0 ]; then
    echo "wire-fixtures-gate: FAIL (missing fixtures)"
    exit "$EXIT"
fi
echo "[ok] all three fixture binaries present"

# ---------------------------------------------------------------------------
# 1. Rust decoder  —  crates/flux-ir-serde  (fixtures_golden.rs)
# ---------------------------------------------------------------------------
CARGO_BIN="$(resolve_tool cargo FLUX_GATE_CARGO)"
if [ -n "$CARGO_BIN" ]; then
    echo "--- Rust (flux-ir-serde) ---"
    if "$CARGO_BIN" test -p flux-ir-serde --test fixtures_golden 2>&1 | tail -5; then
        echo "[ok] Rust fixture test"
        RUST_OK=1
    else
        echo "FAIL: Rust fixture test" >&2
        EXIT=1
    fi
else
    echo "SKIP: cargo not installed (Rust decoder not run)"
fi

# ---------------------------------------------------------------------------
# 2. Kotlin decoder  —  runtimes/android/host  (FrameDeserializerTest)
# ---------------------------------------------------------------------------
GRADLEW_BIN="${FLUX_GATE_GRADLE:-$REPO/gradlew}"
if [ -x "$GRADLEW_BIN" ]; then
    echo "--- Kotlin (runtimes/android/host FrameDeserializerTest) ---"
    if (cd "$REPO" && FLUX_WIRE_FIXTURES="$FIXTURES" "$GRADLEW_BIN" :runtimes:android:host:test \
        --tests "dev.flux.host.wire.FrameDeserializerTest" \
        --console=plain 2>&1 | tail -5); then
        echo "[ok] Kotlin host fixture test"
        KOTLIN_OK=1
    else
        echo "FAIL: Kotlin host fixture test" >&2
        EXIT=1
    fi
else
    echo "SKIP: gradlew missing (Kotlin decoder not run)"
fi

# ---------------------------------------------------------------------------
# 3. Swift decoder  —  runtimes/ios/FluxHost  (WireDecodeTests)
# ---------------------------------------------------------------------------
XCODEBUILD_BIN="$(resolve_tool xcodebuild FLUX_GATE_XCODEBUILD)"
if [ -n "$XCODEBUILD_BIN" ]; then
    echo "--- Swift (FluxApp WireFixtureDecodeTests) ---"
    # Audit fix: the destination was a hardcoded simulator UDID pinned to one
    # author's machine. On any other developer's Mac the gate reported FAIL
    # instead of SKIP. Discover a booted simulator at runtime; if none is
    # booted, skip the Swift leg (matching the `xcodebuild not installed`
    # policy above).
    BOOTED_SIM="$(xcrun simctl list devices booted 2>/dev/null | grep -oE '[0-9A-Fa-f-]{36}' | head -1 || true)"
    if [ -z "$BOOTED_SIM" ]; then
        echo "SKIP: no booted iOS simulator; Swift decoder not run"
    elif (cd "$REPO/runtimes/ios" && "$XCODEBUILD_BIN" test \
        -project FluxApp.xcodeproj \
        -scheme FluxApp \
        -destination "platform=iOS Simulator,id=$BOOTED_SIM" \
        -only-testing:FluxAppTests/WireFixtureDecodeTests \
        2>&1 | tail -5); then
        echo "[ok] Swift fixture test"
        SWIFT_OK=1
    else
        echo "FAIL: Swift fixture test" >&2
        EXIT=1
    fi
else
    echo "SKIP: xcodebuild not installed (Swift decoder not run)"
fi

# ---------------------------------------------------------------------------
# Summary
# ---------------------------------------------------------------------------
echo "--- summary ---"
echo "Rust:    $([ $RUST_OK -eq 1 ] && echo PASS || echo 'NOT RUN')"
echo "Kotlin:  $([ $KOTLIN_OK -eq 1 ] && echo PASS || echo 'NOT RUN')"
echo "Swift:   $([ $SWIFT_OK -eq 1 ] && echo PASS || echo 'NOT RUN')"

if [ "$EXIT" -ne 0 ]; then
    echo "wire-fixtures-gate: FAIL"
    exit "$EXIT"
fi

if [ "$REQUIRE_ALL" -eq 1 ]; then
    # Fail-closed mode (T-507): every decoder leg must have run. A skip here
    # means the environment drifted from the three-toolchain contract the
    # release-gate `wire-fixture-gate` job promises — fail instead of
    # reporting a green partial pass.
    did_not_run=""
    [ "$RUST_OK" -eq 1 ] || did_not_run="$did_not_run Rust"
    [ "$KOTLIN_OK" -eq 1 ] || did_not_run="$did_not_run Kotlin"
    [ "$SWIFT_OK" -eq 1 ] || did_not_run="$did_not_run Swift"
    if [ -n "$did_not_run" ]; then
        echo "wire-fixtures-gate: FAIL (--require-all: decoder legs did not run:$did_not_run)" >&2
        exit 1
    fi
    echo "wire-fixtures-gate: PASS (all three decoders ran; zero skips)"
    exit 0
fi

ran=0
[ "$RUST_OK" -eq 1 ] && ran=1
[ "$KOTLIN_OK" -eq 1 ] && ran=1
[ "$SWIFT_OK" -eq 1 ] && ran=1
if [ "$ran" -eq 0 ]; then
    echo "SKIP: no native toolchain available"
    exit 0
fi
echo "wire-fixtures-gate: PASS (all available decoders agree)"
exit 0
