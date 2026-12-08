import { readFileSync } from 'node:fs';

export const VERSION: string = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')).version;

export const USAGE = `Usage:
  jat auth login --site <name>.atlassian.net --email <email> [--allow-silent-read]
  jat auth status
  jat auth logout
  jat list <KEY> [--json]
  jat get <KEY> [--out <dir>] [--filter <text>] [--max-size <MB>] [--json]
  jat upload <KEY> <file>... [--json]
  jat --version

The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): npx skills add hungnb94/jira-cli --skill jira-attachments
`;

export const RUST_PORTED: readonly string[] = ['version', 'help', 'unknown-command', 'unknown-option'];

export interface Case {
  command: string;
  name: string;
  args: string[];
  expect: { code?: number; out?: string | RegExp; err?: string | RegExp };
}

const VERSION_OUTPUT = { code: 0, out: `${VERSION}\n`, err: '' };

export const CASES: Case[] = [
  { command: 'version', name: '--version prints the package version', args: ['--version'], expect: VERSION_OUTPUT },
  { command: 'version', name: '-V is the short form of --version', args: ['-V'], expect: VERSION_OUTPUT },
  { command: 'version', name: '--version wins over a command', args: ['list', 'PROJ-1', '--version'], expect: VERSION_OUTPUT },

  ...[['--help'], ['-h'], []].map((args): Case => ({
    command: 'help',
    name: `${args.length ? args.join(' ') : 'no arguments'} prints the usage`,
    args,
    expect: { code: 0, out: USAGE, err: '' },
  })),
  { command: 'help', name: 'help lists the version flag', args: ['--help'], expect: { out: /jat --version/ } },

  ...[['nope'], ['auth'], ['auth', 'nope']].map((args): Case => ({
    command: 'unknown-command',
    name: `${args.join(' ')} prints the usage to stderr and exits 2`,
    args,
    expect: { code: 2, out: '', err: USAGE },
  })),

  {
    command: 'unknown-option',
    name: 'an unknown option exits 1',
    args: ['list', 'PROJ-1', '--nope'],
    expect: { code: 1, err: /^jat: Unknown option '--nope'/ },
  },

  ...(
    [
      ['list', ['list', 'bad'], 'jat: Invalid Jira key: BAD\n'],
      ['get', ['get', 'bad'], 'jat: Invalid Jira key: BAD\n'],
      ['get', ['get', 'PROJ-1', '--max-size', '0'], 'jat: --max-size must be a positive number of MB\n'],
      [
        'auth',
        ['auth', 'login', '--site', 'example.com', '--email', 'me@example.com'],
        'jat: --site must look like <name>.atlassian.net\n',
      ],
      ['auth', ['auth', 'login', '--site', 'acme.atlassian.net'], 'jat: --email is required\n'],
    ] as const
  ).map(([command, args, err]): Case => ({
    command,
    name: `exit code for invalid input: jat ${args.join(' ')}`,
    args: [...args],
    expect: { code: 1, out: '', err },
  })),
];
