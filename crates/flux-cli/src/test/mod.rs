//! `flux test` — the headless `.flux` component-test runner (FLUX-034).
//!
//! The plan row (`docs/issues/FLUX-034-headless-flux-app-test-framework.md`,
//! roadmap §9 Phase 7) asks for "component-level tests that run against the
//! dev VM headlessly … user-facing". The test API lives in `flux-parity`
//! ([`flux_parity::render_component`] + [`flux_parity::ComponentUnderTest::tap`]);
//! this module is the user-facing shell over it:
//!
//! * a test is a `.test.flux` file (pure `.flux` — the component under test,
//!   real dream grammar) plus a companion `<stem>.test.json` spec declaring
//!   the synthetic taps and the expectations;
//! * a tap dispatches the REAL handler bytecode the lowering compiled (the
//!   same `ClosureIR` bytes the dev server ships on the wire) on the reference
//!   VM — no hand-written ISA anywhere;
//! * expectations read the real signal cells (seeded from the real
//!   `state_seed`) and the real dev shadow tree — never pixels.
//!
//! Test-file discovery: explicit paths, or `<root>/tests/*.test.flux` sorted
//! by path for determinism.
use anyhow::{Context, anyhow, bail};
use flux_parity::ComponentUnderTest;
use std::path::{Path, PathBuf};

mod expect;

use expect::{TestSpec, check_expectations};
/// The result of one component test.
#[derive(Debug, Clone)]
pub struct TestOutcome {
    /// The test name (the fixture stem, e.g. `counter`).
    pub name: String,
    /// Why the test failed, or `None` when it passed.
    pub failure: Option<String>,
}
/// Aggregate result of a `flux test` run.
#[derive(Debug, Clone, Default)]
pub struct TestSummary {
    /// Tests that passed.
    pub passed: usize,
    /// Tests that failed (each has a reason in [`TestOutcome::failure`]).
    pub failed: usize,
    /// Per-test outcomes in run order.
    pub results: Vec<TestOutcome>,
}
impl TestSummary {
    /// One-line human summary (`"2 passed, 1 failed"`).
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} passed, {} failed", self.passed, self.failed)
    }
}
/// Runs `flux test`: executes every requested (or discovered) component test
/// and returns the aggregate summary. All per-test problems (missing spec,
/// malformed spec, render failure, tap fault, expectation mismatch) are
/// reported as per-test failures — the run never stops at the first broken
/// test.
///
/// # Errors
///
/// Errors only when nothing can run at all: no test files (explicit or
/// discovered), or an unreadable explicit path.
pub fn run_tests(paths: &[PathBuf], root: &Path) -> anyhow::Result<TestSummary> {
    let files = resolve_test_files(paths, root)?;
    let mut summary = TestSummary::default();
    for file in files {
        let name = test_name(&file);
        let failure = run_one(&file).err().map(|e| format!("{e:#}"));
        if failure.is_some() {
            summary.failed += 1;
        } else {
            summary.passed += 1;
        }
        summary.results.push(TestOutcome { name, failure });
    }
    Ok(summary)
}

/// Runs one `.test.flux` + `.test.json` pair end-to-end: render through the
/// real pipeline, apply the spec's taps on the real VM, evaluate expectations.
fn run_one(file: &Path) -> anyhow::Result<()> {
    let spec_path = companion_spec(file)?;
    let spec_text = std::fs::read_to_string(&spec_path)
        .with_context(|| format!("read component-test spec {}", spec_path.display()))?;
    let spec: TestSpec = serde_json::from_str(&spec_text)
        .with_context(|| format!("parse component-test spec {}", spec_path.display()))?;

    let source = std::fs::read_to_string(file)
        .with_context(|| format!("read component test {}", file.display()))?;
    let mut comp: ComponentUnderTest =
        flux_parity::render_component(&source, file_id_for(&test_name(file)))
            .map_err(|e| anyhow!("{e}"))
            .with_context(|| format!("render {}", file.display()))?;

    for tap in &spec.taps {
        let times = tap.times.max(1);
        for _ in 0..times {
            comp.tap(&tap.node, &tap.verb)
                .map_err(|e| anyhow!("{e}"))
                .with_context(|| {
                    format!("tap {} on {} in {}", tap.verb, tap.node, file.display())
                })?;
        }
    }

    check_expectations(&comp, &spec)
}

/// Resolves the companion spec path: `<stem>.test.flux` ↔ `<stem>.test.json`.
fn companion_spec(file: &Path) -> anyhow::Result<PathBuf> {
    let text = file.to_string_lossy();
    if !text.ends_with(".test.flux") {
        bail!(
            "{} is not a `.test.flux` file — rename it or pass the `.test.json`'s sibling",
            file.display()
        );
    }
    let stem = file
        .file_stem()
        .context("component test path has no file stem")?
        .to_string_lossy();
    Ok(file.with_file_name(format!("{stem}.json")))
}

/// The test name: the file stem without the `.test` suffix (`counter`).
fn test_name(file: &Path) -> String {
    file.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
        .trim_end_matches(".test")
        .to_owned()
}

/// Resolves the test files to run: explicit paths, or
/// `<root>/tests/*.test.flux` sorted for determinism.
fn resolve_test_files(paths: &[PathBuf], root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if paths.is_empty() {
        let dir = root.join("tests");
        if !dir.is_dir() {
            bail!(
                "no .test.flux files under {} — create one (a `.flux` component plus a \
                 `<stem>.test.json` spec) or pass test files explicitly",
                dir.display()
            );
        }
        let mut discovered: Vec<PathBuf> = std::fs::read_dir(&dir)
            .with_context(|| format!("discover component tests under {}", dir.display()))?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|ext| ext == "flux")
                    && p.to_string_lossy().ends_with(".test.flux")
            })
            .collect();
        discovered.sort();
        if discovered.is_empty() {
            bail!(
                "no .test.flux files under {} — create one (a `.flux` component plus a \
                 `<stem>.test.json` spec) or pass test files explicitly",
                dir.display()
            );
        }
        return Ok(discovered);
    }
    for p in paths {
        if !p.is_file() {
            bail!("component test {} does not exist", p.display());
        }
    }
    Ok(paths.to_vec())
}

/// Stable per-fixture `file_id` (fnv1a32 of the test name) so diagnostics
/// name the same file across runs.
fn file_id_for(name: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in name.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// `flux test` command entry: runs the suite, prints per-test results, and
/// maps failures to a non-zero exit.
///
/// # Errors
///
/// Errors when the run itself cannot start (no tests, unreadable path) or when
/// any component test failed (the message carries every failure reason).
pub(crate) fn run_command(paths: &[PathBuf], root: &Path) -> anyhow::Result<()> {
    let summary = run_tests(paths, root)?;
    for outcome in &summary.results {
        match &outcome.failure {
            Some(reason) => println!("FAIL {}: {reason}", outcome.name),
            None => println!("PASS {}", outcome.name),
        }
    }
    println!("{}", summary.line());
    if summary.failed > 0 {
        let reasons: Vec<String> = summary
            .results
            .iter()
            .filter_map(|o| o.failure.as_ref().map(|f| format!("{}: {f}", o.name)))
            .collect();
        bail!(
            "flux test: {} of {} component test(s) failed — {}",
            summary.failed,
            summary.passed + summary.failed,
            reasons.join(" | ")
        );
    }
    Ok(())
}
