import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, mkdtempSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, test } from 'node:test';
// @ts-expect-error plain ESM script without type declarations
import * as pr from '../scripts/package-release.mjs';

const script = new URL('../scripts/package-release.mjs', import.meta.url).pathname;

function tempDir(): string {
  return mkdtempSync(join(tmpdir(), 'package-release-'));
}

function fakeBinary(dir: string, name: string): string {
  const path = join(dir, name);
  writeFileSync(path, '#!/bin/sh\necho jat 0.0.0\n');
  chmodSync(path, 0o755);
  return path;
}

describe('assetName', () => {
  test('uses tar.gz for unix targets', () => {
    assert.equal(pr.assetName('x86_64-unknown-linux-musl'), 'jat-x86_64-unknown-linux-musl.tar.gz');
    assert.equal(pr.assetName('aarch64-apple-darwin'), 'jat-aarch64-apple-darwin.tar.gz');
  });

  test('uses zip for windows targets', () => {
    assert.equal(pr.assetName('x86_64-pc-windows-msvc'), 'jat-x86_64-pc-windows-msvc.zip');
  });
});

describe('binaryName', () => {
  test('adds .exe only on windows', () => {
    assert.equal(pr.binaryName('x86_64-pc-windows-msvc'), 'jat.exe');
    assert.equal(pr.binaryName('aarch64-unknown-linux-musl'), 'jat');
  });
});

describe('sumsFile', () => {
  test('formats sha256sum lines sorted by name', () => {
    const text = pr.sumsFile([
      { name: 'b.zip', hex: 'bb' },
      { name: 'a.tar.gz', hex: 'aa' },
    ]);
    assert.equal(text, 'aa  a.tar.gz\nbb  b.zip\n');
  });
});

describe('pack', () => {
  test('writes a tar.gz holding only an executable jat at the root', () => {
    const dir = tempDir();
    const bin = fakeBinary(dir, 'built-jat');
    const out = join(dir, 'out');
    execFileSync('node', [script, 'pack', '--target', 'aarch64-apple-darwin', '--bin', bin, '--out', out]);
    const archive = join(out, 'jat-aarch64-apple-darwin.tar.gz');
    assert.deepEqual(execFileSync('tar', ['-tzf', archive], { encoding: 'utf8' }).trim().split('\n'), ['jat']);
    const extract = join(dir, 'x');
    execFileSync('mkdir', [extract]);
    execFileSync('tar', ['-xzf', archive, '-C', extract]);
    assert.equal(readFileSync(join(extract, 'jat'), 'utf8'), readFileSync(bin, 'utf8'));
    assert.ok(statSync(join(extract, 'jat')).mode & 0o100);
  });

  test('writes a zip holding only jat.exe at the root', () => {
    const dir = tempDir();
    const bin = fakeBinary(dir, 'jat.exe');
    const out = join(dir, 'out');
    execFileSync('node', [script, 'pack', '--target', 'x86_64-pc-windows-msvc', '--bin', bin, '--out', out]);
    const archive = join(out, 'jat-x86_64-pc-windows-msvc.zip');
    assert.deepEqual(execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' }).trim().split('\n'), ['jat.exe']);
    assert.equal(execFileSync('unzip', ['-p', archive, 'jat.exe'], { encoding: 'utf8' }), readFileSync(bin, 'utf8'));
    execFileSync('unzip', ['-tq', archive]);
  });
});

describe('sums', () => {
  test('writes SHA256SUMS that sha256sum -c accepts', () => {
    const dir = tempDir();
    writeFileSync(join(dir, 'jat-b.zip'), 'b');
    writeFileSync(join(dir, 'jat-a.tar.gz'), 'a');
    execFileSync('node', [script, 'sums', '--dir', dir]);
    const lines = readFileSync(join(dir, 'SHA256SUMS'), 'utf8').trim().split('\n');
    assert.deepEqual(lines.map((l) => l.split('  ')[1]), ['jat-a.tar.gz', 'jat-b.zip']);
    assert.match(lines[0], /^[0-9a-f]{64} {2}jat-a\.tar\.gz$/);
    execFileSync('shasum', ['-a', '256', '-c', 'SHA256SUMS'], { cwd: dir });
    assert.deepEqual(readdirSync(dir).sort(), ['SHA256SUMS', 'jat-a.tar.gz', 'jat-b.zip']);
  });

  test('fails when the directory has no archives', () => {
    const dir = tempDir();
    assert.throws(() => execFileSync('node', [script, 'sums', '--dir', dir], { stdio: 'pipe' }));
  });
});

describe('parseArgs', () => {
  test('reads flag and value pairs', () => {
    assert.deepEqual(pr.parseArgs(['--target', 't', '--bin', 'b']), { target: 't', bin: 'b' });
  });

  test('rejects a flag whose value is missing before the next flag', () => {
    assert.throws(() => pr.parseArgs(['--target', '--bin', 'b']), /--target needs a value/);
  });

  test('rejects a trailing flag without a value', () => {
    assert.throws(() => pr.parseArgs(['--bin', 'b', '--out']), /--out needs a value/);
  });

  test('rejects an argument that is not a flag', () => {
    assert.throws(() => pr.parseArgs(['target', 't']), /Unexpected argument 'target'/);
  });
});

describe('names', () => {
  test('lists every target asset and SHA256SUMS', () => {
    const out = execFileSync('node', [script, 'names'], { encoding: 'utf8' }).trim().split('\n');
    assert.deepEqual(out, [...pr.TARGETS.map(pr.assetName), 'SHA256SUMS']);
  });

  test('TARGETS match the build matrix in release-assets.yml', () => {
    const workflow = readFileSync(new URL('../.github/workflows/release-assets.yml', import.meta.url), 'utf8');
    const matrix = [...workflow.matchAll(/^\s+- target: (\S+)$/gm)].map((m) => m[1]);
    assert.deepEqual([...matrix].sort(), [...pr.TARGETS].sort());
  });
});

describe('missingAssets', () => {
  const all: string[] = pr.releaseAssetNames();

  test('is empty when every asset is present', () => {
    assert.deepEqual(pr.missingAssets(all), []);
  });

  test('lists a missing archive and SHA256SUMS', () => {
    const have = all.filter((name) => name !== 'jat-aarch64-apple-darwin.tar.gz' && name !== 'SHA256SUMS');
    assert.deepEqual(pr.missingAssets(have), ['jat-aarch64-apple-darwin.tar.gz', 'SHA256SUMS']);
  });

  test('ignores extra assets', () => {
    assert.deepEqual(pr.missingAssets([...all, 'notes.txt']), []);
  });
});

describe('missing command', () => {
  function run(existing: string[]) {
    const file = join(tempDir(), 'existing');
    writeFileSync(file, existing.join('\n') + '\n\n');
    return spawnSync('node', [script, 'missing', '--existing', file], { encoding: 'utf8' });
  }

  test('exits 0 and prints nothing when nothing is missing', () => {
    const result = run(pr.releaseAssetNames());
    assert.equal(result.status, 0);
    assert.equal(result.stdout, '');
  });

  test('exits 1 and prints each missing name', () => {
    const result = run(pr.releaseAssetNames().slice(2));
    assert.equal(result.status, 1);
    assert.deepEqual(result.stdout.trim().split('\n'), pr.releaseAssetNames().slice(0, 2));
  });

  test('needs --existing', () => {
    const result = spawnSync('node', [script, 'missing'], { encoding: 'utf8' });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /missing needs --existing/);
  });
});

function workflow(name: string): string {
  return readFileSync(new URL(`../.github/workflows/${name}`, import.meta.url), 'utf8');
}

function job(text: string, name: string): string {
  const match = text.match(new RegExp(`^  ${name}:\\n([\\s\\S]*?)(?=^  [\\w-]+:\\n|(?![\\s\\S]))`, 'm'));
  assert.ok(match, `job ${name} not found`);
  return match[1];
}

describe('release-assets.yml', () => {
  const text = workflow('release-assets.yml');

  test('is a reusable workflow taking tag and sha', () => {
    assert.match(text, /^on:\n {2}workflow_call:/m);
    assert.match(text, /tag:\n[\s\S]*?required: true/);
    assert.match(text, /sha:\n[\s\S]*?required: true/);
  });

  test('verify-assets always runs and fails on missing assets', () => {
    const verify = job(text, 'verify-assets');
    assert.match(verify, /if: \$\{\{ always\(\)/);
    assert.match(verify, /exit 1/);
  });

  test('publish-assets runs after a failed build leg', () => {
    const publish = job(text, 'publish-assets');
    assert.match(publish, /if: \$\{\{ !cancelled\(\)/);
    assert.doesNotMatch(publish, /needs\.build\.result == 'success'/);
  });

  test('downloads from the Release only after finding jat- assets there', () => {
    const publish = job(text, 'publish-assets');
    const guard = publish.indexOf("grep -q '^jat-'");
    const download = publish.indexOf('gh release download');
    assert.ok(guard > -1 && download > guard);
    assert.match(publish, /shopt -s nullglob/);
  });

  test('publish-assets serializes uploads per tag without cancelling', () => {
    const publish = job(text, 'publish-assets');
    assert.match(publish, /group: release-assets-\$\{\{ inputs\.tag \}\}\n\s+cancel-in-progress: false/);
  });

  test('every gh release upload and download targets "${TAG}"', () => {
    const commands = text.match(/gh release (upload|download) .*/g) ?? [];
    assert.ok(commands.length >= 2);
    for (const command of commands) assert.match(command, /gh release (upload|download) "\$\{TAG\}"/);
    assert.match(text, /TAG: \$\{\{ inputs\.tag \}\}/);
  });
});

describe('release.yml', () => {
  const text = workflow('release.yml');

  test('calls release-assets.yml and has no build job of its own', () => {
    assert.match(text, /uses: \.\/\.github\/workflows\/release-assets\.yml/);
    assert.doesNotMatch(text, /^ {2}build:/m);
  });
});

describe('release-assets-repair.yml', () => {
  const text = workflow('release-assets-repair.yml');

  test('runs on a schedule and by hand', () => {
    assert.match(text, /^ {2}schedule:\n {4}- cron:/m);
    assert.match(text, /^ {2}workflow_dispatch:/m);
  });

  test('targets the latest release and calls release-assets.yml', () => {
    assert.match(text, /gh release view --repo "\$\{GITHUB_REPOSITORY\}" --json tagName/);
    assert.match(text, /uses: \.\/\.github\/workflows\/release-assets\.yml/);
  });

  test('does not share the release concurrency group', () => {
    assert.match(text, /^concurrency:\n {2}group: release-assets-repair$/m);
    assert.doesNotMatch(text, /group: release$/m);
  });

  test('never publishes, tags, creates a Release or runs the release guard', () => {
    for (const forbidden of ['npm publish', 'release-guard', 'git tag', 'action-gh-release', 'gh release create']) {
      assert.ok(!text.includes(forbidden), `contains ${forbidden}`);
    }
  });
});
