import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, test } from 'node:test';
// @ts-expect-error plain ESM script without type declarations
import * as pr from '../scripts/package-release.mjs';

const installSh = new URL('../install.sh', import.meta.url).pathname;
const repo = 'https://github.com/hungnb94/jira-cli/releases';

function executable(path: string, body: string): void {
  writeFileSync(path, body);
  chmodSync(path, 0o755);
}

function fixtures(dir: string, version: string, corruptSums = false, emptySums = false): void {
  mkdirSync(dir, { recursive: true });
  const jat = Buffer.from(`#!/bin/sh\necho "jat ${version}"\n`);
  const entries = [];
  for (const target of pr.TARGETS.filter((t: string) => !t.includes('windows'))) {
    const name = pr.assetName(target);
    const archive = pr.tarGz('jat', jat, 0);
    writeFileSync(join(dir, name), archive);
    const hex = corruptSums ? '0'.repeat(64) : createHash('sha256').update(archive).digest('hex');
    entries.push({ name, hex });
  }
  writeFileSync(join(dir, 'SHA256SUMS'), emptySums ? '' : pr.sumsFile(entries));
}

interface Run {
  status: number | null;
  out: string;
  home: string;
  dir: string;
  urls: string[];
}

const tools = ['sh', 'mkdir', 'mktemp', 'rm', 'awk', 'cut', 'shasum', 'sha256sum', 'perl', 'tar', 'chmod', 'cp', 'mv', 'cat', 'gzip'];

function isolatedTools(bin: string): void {
  for (const tool of tools) {
    const found = ['/usr/bin', '/bin'].map((d) => join(d, tool)).find((p) => existsSync(p));
    if (found) symlinkSync(found, join(bin, tool));
  }
}

interface RunOpts {
  env?: Record<string, string>;
  version?: string;
  corrupt?: boolean;
  emptySums?: boolean;
  home?: string;
  inPath?: boolean;
  downloader?: 'curl' | 'wget' | 'none';
  failCopy?: boolean;
}

function run(os: string, cpu: string, opts: RunOpts = {}): Run {
  const root = mkdtempSync(join(tmpdir(), 'install-sh-'));
  const bin = join(root, 'bin');
  mkdirSync(bin);
  const files = join(root, 'files');
  fixtures(files, opts.version ?? '1.2.3', opts.corrupt, opts.emptySums);
  const log = join(root, 'urls.log');
  executable(join(bin, 'uname'), `#!/bin/sh\ncase "$1" in -s) echo ${os} ;; -m) echo ${cpu} ;; esac\n`);
  const downloader = opts.downloader ?? 'curl';
  if (downloader === 'wget') {
    executable(
      join(bin, 'wget'),
      `#!/bin/sh
echo "$3" >> '${log}'
src='${files}'/\${3##*/}
[ -f "$src" ] || exit 8
cp "$src" "$2"
`,
    );
  }
  if (downloader === 'curl') executable(
    join(bin, 'curl'),
    `#!/bin/sh
out=
while [ $# -gt 1 ]; do
  [ "$1" = -o ] && { out=$2; shift; }
  shift
done
echo "$1" >> '${log}'
src='${files}'/\${1##*/}
[ -f "$src" ] || exit 22
cp "$src" "$out"
`,
  );
  if (opts.failCopy) executable(
    join(bin, 'cp'),
    `#!/bin/sh
case "$2" in
  *jat.new) echo partial > "$2"; exit 1 ;;
esac
exec /bin/cp "$@"
`,
  );
  const home = opts.home ?? join(root, 'home');
  mkdirSync(home, { recursive: true });
  const dir = opts.env?.JAT_INSTALL_DIR ?? join(home, '.local', 'bin');
  const isolated = opts.downloader !== undefined;
  if (isolated) isolatedTools(bin);
  const path = `${bin}:${opts.inPath ? `${dir}:` : ''}${isolated ? '' : '/usr/bin:/bin:/usr/sbin:/sbin'}`.replace(/:$/, '');
  const r = spawnSync('sh', [installSh], { env: { HOME: home, PATH: path, ...opts.env }, encoding: 'utf8' });
  const urls = existsSync(log) ? readFileSync(log, 'utf8').trim().split('\n') : [];
  return { status: r.status, out: r.stdout + r.stderr, home, dir, urls };
}

function version(path: string): string {
  return spawnSync(path, [], { encoding: 'utf8' }).stdout.trim();
}

describe('install.sh', () => {
  const cases: [string, string, string][] = [
    ['Darwin', 'arm64', 'aarch64-apple-darwin'],
    ['Darwin', 'x86_64', 'x86_64-apple-darwin'],
    ['Linux', 'x86_64', 'x86_64-unknown-linux-musl'],
    ['Linux', 'aarch64', 'aarch64-unknown-linux-musl'],
    ['Linux', 'arm64', 'aarch64-unknown-linux-musl'],
  ];
  for (const [os, cpu, target] of cases) {
    test(`maps ${os} ${cpu} to ${target} from the latest release`, () => {
      const r = run(os, cpu);
      assert.equal(r.status, 0, r.out);
      assert.deepEqual(r.urls.sort(), [`${repo}/latest/download/${pr.assetName(target)}`, `${repo}/latest/download/SHA256SUMS`].sort());
      assert.equal(version(join(r.home, '.local', 'bin', 'jat')), 'jat 1.2.3');
    });
  }

  test('downloads the pinned JAT_VERSION', () => {
    const r = run('Linux', 'x86_64', { env: { JAT_VERSION: '0.5.4' }, version: '0.5.4' });
    assert.equal(r.status, 0, r.out);
    assert.ok(r.urls.every((u) => u.startsWith(`${repo}/download/0.5.4/`)), r.urls.join('\n'));
    assert.equal(version(join(r.dir, 'jat')), 'jat 0.5.4');
  });

  test('installs into JAT_INSTALL_DIR', () => {
    const dir = join(mkdtempSync(join(tmpdir(), 'install-dir-')), 'tools');
    const r = run('Darwin', 'arm64', { env: { JAT_INSTALL_DIR: dir } });
    assert.equal(r.status, 0, r.out);
    assert.equal(version(join(dir, 'jat')), 'jat 1.2.3');
    assert.equal(existsSync(join(r.home, '.local', 'bin', 'jat')), false);
  });

  test('refuses a checksum mismatch and leaves the install dir untouched', () => {
    const r = run('Linux', 'x86_64', { corrupt: true });
    assert.notEqual(r.status, 0);
    assert.match(r.out, /checksum/i);
    assert.equal(existsSync(join(r.dir, 'jat')), false);
  });

  test('refuses a SHA256SUMS without a line for the asset and leaves the install dir untouched', () => {
    const r = run('Linux', 'x86_64', { emptySums: true });
    assert.notEqual(r.status, 0);
    assert.match(r.out, /SHA256SUMS has no line/);
    assert.equal(existsSync(join(r.dir, 'jat')), false);
  });

  test('downloads with wget when curl is missing', () => {
    const r = run('Linux', 'x86_64', { downloader: 'wget' });
    assert.equal(r.status, 0, r.out);
    assert.equal(r.urls.length, 2, r.urls.join('\n'));
    assert.equal(version(join(r.dir, 'jat')), 'jat 1.2.3');
  });

  test('fails with a message when neither curl nor wget exists', () => {
    const r = run('Linux', 'x86_64', { downloader: 'none' });
    assert.notEqual(r.status, 0);
    assert.match(r.out, /need curl or wget/);
    assert.equal(existsSync(join(r.dir, 'jat')), false);
  });

  test('removes its temp dir when the install fails', () => {
    const tmp = mkdtempSync(join(tmpdir(), 'install-tmp-'));
    const r = run('Linux', 'x86_64', { corrupt: true, env: { TMPDIR: tmp } });
    assert.notEqual(r.status, 0);
    assert.deepEqual(readdirSync(tmp), []);
  });

  test('removes the partial jat.new when copying into the install dir fails', () => {
    const r = run('Linux', 'x86_64', { failCopy: true });
    assert.notEqual(r.status, 0);
    assert.match(r.out, /could not install/);
    assert.equal(existsSync(join(r.dir, 'jat.new')), false);
    assert.equal(existsSync(join(r.dir, 'jat')), false);
  });

  test('names the OS and CPU when the platform is unsupported', () => {
    const r = run('FreeBSD', 'riscv64');
    assert.notEqual(r.status, 0);
    assert.match(r.out, /FreeBSD/);
    assert.match(r.out, /riscv64/);
    assert.equal(existsSync(r.dir), false);
  });

  test('replaces an existing binary on rerun', () => {
    const first = run('Linux', 'x86_64', { version: '1.0.0' });
    assert.equal(first.status, 0, first.out);
    const second = run('Linux', 'x86_64', { version: '2.0.0', home: first.home });
    assert.equal(second.status, 0, second.out);
    assert.equal(version(join(first.dir, 'jat')), 'jat 2.0.0');
  });

  test('prints a PATH hint only when the install dir is not on PATH', () => {
    assert.match(run('Linux', 'x86_64').out, /export PATH=/);
    assert.doesNotMatch(run('Linux', 'x86_64', { inPath: true }).out, /export PATH=/);
  });
});

describe('install.sh target contract', () => {
  test('case arms cover exactly the non-Windows release TARGETS', () => {
    const script = readFileSync(installSh, 'utf8');
    const armTargets = new Set([...script.matchAll(/\)\s*echo\s+([a-z0-9_]+-[a-z0-9_-]+)\s*;;/g)].map((m) => m[1]));
    const releaseTargets = new Set(pr.TARGETS.filter((t: string) => !t.includes('windows')));
    assert.deepEqual([...armTargets].sort(), [...releaseTargets].sort());
  });
});
