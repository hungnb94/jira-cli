import { spawnSync } from 'node:child_process';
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
