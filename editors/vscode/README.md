# Flux — VS Code Extension

Editor support for the [Flux](https://github.com/elcoosp/flux) UI language: a
thin client over the `flux-lsp` language server (FLUX-024 / FLUX-026).

## Features

- **Syntax highlighting** — a TextMate grammar (`syntaxes/flux.tmLanguage.json`)
  *generated* from `flux-parser`'s keyword map (`crates/flux-parser/src/lexer.rs`)
  so it can never drift from the surface grammar the compiler accepts (ADR-0029).
  `npm run generate-grammar` regenerates it; `npm run check-grammar` asserts the
  round-trip in CI (in both directions: a missing or a stale keyword fails by name).
- **Diagnostics** — the LSP client drives `flux-lsp` over stdio for
  parse/type-check errors as you type (debounced re-analysis, FLUX-029).
- **Hot-reload status** — a status-bar item follows every save through the dev
  server's DevTools bridge (`:7333`, ADR-0039/0062; no new wire fields):

  | State | When |
  | --- | --- |
  | `watching` | a dev server is connected and waiting for a save |
  | `compiling…` | you saved a `.flux` file |
  | `reloaded ✔` | the dev server reported the compile (hover for the time and device) |
  | `error ✖` | the language server reports errors in the saved document |
  | `no report` | the dev server stayed silent for 10 s (is it watching this workspace?) |
  | `saved ✔` | you saved with no dev server connected |
  | `dev server off` | nothing to connect to; the extension keeps retrying |

- **Run on device** — `Flux: Run on device` launches
  `flux dev --ws-host 0.0.0.0` in a terminal and prints the LAN URL(s) a phone
  on the same network can attach to, e.g. `ws://192.168.1.7:7331` (the port is
  `[dev] ws_port` in `flux.toml`, default `7331`).

## Requirements

Build the language server first (from the repo root):

```sh
cargo build -p flux-lsp
```

The extension launches the server via the `flux.lspServerPath` setting
(default `flux-lsp` on `PATH`). Point it at your local binary if needed, e.g.
`target/debug/flux-lsp`; the dev server binary for *Run on device* is resolved
from the same path (`flux-lsp` → `flux`).

## Develop

```sh
npm install
npm run generate-grammar   # regenerate the grammar from the lexer
npm run check-grammar      # assert round-trip (CI)
npm run compile            # tsc -> dist/
npm run lint               # eslint
npm test                   # decoder, LAN URL, token scopes, status vs a real flux dev
npm run test:e2e           # the extension inside a real VS Code (xvfb-run on Linux)
npx @vscode/vsce package   # produce flux-<ver>.vsix
```

Both test layers need the Rust binaries (`cargo build -p flux-cli -p flux-lsp`);
set `FLUX_BIN` / `FLUX_LSP` to point elsewhere. Press <kbd>F5</kbd> in this
folder to launch an Extension Development Host.

## Layout

| Path | Purpose |
| --- | --- |
| `package.json` | extension manifest (language, grammar, commands, settings) |
| `language-configuration.json` | bracket/comment/indent rules |
| `syntaxes/flux.tmLanguage.json` | **generated** TextMate grammar |
| `src/extension.ts` | activation: LSP client, status bar, commands |
| `src/hotReloadStatus.ts` | the save → compile → reload state machine over the DevTools bridge |
| `src/devtoolsFrame.ts` | decoder for the bridge's `0x13`/`0x14` frames |
| `src/lanUrl.ts`, `src/runOnDevice.ts` | LAN device URLs and the Run-on-device command |
| `src/generate-grammar.mjs` | grammar generator (lexer → tmLanguage) |
| `scripts/check-grammar.mjs` | CI round-trip assertion |
| `test/` | unit + real-server tests (`node --test`) |
| `test/e2e/` | extension-host end-to-end tests (`@vscode/test-electron`) |
