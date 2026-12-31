// FLUX-026 testing decision: "a fixture `.flux` file shows the expected token
// scopes". Tokenizes `test/fixtures/scopes.flux` with the GENERATED TextMate
// grammar through the same engine VS Code uses (vscode-textmate + oniguruma)
// and asserts the scope of one token per grammar rule.
//
// Run: `node --test test/`.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";

const require = createRequire(import.meta.url);
const vsctm = require("vscode-textmate");
const oniguruma = require("vscode-oniguruma");

const here = dirname(fileURLToPath(import.meta.url));
const grammarPath = resolve(here, "..", "syntaxes", "flux.tmLanguage.json");
const fixturePath = resolve(here, "fixtures", "scopes.flux");

/** `token text → expected scope` for the fixture, one per grammar rule. */
const EXPECTED = new Map([
  ["// Counter: the canonical Flux vertical slice (examples/counter), used by the", "comment.line.double-slash.flux"],
  ["compo", "keyword.control.flux"],
  ["0", "constant.numeric.flux"],
  ["8.0", "constant.numeric.flux"],
  ["true", "constant.language.boolean.flux"],
  ["tapped {count} times", "string.quoted.double.flux"],
  ["Text", "source.flux"], // a component name is plain source, not a keyword
  ["count = count + ", "source.flux"], // handler body outside strings is plain source
]);

async function loadGrammar() {
  const wasm = readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm"));
  await oniguruma.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength));
  const registry = new vsctm.Registry({
    onigLib: Promise.resolve({
      createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
      createOnigString: (text) => new oniguruma.OnigString(text),
    }),
    loadGrammar: async (scopeName) =>
      scopeName === "source.flux"
        ? vsctm.parseRawGrammar(readFileSync(grammarPath, "utf8"), grammarPath)
        : null,
  });
  return registry.loadGrammar("source.flux");
}

/** Every `(text, scopes)` token of the fixture, in file order. */
async function tokenizeFixture() {
  const grammar = await loadGrammar();
  const tokens = [];
  let stack = vsctm.INITIAL;
  for (const line of readFileSync(fixturePath, "utf8").split("\n")) {
    const result = grammar.tokenizeLine(line, stack);
    stack = result.ruleStack;
    for (const token of result.tokens) {
      tokens.push({ text: line.slice(token.startIndex, token.endIndex), scopes: token.scopes });
    }
  }
  return tokens;
}

test("a fixture .flux file shows the expected token scopes", async () => {
  const tokens = await tokenizeFixture();
  for (const [text, scope] of EXPECTED) {
    // The tokenizer merges plain-source runs (`        Text text: `), so a
    // fixture token is matched exactly first, then as part of a wider run.
    const token =
      tokens.find((candidate) => candidate.text === text) ??
      tokens.find((candidate) => candidate.text.includes(text));
    assert.ok(token, `fixture must contain the token ${JSON.stringify(text)}`);
    assert.ok(
      token.scopes.includes(scope),
      `${JSON.stringify(text)} should carry ${scope}, got ${token.scopes.join(" ")}`,
    );
  }
});

test("a quoted string keeps every inner token string-scoped across embedded braces", async () => {
  const tokens = await tokenizeFixture();
  const start = tokens.findIndex((token) => token.text === "tapped {count} times");
  const stringTokens = tokens.slice(start - 1, start + 2); // opening quote, body, closing quote
  assert.deepEqual(
    stringTokens.map((token) => token.text),
    ['"', "tapped {count} times", '"'],
  );
  for (const token of stringTokens) {
    assert.deepEqual(token.scopes, ["source.flux", "string.quoted.double.flux"]);
  }
});
