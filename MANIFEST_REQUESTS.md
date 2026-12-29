# Manifest Requests

Manifests (`Cargo.toml`, `Package.swift`, `build.gradle.kts`, `settings.gradle.kts`,
`runtimes/ios/project.yml`) are **frozen**: no agent edits them directly. Request a
dependency by appending a row to the table below. `scripts/manifest-steward.sh`
(run weekly by `.github/workflows/manifest-steward.yml`, and runnable locally with
`--dry-run`) applies each row to the real manifest, commits it, and truncates this
file back to the header.

Because manifest edits arrive only through this file, two agents adding
dependencies never collide on a manifest: they collide on `MANIFEST_REQUESTS.md`
rows, which merge cleanly.

## Requests

| crate | dependency | version | reason |
| --- | --- | --- | --- |

> All pending requests applied. The `flux-lsp` member crate, the `async-lsp`
> (`^0.2`) and `lsp-types` (`^0.97`) workspace deps, and the `flux-cli` →
> `flux-types` path dep (FLUX-024 / FLUX-025) were wired directly into
> `Cargo.toml` (the steward script cannot create a new crate, only append to an
> existing one, and it emits `dep = "version"` literals rather than the
> `*.workspace = true` form the workspace convention requires). This file is
> left with no open rows; the next weekly steward run will simply report
> "no pending requests".
>
> FLUX-034 (2026-12-29): the `flux-parity` workspace-members entry (`flux-parity = { path =
> "crates/flux-parity" }` in the root `[workspace.dependencies]`) and the `flux-cli` →
> `flux-parity` path dep were wired directly into the manifests. The steward script can only
> append `dep = "version"` literals to an existing crate's `[dependencies]` — it cannot add a
> workspace-members row, and it does not emit the `*.workspace = true` form the workspace
> convention requires (same limitation as the FLUX-024/025 and FLUX-056 direct wirings).
>
> FLUX-056 (2026-12-25): the `flux-perf-harness` → `flux-devserver`
> **dev-dependency** and the `[[bench]] large_list_scroll` section were wired
> directly into `crates/flux-perf-harness/Cargo.toml` for the same reason — the
> steward cannot express workspace-path dev-deps or bench targets, and a
> dev-dep is the only acyclic direction for the scroll gate (the regular
> direction `flux-devserver → flux-perf-harness` already exists).
