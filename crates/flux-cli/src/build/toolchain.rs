//! Native-toolchain resolution + release gate for `flux build` (FLUX-088
//! slice 26): find `xcodebuild` / `./gradlew` for the platform, spawn it as
//! the release gate when present, and fall back to a logged manual command
//! when absent.
//!
//! Reconstructed from the pre-split `build.rs` monolith (`2a2e803f~1`) after
//! the split's files were found missing from the repository (hidden from
//! `git add` by the `**/build/` ignore pattern).

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, bail};

use crate::Platform;

/// The resolved native-toolchain invocation for a platform: the argv to spawn
/// (`program` is `args[0]`) and the working directory the spawn runs in (so a
/// relative `-project`/`-workspace` or `gradlew` path resolves against the repo
/// root rather than the process CWD).
///
/// Injected so unit tests can drive `run` against a stubbed `xcodebuild` /
/// `gradlew` without shelling out to the real toolchain. When the resolution is
/// `None` the toolchain is considered absent and only the generated sources are
/// emitted (the CI-without-Xcode path).
pub(crate) type CommandResolver =
    dyn Fn(Platform, &Path) -> Option<(Vec<String>, std::path::PathBuf)>;

/// Invokes the native toolchain when present and gates on its result.
///
/// The native build is the release gate: a present toolchain that exits
/// non-zero means the generated app does not compile, so `flux build` must
/// fail (production-readiness contract). When the toolchain is absent we keep
/// the previous emit-only behavior and log which verification was SKIPPED, so
/// CI without Xcode/Gradle still produces sources instead of hard-failing.
///
/// # Errors
///
/// Returns an error when the spawn fails or the native build exits non-zero.
pub(crate) fn invoke_native_toolchain(
    platform: Platform,
    root: &Path,
    resolver: &CommandResolver,
) -> anyhow::Result<()> {
    let Some((args, cwd)) = resolver(platform, root) else {
        // Toolchain absent → emit-only, but record the skipped verification and
        // hand back the exact manual command so CI/local devs can finish the
        // gate themselves (AGENTS.md §0.4). This is the manual-command fallback.
        match platform {
            Platform::Ios => {
                let project = root.join("runtimes").join("ios").join("FluxApp.xcodeproj");
                println!(
                    "warning: xcodebuild not found — emitted generated sources only.\n  \
                     to finish the iOS release gate manually:\n    xcodebuild \
                     -project {} -scheme FluxApp -configuration Release \
                     -destination 'generic/platform=iOS' build",
                    project.display()
                );
            }
            Platform::Android => {
                let gradlew = root.join("gradlew");
                println!(
                    "warning: gradle not found — emitted generated sources only.\n  \
                     to finish the Android release gate manually:\n    {} \
                     :runtimes:android:app:assembleDebug",
                    gradlew.display()
                );
            }
        }
        return Ok(());
    };

    let Some((program, cmd_args)) = args.split_first() else {
        bail!(
            "internal error: resolved toolchain command for {platform:?} was empty",
            platform = platform
        );
    };
    tracing::info!(program = %program, cwd = %cwd.display(), "invoking native toolchain");

    let output = Command::new(program)
        .args(cmd_args)
        .current_dir(cwd)
        .output()
        .with_context(|| format!("spawning native toolchain `{program}`"))?;

    if output.status.success() {
        return Ok(());
    }

    // Surface a bounded, actionable tail of the build log (what/where/how).
    let log = String::from_utf8_lossy(&output.stderr);
    let tail: Vec<&str> = log.lines().rev().take(20).collect();
    let tail = tail.iter().rev().copied().collect::<Vec<_>>().join("\n");
    let code = output
        .status
        .code()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "signal".to_owned());
    let platform_name = match platform {
        Platform::Ios => "iOS",
        Platform::Android => "Android",
    };
    bail!(
        "native build failed (exit {code}) for {platform_name} — generated sources are at {}\n\
         build log (tail):\n{tail}",
        root.join("platforms")
            .join(platform.generated_dir_name())
            .join("Generated")
            .display()
    );
}

/// The on-disk, repo-root-relative path of the real consumer app that wraps the
/// generated sources for `platform`. `flux build` only invokes the native
/// toolchain when this project actually exists — the generated-sources dir
/// (`platforms/<platform>/Generated`, which `run` itself creates) is NOT a
/// buildable app, so probing it would make the release gate fire spuriously.
pub(crate) fn app_project_dir(platform: Platform, root: &Path) -> Option<std::path::PathBuf> {
    let dir = match platform {
        // The iOS consumer app is a standalone XcodeGen project at `runtimes/ios`
        // (project.yml + FluxApp.xcodeproj); it imports the generated Swift via
        // its own Sources glob. The `platforms/ios` dir is only generated output.
        Platform::Ios => root.join("runtimes").join("ios"),
        // Android shares the repo-root Gradle build; the app module lives under
        // `runtimes/android/app` and is addressed by the `:runtimes:android:app`
        // Gradle path. `platforms/android` is only generated output.
        Platform::Android => root.join("runtimes").join("android").join("app"),
    };
    dir.exists().then_some(dir)
}

/// The default resolver: finds `xcodebuild` / `./gradlew` on `PATH` or the repo
/// root and returns the concrete command to spawn.
///
/// The native build is only attempted when a real consumer-app project exists
/// for the platform (see [`app_project_dir`]); otherwise the resolver returns
/// `None` and `flux build` stays in emit-only mode (the CI-without-Xcode path).
pub(crate) fn resolve_toolchain(
    platform: Platform,
    root: &Path,
) -> Option<(Vec<String>, std::path::PathBuf)> {
    match platform {
        Platform::Ios => {
            // Only fire when both the Xcode app project and `xcodebuild` exist.
            // The app project is `runtimes/ios` (project.yml + FluxApp.xcodeproj).
            let app_dir = app_project_dir(platform, root);
            let project_arg = app_dir.as_ref().map(|dir| {
                if dir.join("FluxApp.xcworkspace").exists() {
                    format!("-workspace={}", dir.join("FluxApp.xcworkspace").display())
                } else if dir.join("FluxApp.xcodeproj").exists() {
                    format!("-project={}", dir.join("FluxApp.xcodeproj").display())
                } else {
                    // XcodeGen manifest present — point xcodebuild at the generated
                    // project dir so it discovers FluxApp.xcodeproj after `xcodegen`.
                    format!("-project={}", dir.join("FluxApp.xcodeproj").display())
                }
            });
            let has_app = app_dir
                .as_ref()
                .map(|dir| {
                    dir.join("project.yml").exists()
                        || dir.join("FluxApp.xcodeproj").exists()
                        || dir.join("FluxApp.xcworkspace").exists()
                })
                .unwrap_or(false);
            if let (Some(project_arg), Some(cwd)) = (project_arg, app_dir) {
                if has_app && which("xcodebuild") {
                    Some((
                        vec![
                            "xcodebuild".to_owned(),
                            project_arg,
                            "-scheme".to_owned(),
                            "FluxApp".to_owned(),
                            "-configuration".to_owned(),
                            "Release".to_owned(),
                            "-destination".to_owned(),
                            "generic/platform=iOS".to_owned(),
                            "build".to_owned(),
                        ],
                        cwd,
                    ))
                } else {
                    None
                }
            } else {
                None
            }
        }
        Platform::Android => app_project_dir(platform, root)
            .and_then(|_| find_gradlew(root))
            .map(|gradlew| {
                (
                    vec![gradlew, ":runtimes:android:app:assembleDebug".to_owned()],
                    root.to_path_buf(),
                )
            }),
    }
}

/// Finds `./gradlew` at the repo root (preferred) or `gradle` on `PATH`.
fn find_gradlew(root: &Path) -> Option<String> {
    let local = root.join("gradlew");
    if local.exists() {
        return Some(local.to_string_lossy().into_owned());
    }
    if which("gradle") {
        return Some("gradle".to_owned());
    }
    None
}

/// Returns `true` when `name` resolves on `PATH`.
pub(crate) fn which(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).exists()))
        .unwrap_or(false)
}
