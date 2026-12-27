//! Generated-source emission for `flux build` (FLUX-088 slice 26): one output
//! file per `.flux` source (stem-derived, deterministic entry point), written
//! under `platforms/<platform>/Generated/`.
//!
//! Reconstructed from the pre-split `build.rs` monolith (`2a2e803f~1`) after
//! the split's files were found missing from the repository: the Xcode/Gradle
//! `**/build/` ignore pattern hid this Rust module directory from `git add`,
//! so only the split driver and the `.gitignore` negation ever landed.

use std::path::Path;

use anyhow::Context as _;

use crate::Platform;

use super::CompiledSources;

/// Writes the generated sources for every compiled `.flux` input under
/// `platforms/<platform>/Generated/`, one file per source (Audit T-404), and
/// prints the summary line the driver surfaces.
///
/// # Errors
///
/// Returns an error when the output directory cannot be (re)created or a
/// generated source cannot be written.
pub(crate) fn emit_generated(
    platform: Platform,
    root: &Path,
    compiled: &CompiledSources,
) -> anyhow::Result<()> {
    let out_dir = root
        .join("platforms")
        .join(platform.generated_dir_name())
        .join("Generated");
    // Clean the output dir so stale generated files from a previous run
    // (e.g. a second @main struct) don't collide with the new single-file
    // output and break the build.
    if out_dir.exists() {
        std::fs::remove_dir_all(&out_dir).context("cleaning stale generated sources dir")?;
    }
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("creating generated sources dir {}", out_dir.display()))?;

    // Audit T-404: determine the entry component name across all sources
    // so we can identify which file gets the @main / MainActivity wrapper
    // and reserve MainActivity.kt / <Root>App.swift for it. Non-entry
    // sources get their own {stem}.kt / {stem}.swift file instead of
    // silently overwriting each other.
    let entry_comp_name: Option<String> = {
        let mut found: Vec<String> = Vec::new();
        for (_, _, ast) in compiled {
            let bridge = flux_codegen_core::Bridge::build(ast);
            let mut comps: Vec<_> = bridge.components().collect();
            comps.sort_by_key(|(_, comp)| comp.span.start);
            for (_, comp) in &comps {
                found.push(comp.name.name.clone());
            }
        }
        found
            .iter()
            .find(|name| *name == "App")
            .cloned()
            .or_else(|| found.first().cloned())
    };

    for (path, ir, ast) in compiled {
        let component_code = match platform {
            Platform::Ios => flux_codegen_swift::codegen(ir, ast),
            Platform::Android => flux_codegen_kotlin::codegen(ir, ast),
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "generated".to_owned());
        let stem_owned = stem.clone();

        // Audit T-404: entry point = component named "App" if present,
        // else the FIRST declared component (not last).
        let root_comp_name: String = {
            let bridge = flux_codegen_core::Bridge::build(ast);
            let mut comps: Vec<_> = bridge.components().collect();
            comps.sort_by_key(|(_, comp)| comp.span.start);
            comps
                .iter()
                .find(|(_, comp)| comp.name.name == "App")
                .or_else(|| comps.first())
                .map(|(_, comp)| comp.name.name.clone())
                .unwrap_or_else(|| stem_owned.clone())
        };

        let is_entry = Some(&root_comp_name) == entry_comp_name.as_ref();

        // Entry file gets the full app wrapper (@main / MainActivity); non-entry
        // files emit the raw component code under their own stem so multiple
        // sources don't overwrite each other (Audit T-404).
        let (code, file_name) = if is_entry {
            // Emit a self-contained app file: prelude import + @main wrapper +
            // component, all in one file. For Swift, two files in the same
            // module cannot BOTH have top-level declarations — an import in one
            // file makes `@main` illegal in another. So we strip the prelude
            // from the component body and emit it ONCE at the top of the
            // combined file.
            let app_code = match platform {
                Platform::Ios => {
                    let prelude = "import SwiftUI\n";
                    let body = component_code
                        .strip_prefix(prelude)
                        .map_or_else(|| component_code.clone(), |s| s.trim_start().to_owned());
                    format!(
                        "{prelude}\n@main\nstruct {root_comp_name}App: SwiftUI.App {{\n    var body: some Scene {{\n        WindowGroup {{\n            {root_comp_name}()\n        }}\n    }}\n}}\n\n{body}"
                    )
                }
                Platform::Android => {
                    // Strip the package decl + imports from the component body
                    // (the entry point owns them) so a single-file app compiles.
                    let body = component_code
                        .lines()
                        .skip_while(|l| {
                            l.starts_with("package ") || l.starts_with("import ") || l.is_empty()
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    format!(
                        "// Generated entry point\npackage dev.flux.app\n\nimport android.os.Bundle\nimport androidx.activity.ComponentActivity\nimport androidx.activity.compose.setContent\nimport androidx.compose.material3.MaterialTheme\n\nclass MainActivity : ComponentActivity() {{\n    override fun onCreate(savedInstanceState: Bundle?) {{\n        super.onCreate(savedInstanceState)\n        setContent {{\n            MaterialTheme {{\n                {root_comp_name}()\n            }}\n        }}\n    }}\n}}\n\n{body}"
                    )
                }
            };
            let name = match platform {
                Platform::Ios => format!("{root_comp_name}App.{}", platform.source_extension()),
                Platform::Android => "MainActivity.kt".to_owned(),
            };
            (app_code, name)
        } else {
            // Non-entry: emit the raw component code under the source stem so
            // each .flux file gets its own output file.
            let name = format!("{stem}.{}", platform.source_extension());
            (component_code, name)
        };
        let out = out_dir.join(&file_name);
        std::fs::write(&out, code)
            .with_context(|| format!("writing generated source {}", out.display()))?;
        tracing::info!(source = %path.display(), target = %out.display(), "codegen");
    }

    println!(
        "generated {} source(s) under {}",
        compiled.len(),
        out_dir.display()
    );

    Ok(())
}
