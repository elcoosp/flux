//! `flux build` unit tests, reconstructed verbatim from the pre-split
//! `build.rs` monolith (`2a2e803f~1`) for the FLUX-088 slice-26 split (the
//! split's module files were missing from the repository).

use std::io::Write;

use super::toolchain::{app_project_dir, which};
use super::*;

fn write_fixture(dir: &Path, body: &str) {
    std::fs::write(dir.join("main.flux"), body).unwrap();
}

/// Writes an executable shell stub and returns its path. The file handle is
/// dropped before returning so the stub is not left open for writing —
/// spawning it again must not hit `ETXTBSY` ("Text file busy") on Linux,
/// which refuses to `execve` a file that is still open for write. macOS
/// does not enforce this, so the bug only surfaces on the `ubuntu-latest`
/// CI runner, not locally.
fn create_stub(dir: &Path, name: &str, body: &str) -> String {
    let stub = dir.join(name);
    {
        let mut f = std::fs::File::create(&stub).expect("create stub script");
        writeln!(f, "{body}").expect("write stub script");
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
    stub.to_string_lossy().into_owned()
}

#[test]
fn app_project_dir_uses_real_ios_app_not_generated_dir() {
    // The consumer app is at `runtimes/ios`, NOT `platforms/ios` (which is
    // only generated output that `run` itself creates). The resolver must
    // probe the real app so the release gate fires on a buildable project.
    let tmp = std::env::temp_dir().join(format!(
        "flux-build-appdir-{}-{}",
        std::process::id(),
        "ios"
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Only the generated dir exists — must NOT be treated as an app.
    std::fs::create_dir_all(tmp.join("platforms").join("ios")).unwrap();
    assert!(
        app_project_dir(Platform::Ios, &tmp).is_none(),
        "platforms/ios is generated output, not a buildable app"
    );
    // The real app project exists → resolves.
    std::fs::create_dir_all(tmp.join("runtimes").join("ios")).unwrap();
    assert!(
        app_project_dir(Platform::Ios, &tmp).is_some(),
        "runtimes/ios is the real consumer app"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn resolver_fires_only_with_real_ios_app() {
    // Regression: the old resolver probed `platforms/ios` (only generated
    // output that `run` itself creates) and would fire merely because sources
    // had been emitted — before any real app existed — making the release
    // gate fire spuriously. The resolver must return None when only the
    // generated dir is present, and only resolve to a `xcodebuild` command
    // once a real `runtimes/ios` app project exists AND `xcodebuild` is on
    // PATH (neither env mutation nor a real Xcode install is assumed here).
    let tmp = std::env::temp_dir().join(format!(
        "flux-build-resgen-{}-{}",
        std::process::id(),
        "ios"
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // Only the generated dir exists → never fire.
    std::fs::create_dir_all(tmp.join("platforms").join("ios")).unwrap();
    assert_eq!(
        resolve_toolchain(Platform::Ios, &tmp),
        None,
        "resolver must not fire on generated-only dir"
    );
    // The real app project exists → resolve iff xcodebuild is available.
    std::fs::create_dir_all(tmp.join("runtimes").join("ios")).unwrap();
    std::fs::write(
        tmp.join("runtimes").join("ios").join("project.yml"),
        "name: FluxApp\n",
    )
    .unwrap();
    let expected = if which("xcodebuild") {
        Some((
            vec![
                "xcodebuild".to_owned(),
                format!(
                    "-project={}",
                    tmp.join("runtimes")
                        .join("ios")
                        .join("FluxApp.xcodeproj")
                        .display()
                ),
                "-scheme".to_owned(),
                "FluxApp".to_owned(),
                "-configuration".to_owned(),
                "Release".to_owned(),
                "-destination".to_owned(),
                "generic/platform=iOS".to_owned(),
                "build".to_owned(),
            ],
            tmp.join("runtimes").join("ios"),
        ))
    } else {
        None
    };
    assert_eq!(resolve_toolchain(Platform::Ios, &tmp), expected);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn android_resolver_uses_local_gradlew() {
    // With a local `./gradlew` and the `runtimes/android/app` module, the
    // resolver must return the assembleDebug command targeting that module,
    // run from the repo root.
    let tmp = std::env::temp_dir().join(format!(
        "flux-build-android-{}-{}",
        std::process::id(),
        "res"
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    create_stub(&tmp, "gradlew", "#!/bin/sh\nexit 0\n");
    std::fs::create_dir_all(tmp.join("runtimes").join("android").join("app")).unwrap();
    let resolved = resolve_toolchain(Platform::Android, &tmp);
    assert_eq!(
        resolved,
        Some((
            vec![
                tmp.join("gradlew").to_string_lossy().into_owned(),
                ":runtimes:android:app:assembleDebug".to_owned()
            ],
            tmp.clone()
        ))
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn absent_toolchain_emits_and_returns_ok() {
    // No xcodebuild/gradle on PATH and no platforms/ios scheme dir → the
    // resolver returns None → run() must still succeed after emitting.
    let tmp = std::env::temp_dir().join(format!("flux-build-absent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    write_fixture(
        &tmp,
        "compo Main\n  state count: Int = 0\n\n  Text(text: \"hi\")\n",
    );

    let resolver: Box<CommandResolver> = Box::new(|_, _| None);
    let result = run_with(Platform::Ios, &tmp, &*resolver);
    assert!(result.is_ok(), "absent toolchain must not fail: {result:?}");
    let generated = tmp
        .join("platforms")
        .join("ios")
        .join("Generated")
        .join("MainApp.swift");
    assert!(
        generated.exists(),
        "generated sources must be emitted first"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn failing_toolchain_makes_build_fail() {
    // A stub that exits 1 (simulating a broken generated app) must make
    // run() return Err, not Ok.
    let tmp = std::env::temp_dir().join(format!("flux-build-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // platforms/ios must exist so the iOS resolver proceeds to spawn.
    std::fs::create_dir_all(tmp.join("runtimes").join("ios")).unwrap();
    write_fixture(
        &tmp,
        "compo Main\n  state count: Int = 0\n\n  Text(text: \"hi\")\n",
    );
    let stub = create_stub(
        &tmp.join("runtimes").join("ios"),
        "xcodebuild",
        "#!/bin/sh\nexit 1\n",
    );
    let cwd = tmp.clone();
    let resolver: Box<CommandResolver> = Box::new(move |_, _| {
        Some((
            vec![
                stub.clone(),
                "-project".to_owned(),
                "FluxApp.xcodeproj".to_owned(),
                "-scheme".to_owned(),
                "FluxApp".to_owned(),
                "-configuration".to_owned(),
                "Release".to_owned(),
                "-destination".to_owned(),
                "generic/platform=iOS".to_owned(),
                "build".to_owned(),
            ],
            cwd.join("runtimes").join("ios"),
        ))
    });
    let result = run_with(Platform::Ios, &tmp, &*resolver);
    assert!(result.is_err(), "failing toolchain must fail: {result:?}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn passing_toolchain_returns_ok() {
    // A stub that exits 0 (simulating a healthy generated app) must make
    // run() return Ok.
    let tmp = std::env::temp_dir().join(format!("flux-build-pass-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::create_dir_all(tmp.join("platforms").join("ios")).unwrap();
    std::fs::create_dir_all(tmp.join("runtimes").join("ios")).unwrap();
    write_fixture(
        &tmp,
        "compo Main\n  state count: Int = 0\n\n  Text(text: \"hi\")\n",
    );
    let stub = create_stub(
        &tmp.join("runtimes").join("ios"),
        "xcodebuild",
        "#!/bin/sh\nexit 0\n",
    );
    let cwd = tmp.clone();
    let resolver: Box<CommandResolver> = Box::new(move |_, _| {
        Some((
            vec![
                stub.clone(),
                "-project".to_owned(),
                "FluxApp.xcodeproj".to_owned(),
                "-scheme".to_owned(),
                "FluxApp".to_owned(),
                "-configuration".to_owned(),
                "Release".to_owned(),
                "-destination".to_owned(),
                "generic/platform=iOS".to_owned(),
                "build".to_owned(),
            ],
            cwd.join("runtimes").join("ios"),
        ))
    });
    let result = run_with(Platform::Ios, &tmp, &*resolver);
    assert!(result.is_ok(), "passing toolchain must succeed: {result:?}");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Audit T-404 item 1: a two-file project must produce two distinct output
/// files (entry → `MainActivity.kt`, non-entry → `{stem}.kt`), not both
/// writing to `MainActivity.kt` and clobbering each other.
#[test]
fn two_file_project_produces_distinct_kt_files() -> anyhow::Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "flux-build-twofile-{}-{}",
        std::process::id(),
        "android"
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;

    std::fs::write(
        tmp.join("main.flux"),
        "compo App\n  state count: Int = 0\n\n  Column {\n    Text(text: \"count: ${count}\")\n    Button(text: \"Increment\", onPress: fn() { count = count + 1 })\n  }\n",
    )?;
    std::fs::write(
        tmp.join("counter.flux"),
        "compo Counter\n  state value: Int = 0\n\n  Text(text: \"counter: ${value}\")\n",
    )?;

    let resolver: Box<CommandResolver> = Box::new(|_, _| None);
    let result = run_with(Platform::Android, &tmp, &*resolver);
    assert!(result.is_ok(), "build must succeed: {result:?}");

    let gen_dir = tmp.join("platforms").join("android").join("Generated");
    let main_kt = gen_dir.join("MainActivity.kt");
    let counter_kt = gen_dir.join("counter.kt");

    assert!(main_kt.exists(), "entry file MainActivity.kt must exist");
    assert!(counter_kt.exists(), "non-entry file counter.kt must exist");

    let main_src = std::fs::read_to_string(&main_kt)?;
    let counter_src = std::fs::read_to_string(&counter_kt)?;

    // Entry file has the MainActivity wrapper + root component call.
    assert!(
        main_src.contains("class MainActivity"),
        "entry file must contain MainActivity wrapper"
    );
    assert!(
        main_src.contains("App()"),
        "entry file must reference root component"
    );

    // Non-entry file has the raw component, no MainActivity wrapper.
    assert!(
        !counter_src.contains("class MainActivity"),
        "non-entry must not contain MainActivity wrapper"
    );
    assert!(
        counter_src.contains("Counter"),
        "non-entry must contain Counter component"
    );

    // The onPress handler body survives codegen. The binary expression
    // may render as `(count) + 1` or `(count + 1)` depending on the backend's
    // render_binary format; accept either shape.
    assert!(
        main_src.contains("count = count + 1")
            || main_src.contains("count = (count + 1)")
            || main_src.contains("count = (count) + 1"),
        "onPress handler body must survive in generated code, got:\n{main_src}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

/// Audit T-404 item 4: the scaffolded `init` template uses `onPress:`
/// (canonical verb), and the handler body survives lowering + codegen.
#[test]
fn scaffold_on_press_handler_survives_lowering() -> anyhow::Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "flux-build-scaffold-{}-{}",
        std::process::id(),
        "android"
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;

    // Use the real scaffold template — not a hand-rolled copy — so the
    // test fails if someone regresses the verb back to onClick.
    std::fs::write(tmp.join("main.flux"), crate::init::SAMPLE_ENTRY)?;

    let resolver: Box<CommandResolver> = Box::new(|_, _| None);
    let result = run_with(Platform::Android, &tmp, &*resolver);
    assert!(result.is_ok(), "scaffolded app must build: {result:?}");

    let generated = tmp
        .join("platforms")
        .join("android")
        .join("Generated")
        .join("MainActivity.kt");
    assert!(generated.exists(), "MainActivity.kt must be emitted");

    let src = std::fs::read_to_string(&generated)?;
    // The scaffold uses `onPress:` — the canonical verb. Verify the handler
    // body rendered from it, not silently dropped. The binary expression may
    // render with or without wrapping parentheses depending on backend.
    assert!(
        src.contains("count = count + 1")
            || src.contains("count = (count + 1)")
            || src.contains("count = (count) + 1"),
        "scaffold onPress handler body must survive codegen, got:\n{src}"
    );
    assert!(
        src.contains("Increment"),
        "scaffold button label must survive codegen"
    );

    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
