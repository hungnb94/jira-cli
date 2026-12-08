import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';

const { version } = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
const cargoToml = await readFile(new URL('../rust/Cargo.toml', import.meta.url), 'utf8');

function cargoPackageVersion(toml: string): string | undefined {
  const packageTable = toml.match(/^\[package\]\r?\n([\s\S]*?)(?=^\[|(?![\s\S]))/m)?.[1] ?? '';
  return packageTable.match(/^version\s*=\s*"([^"]+)"/m)?.[1];
}

test('rust/Cargo.toml has the same version as package.json', () => {
  assert.equal(cargoPackageVersion(cargoToml), version);
});
