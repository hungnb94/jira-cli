import { spawnSync } from 'node:child_process';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export interface JatResult {
  code: number | null;
  out: string;
  err: string;
}

export const JAT_BIN = process.env.JAT_BIN || undefined;

const REPO_ROOT = fileURLToPath(new URL('../../', import.meta.url));
const NODE_SOURCE_BIN = join(REPO_ROOT, 'src', 'bin.ts');
const MISSING_CONFIG_DIR = join(tmpdir(), 'jat-contract-no-config');

export function runJat(args: string[], env: NodeJS.ProcessEnv = {}): JatResult {
  const [command, commandArgs] = JAT_BIN
    ? [JAT_BIN, args]
    : [process.execPath, ['--import', 'tsx', NODE_SOURCE_BIN, ...args]];
  const result = spawnSync(command, commandArgs, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    env: {
      ...process.env,
      XDG_CONFIG_HOME: MISSING_CONFIG_DIR,
      JAT_CONFIG: join(MISSING_CONFIG_DIR, 'config.json'),
      ...env,
    },
  });
  if (result.error) throw result.error;
  return { code: result.status, out: result.stdout, err: result.stderr };
}

export interface LoginState {
  store: string;
  token: boolean;
}

export const LOGIN_EMAIL = 'me@example.com';

/** Config home for a case; both builds must print paths under it the same way. */
export function caseConfigHome(name: string): string {
  return join(tmpdir(), `jat-contract-${name}`);
}

/** Rebuilds the config home before every run, since logout changes it. */
export function prepareLogin(name: string, { store, token }: LoginState): NodeJS.ProcessEnv {
  const home = caseConfigHome(name);
  const dir = join(home, 'jat');
  rmSync(home, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  const config = { site: 'acme.atlassian.net', email: LOGIN_EMAIL, apiBase: 'https://acme.atlassian.net', store, silentRead: true };
  writeFileSync(join(dir, 'config.json'), `${JSON.stringify(config, null, 2)}\n`);
  if (token) writeFileSync(join(dir, 'token.json'), `${JSON.stringify({ accounts: { [LOGIN_EMAIL]: 'contract-token' } })}\n`);
  return { XDG_CONFIG_HOME: home, JAT_CONFIG: join(dir, 'config.json') };
}
