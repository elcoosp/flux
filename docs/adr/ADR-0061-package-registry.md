# ADR-0061 — Minimal package registry: a git repository plus `flux add <pkg>`

- **Status:** Accepted
- **Date:** 2026-12-29
- **Scope:** `flux-cli` (`flux add`), `flux-devserver` (module loader), `flux-types` (module-name safety predicate)
- **Supersedes:** — (lands the roadmap §9 Phase 7 first bullet, which the issue ledger skipped: FLUX-034's "package registry (already shipped in PRD-R)" note was wrong — PRD-R shipped docs/guides only)

## Context

The 1.0 roadmap (§9 Phase 7, first bullet) names the deliverable: "even a
minimal registry + `flux add <pkg>` unlocks a community stdlib the core team
doesn't have to build alone." The MLP spec (§4) explicitly defers package
management to the 1.0 track, and no FLUX issue ever covered this bullet —
the row is proven-undone by evidence: no registry code, no `flux add`
command, and a stale FLUX-034 claim that the registry already shipped.

The language already has the seams a package manager needs, and nothing more:

- **Module system (spec §18.2/18.3):** `use deck` resolves a module by name
  through the type checker's `ModuleLoader` (`crates/flux-types`), wired by
  the dev server's pipeline to the package root on disk (`theme.flux`, then
  `theme/main.flux`).
- **Whole-project compile:** both source walks (`flux-cli/src/sources.rs`,
  `flux-devserver/src/watch/sources.rs`) compile every `.flux` file under the
  project root, skipping a fixed set of noise directories.
- **`flux.toml` is the project config** (AGENTS.md §3.9) but carries no
  dependency table today.

## Decision

**A registry is a git repository whose top level holds one directory per
package** (`<registry>/<pkg>/main.flux` is the entry module; other `.flux`
files in the directory are part of the package). `flux add <pkg>` consumes it
through real seams only:

1. **Validate** the package name against
   `flux_types::is_safe_module_name` — the same predicate the pipeline's
   module loader applies to `use` names. One predicate, two seams: a crafted
   name (`../evil`, `a/b`, an absolute path) can never escape the project
   root through either path.
2. **Resolve the registry URL**: `--registry` flag > `[registry] url` in
   `flux.toml`. There is **no default URL** — no official registry exists
   yet, and a fabricated default would turn every invocation into a
   confusing network failure. The URL lands with the community registry
   (later slice of the same row).
3. **Clone with a real `git` subprocess** (`git clone --depth 1
   --single-branch`, `--branch <ref>` for `--ref`), staged under
   `<root>/.build/flux-add-<pid>-<nanos>/` — a directory both source walks
   already skip, so a crash-leaked staging tree can never surface as project
   sources — and removed by a drop guard on every path.
4. **Vendor** the package's `.flux` sources (relative structure preserved,
   symlinks skipped, non-`.flux` files left behind) under
   `<root>/packages/<pkg>/`, refusing an existing directory. Vendored sources
   are committed by the user — the same model as Cargo's early git registry,
   chosen over a cache dir because the compiled project must stay
   self-contained (the dev server and `flux build` compile the whole tree
   with no network).
5. **Record** `deck = "<full commit SHA>"` under `[dependencies]` in
   `flux.toml` with a surgical line-oriented edit (comments and formatting
   elsewhere preserved byte-for-byte; the tracked subset is the exact shape
   this tool writes — anything else inside a tracked section is an error
   naming the line, never a silent mis-parse).
6. **Consume**: the pipeline's module loader resolves `use <pkg>` from
   `<root>/packages/<pkg>/main.flux` (root-level modules keep precedence);
   the vendored sources compile as project sources through the same
   `Pipeline` in dev (`flux dev`) and release (`flux build`).

## Alternatives considered

- **HTTP registry + index format (crates.io-style):** needs a new HTTP
  client dependency (frozen-manifest process) plus index design; nothing in
  the plan asks for an index. Deferred — the git-registry contract upgrades
  to it without touching `flux add`'s user surface.
- **Bare local-path registry (no git):** loses the real network seam, real
  commit pinning, and community distribution — a simulation of the row.
- **Default registry URL constant:** would make the common path fail at a
  fabricated host; rejected for honesty (§1.2: actionable errors, no magic).
- **Full TOML dependency (serde round-trip):** rewrites the user's file and
  destroys comments; the frozen-manifest policy would also need a steward
  pass for a dependency the tool does not yet need.

## Consequences

- **Slice 1 (this change):** one-module packages (entry `main.flux`);
  `--ref` accepts branch/tag names (commit pins come from the recorded SHA,
  not `git clone --branch`, which does not accept raw SHAs with `--depth 1`).
- **Later slices:** version resolution/lockfile, `flux remove`, transitive
  package dependencies, multi-module packages, a publish flow, and the
  official registry URL.
- **Guard rails pinned by tests:** name-safety parity between the loader and
  the vendorer, root-level precedence, whole-file comment preservation, and
  the end-to-end acceptance test (real `git` clone → vendored sources →
  pinned `flux.toml` → real `Pipeline` compile → package components in the
  decoded `Init` wire frame).
