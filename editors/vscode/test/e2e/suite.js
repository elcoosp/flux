// FLUX-026 — extension-host test suite entry (`@vscode/test-electron` loads
// this module inside VS Code and calls `run` with this file's own path). Hosts
// the mocha suite that drives the real `vscode` API against a real `flux dev`.
const path = require("node:path");
const Mocha = require("mocha");

exports.run = (testsRoot) =>
  new Promise((resolve, reject) => {
    const mocha = new Mocha({ ui: "tdd", timeout: 60_000, color: true });
    mocha.addFile(path.join(path.dirname(testsRoot), "extension.test.js"));
    mocha.run((failures) => {
      if (failures > 0) {
        reject(new Error(`${failures} extension-host test(s) failed`));
        return;
      }
      resolve();
    });
  });
