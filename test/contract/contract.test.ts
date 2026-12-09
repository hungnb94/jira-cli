import assert from 'node:assert/strict';
import { test } from 'node:test';
import { CASES, RUST_PORTED } from './cases.js';
import { JAT_BIN, prepareLogin, runJat } from './jat.js';

for (const { command, name, args, login, expect } of CASES) {
  const skip = JAT_BIN !== undefined && !RUST_PORTED.includes(command) && `'${command}' is not ported to Rust yet`;
  test(`${command}: ${name}`, { skip }, () => {
    const result = runJat(args, login ? prepareLogin(login.name, login) : {});
    for (const stream of ['code', 'out', 'err'] as const) {
      const expected = expect[stream];
      if (expected === undefined) continue;
      if (expected instanceof RegExp) assert.match(String(result[stream]), expected, stream);
      else assert.equal(result[stream], expected, stream);
    }
  });
}
