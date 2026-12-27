//! FLUX-088 slice gate: `crates/flux-cli/src/build.rs` is split into
//! single-responsibility modules (driver + codegen emission + toolchain gate).
//!
//! Plan (docs/issues/FLUX-088-split-oversized-files.md, Solution): "split each
//! file into single-responsibility modules (no `mod.rs` — AGENTS.md §2.1)"
//! with AGENTS.md §1.2 "No files longer than 300 lines." as the cap the
//! FLUX-087 gate enforces. The allowlist header pins the flip side: "Do NOT
//! add new paths here to silence the gate — fix the file instead."
//!
//! This gate pins the slice's acceptance criterion end to end:
//! 1. the split driver file is back under the 300-line cap;
//! 2. it is not (and does not become) an active `ci-size-gate.allowlist`
//!    escape hatch — the fix is the split, not the allowlist;
//! 3. behavior is unchanged through the real seam — the actual `flux` binary
//!    parsing `build --platform android --root <fixture>` from argv and
//!    emitting the generated sources (the emit-only path a Linux runner
//!    without gradle/xcodebuild takes; the toolchain spawn legs are covered
//!    by the in-crate stub-spawn tests).

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn build_source_path() -> PathBuf {
    repo_root()
        .join("crates")
        .join("flux-cli")
        .join("src")
        .join("build.rs")
}

fn allowlist_path() -> PathBuf {
    repo_root().join("scripts").join("ci-size-gate.allowlist")
}

/// The split's production submodules. They live under a `build/` directory,
/// which the FLUX-087 gate's scan excludes as a build-output path (`(^|/)build/`)
/// and which the Gradle/Xcode `.gitignore` pattern had to be negated for — so
/// this gate is the only cap enforcement they get. Every one must sit under
/// the same 300-line cap as its driver.
const BUILD_SUBMODULES: &[(&str, usize)] = &[("codegen.rs", 300), ("toolchain.rs", 300)];

/// FLUX-088 / AGENTS.md §1.2: after the split, `build.rs` is the driver
/// module and must sit under the same 300-line cap the FLUX-087 gate
/// enforces on every other non-allowlisted file.
#[test]
fn build_module_is_under_the_300_line_cap() {
    let text =
        std::fs::read_to_string(build_source_path()).expect("src/build.rs must exist in flux-cli");
    let lines = text.lines().count();
    assert!(
        lines <= 300,
        "FLUX-088 gate: src/build.rs still has {lines} lines (cap 300) — \
         split it into build/ single-responsibility modules"
    );
    for (name, cap) in BUILD_SUBMODULES {
        let path = build_source_path()
            .parent()
            .expect("src/build.rs has a parent")
            .join("build")
            .join(name);
        let text = std::fs::read_to_string(&path).expect("split submodule must exist");
        let lines = text.lines().count();
        assert!(
            lines <= *cap,
            "FLUX-088 gate: src/build/{name} still has {lines} lines (cap {cap}) — \
             it sits under the gate's build/ scan exclusion, so only this test \
             enforces the cap"
        );
    }
}

/// FLUX-088: "Adding an entry requires justification in the PR." Once this
/// slice lands, `build.rs` must not be (or become) an active allowlist
/// escape hatch — the gate fails if anyone ever silences it via the allowlist.
#[test]
fn build_is_not_allowlisted() {
    let text = std::fs::read_to_string(allowlist_path()).expect("allowlist must exist");
    let active = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .any(|line| line == "crates/flux-cli/src/build.rs");
    assert!(
        !active,
        "FLUX-088 gate: crates/flux-cli/src/build.rs is exempt in \
         scripts/ci-size-gate.allowlist — fix the file (split it) instead of \
         allowlisting it"
    );
}

/// Writes an executable shell stub and returns its path (mirrors the in-crate
/// helper; the handle is dropped so spawning never hits `ETXTBSY`).
fn create_stub(dir: &std::path::Path, name: &str, body: &str) {
    let stub = dir.join(name);
    {
        let mut f = std::fs::File::create(&stub).expect("create stub script");
        std::io::Write::write_all(&mut f, body.as_bytes()).expect("write stub script");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&stub)
            .expect("stat stub script")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&stub, perms).expect("chmod stub script");
    }
}

/// The real seam: the `flux` binary itself parses
/// `build --platform android --root <fixture>` from argv and runs the release
/// codegen. With a passing `gradlew` stub on PATH and a real app module dir,
/// the build must succeed end to end and write the entry file plus the
/// non-entry file under `platforms/android/Generated/`.
#[test]
fn build_subcommand_runs_end_to_end_through_the_binary() {
    let tmp = std::env::temp_dir().join(format!("flux-cli-build-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("fixture root");

    std::fs::write(
        tmp.join("main.flux"),
        "compo App\n  state count: Int = 0\n\n  Column {\n    Text(text: \"count: ${count}\")\n    Button(text: \"Increment\", onPress: fn() { count = count + 1 })\n  }\n",
    )
    .expect("fixture source");
    std::fs::write(
        tmp.join("counter.flux"),
        "compo Counter\n  state value: Int = 0\n\n  Text(text: \"counter: ${value}\")\n",
    )
    .expect("second fixture source");

    // A real app module dir + a passing gradlew stub on PATH: the resolver
    // fires, the stubbed native gate passes, `flux build` exits 0.
    std::fs::create_dir_all(tmp.join("runtimes").join("android").join("app"))
        .expect("app module dir");
    create_stub(&tmp, "gradlew", "#!/bin/sh\ncat > /dev/null\nexit 0\n");

    let path_var = std::env::var("PATH").unwrap_or_default();
    let output = Command::new(env!("CARGO_BIN_EXE_flux"))
        .args(["build", "android", "--root", &tmp.to_string_lossy()])
        .env("PATH", format!("{}:{}", tmp.to_string_lossy(), path_var))
        .current_dir(&tmp)
        .output()
        .expect("spawn the real flux binary");
    assert!(
        output.status.success(),
        "flux build must succeed through the real binary (stubbed gradle): {:?}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let gen_dir = tmp.join("platforms").join("android").join("Generated");
    let main_kt = gen_dir.join("MainActivity.kt");
    let counter_kt = gen_dir.join("counter.kt");
    assert!(main_kt.exists(), "entry file MainActivity.kt must exist");
    assert!(counter_kt.exists(), "non-entry file counter.kt must exist");
    let main_src = std::fs::read_to_string(&main_kt).expect("read MainActivity.kt");
    assert!(
        main_src.contains("class MainActivity"),
        "entry file must carry the MainActivity wrapper"
    );
    assert!(
        main_src.contains("App()"),
        "entry file must reference the root component"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
