//! `flux` — the Flux command-line interface (FLUX-022, spec §14.3).
//!
//! The binary exposes these subcommands:
//!
//! * `flux init <name>` — scaffold a new Flux project.
//! * `flux dev [--root <path>]` — start the hot-reload dev server.
//! * `flux build --platform ios|android [--root <path>]` — codegen the project, then invoke the native toolchain (FLUX-068).
//! * `flux fmt [<files>...] [--check]` — format `.flux` sources to canonical style (FLUX-078).
//! * `flux lsp <file> [--types]` — parse + type-check diagnostics as JSON (FLUX-025).
//! * `flux doc` — emit a JSON schema of the stdlib API.
//! * `flux doctor` — environment health check.
//! * `flux add <pkg> [--registry <url>] [--ref <name>]` — add a package from a Flux package registry (roadmap §9 Phase 7).
//!
//! All errors are reported through [`anyhow`] at the binary boundary; library
//! code returns `Result<_, anyhow::Error>` only and never panics.

#![forbid(unsafe_code)]
#![warn(
    missing_docs,
    missing_debug_implementations,
    rust_2018_idioms,
    unreachable_pub
)]

mod add;
mod build;
mod dev;
mod doc;
mod doctor;
mod fmt;
mod init;
mod lsp;
mod sources;
mod test;

/// Re-exported for the integration tests, which validate the stdlib schema
/// JSON directly without going through the `Command` dispatch.
pub use doc::build_schema;

/// Re-exported so the integration tests exercise the `flux lsp` core directly
/// (the subcommand prints what this returns).
pub use lsp::collect_lsp;

/// Re-exported so the integration tests drive the `flux test` runner core
/// directly (the subcommand prints the summary this returns).
pub use test::{TestOutcome, TestSummary, run_tests};

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// The Flux command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "flux",
    version,
    about = "Write-once native UI for iOS and Android",
    long_about = "flux is the developer CLI for the Flux UI language: scaffold projects, \
                  run the hot-reload dev server, codegen native apps, and inspect the stdlib."
)]
pub struct Cli {
    /// The subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// The available `flux` subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Scaffold a new Flux project at `<name>/`.
    Init {
        /// Project name; also the directory that is created.
        name: String,
    },

    /// Start the hot-reload dev server (WebSocket on `:7331`).
    Dev {
        /// Project root to watch and serve.
        #[arg(long, default_value = ".")]
        root: PathBuf,

        /// WebSocket bind host. Defaults to `127.0.0.1`. Use `0.0.0.0` to
        /// expose the server on the local network so physical devices and
        /// simulators can reach it via the host machine's LAN IP.
        #[arg(long, default_value = "127.0.0.1")]
        ws_host: String,

        /// WebSocket bind port (the patch channel).
        #[arg(long, default_value_t = flux_devserver::DEFAULT_WS_PORT)]
        ws_port: u16,

        /// HTTP asset-server bind port.
        #[arg(long, default_value_t = flux_devserver::DEFAULT_HTTP_PORT)]
        http_port: u16,

        /// Require hosts to present this pairing token during the `Hello` handshake
        /// (Appendix D §D.12.1). Set this when exposing the server on a LAN with
        /// `--ws-host 0.0.0.0` so only hosts holding the same token can push
        /// bytecode. Leave unset for an open localhost dev loop. The host reads its
        /// token from `FLUX_DEV_TOKEN` or `[dev] token` in `flux.toml`.
        #[arg(long)]
        token: Option<String>,
    },

    /// Codegen the project for a native platform.
    Build {
        /// Target platform.
        platform: Platform,

        /// Project root to build.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },

    /// Emit parse + type-check diagnostics for a `.flux` source file as JSON (FLUX-025).
    Lsp {
        /// The `.flux` source file to analyze.
        file: PathBuf,

        /// Disable the type-checker (parse diagnostics only — fast path for
        /// large files). Negatable so `--no-types` is the only way to turn
        /// typing off; omitting the flag keeps the checker on.
        #[arg(long = "no-types", action = clap::ArgAction::SetTrue)]
        no_types: bool,
    },

    /// Format one or more `.flux` files to canonical style (FLUX-078).
    ///
    /// With no path, reads `main.flux` in the project root. With `--check`, the
    /// files are verified but not written; the process exits non-zero when any
    /// file would change (for CI).
    Fmt {
        /// `.flux` files to format. Defaults to `main.flux` in the project root.
        #[arg(default_value = "main.flux")]
        paths: Vec<PathBuf>,

        /// Verify canonical style without writing. Exit non-zero when a file would
        /// change (for CI gating).
        #[arg(long)]
        check: bool,
    },

    /// Run headless `.flux` component tests (FLUX-034, roadmap §9 Phase 7).
    ///
    /// Each test is a `<stem>.test.flux` file (the component under test, real
    /// dream grammar) plus a `<stem>.test.json` companion spec declaring the
    /// synthetic taps and the expectations. Taps dispatch the REAL handler
    /// bytecode the lowering compiled on the reference VM; expectations read
    /// the real signal cells and the dev shadow tree. Exits non-zero when any
    /// test fails (for CI).
    Test {
        /// Test files to run. Defaults to every `<root>/tests/*.test.flux`.
        paths: Vec<PathBuf>,

        /// Project root whose `tests/` directory holds the component tests.
        #[arg(long, default_value = ".")]
        root: PathBuf,
    },

    /// Add a package from a Flux package registry (roadmap §9 Phase 7).
    ///
    /// Clones the registry with `git`, vendors the package's `.flux` sources
    /// under `<root>/packages/<package>/`, and records the dependency pinned
    /// to the cloned commit under `[dependencies]` in `flux.toml`. The dev
    /// server and `flux build` compile vendored packages, and `use <package>`
    /// resolves the package's entry module (`main.flux`).
    Add {
        /// Package name to add — a single identifier (letters, digits, `_`).
        package: String,

        /// Project root whose `flux.toml` records the dependency.
        #[arg(long, default_value = ".")]
        root: PathBuf,

        /// Registry git URL. Overrides `[registry] url` in `flux.toml`.
        #[arg(long)]
        registry: Option<String>,

        /// Branch or tag to clone (default: the registry's default branch).
        /// The cloned commit is recorded as the dependency pin.
        #[arg(long = "ref")]
        pin: Option<String>,
    },

    /// Emit a JSON schema of the stdlib API to stdout.
    Doc,

    /// Run an environment health check: toolchain, stdlib parse, wire protocol
    /// version, and (best-effort) connected devices/simulators (roadmap §5).
    ///
    /// Also runs the FLUX-091 local structural checks: approved-dependency
    /// drift (AGENTS.md §1.3) and AGENTS.md rule violations (§1.2/§2.1/§2.2).
    Doctor {
        /// Exit non-zero when any advisory finding (dependency drift or an
        /// AGENTS.md rule violation) is detected, so `flux doctor` can gate a
        /// pre-commit hook. Environment probes stay advisory either way.
        #[arg(long)]
        strict: bool,
    },
}

/// A native build target.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Platform {
    /// Apple platforms (SwiftUI / SwiftPM).
    Ios,
    /// Android (Jetpack Compose / Gradle).
    Android,
}

impl Platform {
    /// The subdirectory under `platforms/` that generated sources are written to.
    #[must_use]
    pub fn generated_dir_name(self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }

    /// The file extension for generated sources on this platform.
    #[must_use]
    pub fn source_extension(self) -> &'static str {
        match self {
            Platform::Ios => "swift",
            Platform::Android => "kt",
        }
    }
}

/// Parses the CLI and dispatches to the selected subcommand.
///
/// # Errors
///
/// Propagates any error from the subcommand (a malformed project, a port that
/// cannot be bound, a write failure, …). Errors are rendered by the binary.
pub async fn run(command: Command) -> anyhow::Result<()> {
    match command {
        Command::Init { name } => init::run(&name),
        Command::Add {
            package,
            root,
            registry,
            pin,
        } => add::run(&package, &root, registry.as_deref(), pin.as_deref()),
        Command::Dev {
            root,
            ws_host,
            ws_port,
            http_port,
            token,
        } => dev::run(&root, &ws_host, ws_port, http_port, token).await,
        Command::Build { platform, root } => build::run(platform, &root),
        Command::Lsp { file, no_types } => lsp::run(&file, !no_types),
        Command::Fmt { paths, check } => fmt::run(&paths, check),
        Command::Test { paths, root } => test::run_command(&paths, &root),
        Command::Doc => doc::run(),
        Command::Doctor { strict } => doctor::run(strict),
    }
}
