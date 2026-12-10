import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { caseConfigHome, LOGIN_EMAIL, type LoginState } from './jat.js';

export const VERSION: string = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')).version;

export const USAGE = `Usage:
  jat auth login --site <name>.atlassian.net --email <email> [--allow-silent-read]
  jat auth status
  jat auth logout
  jat list <KEY> [--json]
  jat get <KEY> [--out <dir>] [--filter <text>] [--max-size <MB>] [--json]
  jat upload <KEY> <file>... [--json]
  jat update [--check] [<version>] [--force]
  jat --version

The API token is read from a hidden prompt (or the first line of stdin) and stored only in the OS credential
store: macOS Keychain, a DPAPI-encrypted file on Windows, or the Secret Service keyring on Linux (with a 0600
file as the fallback when no keyring is running).

Add the agent skill (Claude Code, Cursor, Codex …): npx skills add hungnb94/jira-cli --skill jira-attachments
`;

export const RUST_PORTED: readonly string[] = ['version', 'help', 'unknown-command', 'unknown-option', 'auth', 'auth status', 'auth logout', 'list', 'get', 'upload'];

export interface Case {
  command: string;
  name: string;
  args: string[];
  login?: { name: string } & LoginState;
  expect: { code?: number; out?: string | RegExp; err?: string | RegExp };
}

const tokenFile = (name: string): string => join(caseConfigHome(name), 'jat', 'token.json');

const fileStatus = (name: string, stored: 'yes' | 'no'): string =>
  [
    'site: acme.atlassian.net',
    `email: ${LOGIN_EMAIL}`,
    'api: https://acme.atlassian.net',
    `token store: plaintext file ${tokenFile(name)}`,
    'silent read: yes',
    `token stored: ${stored}`,
    '',
  ].join('\n');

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

  ...[['update'], ['update', '--check'], ['update', '1.2.3', '--force']].map((args): Case => ({
    command: 'update-npm',
    name: `${args.join(' ')} prints the npm hint and exits 1`,
    args,
    expect: { code: 1, out: '', err: /npm install -g @hungnb94\/jat@latest/ },
  })),

  {
    command: 'unknown-option',
    name: 'an unknown option exits 1',
    args: ['list', 'PROJ-1', '--nope'],
    expect: { code: 1, err: /^jat: Unknown option '--nope'/ },
  },

  ...['--check', '--force'].map((option): Case => ({
    command: 'unknown-option',
    name: `${option} is unknown outside jat update`,
    args: ['list', 'PROJ-1', option],
    expect: { code: 1, out: '', err: new RegExp(`^jat: Unknown option '${option}'`) },
  })),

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
      ['upload', ['upload', 'PROJ-1'], 'jat: No files to upload\n'],
      ['upload', ['upload', 'nope', 'a.log'], 'jat: Invalid Jira key: NOPE\n'],
      ['upload', ['upload', 'PROJ-1', 'missing-upload.log'], 'jat: File not found: missing-upload.log\n'],
    ] as const
  ).map(([command, args, err]): Case => ({
    command,
    name: `exit code for invalid input: jat ${args.join(' ')}`,
    args: [...args],
    expect: { code: 1, out: '', err },
  })),

  ...([['list', 'PROJ-1'], ['get', 'PROJ-1'], ['upload', 'PROJ-1', 'package.json']] as const).map(([command, ...rest]): Case => ({
    command,
    name: 'not logged in exits 1',
    args: [command, ...rest],
    expect: { code: 1, out: '', err: 'jat: Not logged in. Run: jat auth login --site <name>.atlassian.net --email <email>\n' },
  })),
  { command: 'auth status', name: 'not logged in exits 1', args: ['auth', 'status'], expect: { code: 1, out: 'Not logged in.\n', err: '' } },
  { command: 'auth logout', name: 'not logged in exits 0', args: ['auth', 'logout'], expect: { code: 0, out: 'Not logged in.\n', err: '' } },
  ...(['status', 'logout'] as const).map((sub): Case => ({
    command: `auth ${sub}`,
    name: 'an unknown store exits 1',
    args: ['auth', sub],
    login: { name: `unknown-store-${sub}`, store: 'nope', token: false },
    expect: { code: 1, out: '', err: 'jat: Unknown credential store: nope\n' },
  })),
  {
    command: 'auth status',
    name: 'a token in the file store',
    args: ['auth', 'status'],
    login: { name: 'file-status-yes', store: 'file', token: true },
    expect: { code: 0, out: fileStatus('file-status-yes', 'yes'), err: '' },
  },
  {
    command: 'auth status',
    name: 'no token in the file store exits 1',
    args: ['auth', 'status'],
    login: { name: 'file-status-no', store: 'file', token: false },
    expect: { code: 1, out: fileStatus('file-status-no', 'no'), err: '' },
  },
  {
    command: 'auth logout',
    name: 'removes the token from the file store',
    args: ['auth', 'logout'],
    login: { name: 'file-logout-yes', store: 'file', token: true },
    expect: { code: 0, out: `Token removed from plaintext file ${tokenFile('file-logout-yes')}.\n`, err: '' },
  },
  {
    command: 'auth logout',
    name: 'no token in the file store',
    args: ['auth', 'logout'],
    login: { name: 'file-logout-no', store: 'file', token: false },
    expect: { code: 0, out: 'No token was stored.\n', err: '' },
  },
];
