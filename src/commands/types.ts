import { parseArgs, type ParseArgsConfig } from 'node:util';

export const OPTIONS = {
  site: { type: 'string' },
  email: { type: 'string' },
  'allow-silent-read': { type: 'boolean', default: false },
  out: { type: 'string' },
  filter: { type: 'string' },
  'max-size': { type: 'string' },
  json: { type: 'boolean', default: false },
  check: { type: 'boolean', default: false },
  force: { type: 'boolean', default: false },
  help: { type: 'boolean', short: 'h', default: false },
  version: { type: 'boolean', short: 'V', default: false },
} as const satisfies ParseArgsConfig['options'];

export function parse(argv: string[]) {
  const parsed = parseArgs({ args: argv, options: OPTIONS, allowPositionals: true });
  if (parsed.positionals[0] !== 'update') {
    const misplaced = (['check', 'force'] as const).find((name) => parsed.values[name]);
    if (misplaced) {
      const raw = `--${misplaced}`;
      throw new TypeError(
        `Unknown option '${raw}'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- ${JSON.stringify(raw)}`,
      );
    }
  }
  return parsed;
}

// Derived from the same parse() call main() uses, so the command handlers' type cannot drift from it.
export type Values = ReturnType<typeof parse>['values'];

export interface Io {
  out(line: string): void;
  err(line: string): void;
}
