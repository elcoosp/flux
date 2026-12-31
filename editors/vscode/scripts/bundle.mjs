// Bundles the extension into ONE self-contained `dist/extension.js` for
// packaging (FLUX-026 testing decision: `vsce ls` / packaging clean).
//
// The extension's runtime dependencies (`ws`, `vscode-languageclient/node`)
// are plain JavaScript, so they are folded into the bundle; only the `vscode`
// module stays external (the editor provides it). This is what makes the
// package independent of the package manager's `node_modules` layout: `vsce`
// detects dependencies with `npm list`, which cannot read pnpm's symlinked
// tree, so packaging runs with `--no-dependencies` and ships the bundle.
//
// Usage: `node ./scripts/bundle.mjs` (run by `vscode:prepublish`).

import { build } from "esbuild";

await build({
  entryPoints: ["src/extension.ts"],
  outfile: "dist/extension.js",
  bundle: true,
  platform: "node",
  format: "cjs",
  target: "node20",
  external: ["vscode"],
  sourcemap: true,
  logLevel: "info",
});
