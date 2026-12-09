import assert from 'node:assert/strict';
import { test } from 'node:test';
import { main } from '../src/cli.js';
import type { CredentialStores } from '../src/credential-store/types.js';

const NO_STORES: CredentialStores = {
  byId: () => assert.fail('no store expected'),
  candidates: () => assert.fail('no store expected'),
};

async function run(argv: string[]) {
  let out = '';
  let err = '';
  const code = await main(argv, {
    stdout: { write: (s) => (out += s) },
    stderr: { write: (s) => (err += s) },
    stores: NO_STORES,
  });
  return { code, out, err };
}

test('invalid input fails before any credential store is touched', async () => {
  const cases: [string[], string][] = [
    [['list', 'bad'], 'jat: Invalid Jira key: BAD\n'],
    [['get', 'bad'], 'jat: Invalid Jira key: BAD\n'],
    [['get', 'PROJ-1', '--max-size', '0'], 'jat: --max-size must be a positive number of MB\n'],
    [['auth', 'login', '--site', 'example.com', '--email', 'me@example.com'], 'jat: --site must look like <name>.atlassian.net\n'],
    [['auth', 'login', '--site', 'acme.atlassian.net'], 'jat: --email is required\n'],
  ];
  for (const [argv, err] of cases) {
    assert.deepEqual(await run(argv), { code: 1, out: '', err }, argv.join(' '));
  }
});

test('--version and --help never touch a credential store', async () => {
  for (const argv of [['--version'], ['--help']]) {
    assert.equal((await run(argv)).code, 0, argv.join(' '));
  }
});
