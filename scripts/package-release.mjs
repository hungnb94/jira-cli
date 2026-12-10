#!/usr/bin/env node
// Packs release binaries into the fixed asset names that install.sh and
// `jat update` download from `releases/latest/download/<asset>`.
//
// Usage (CI):
//   node scripts/package-release.mjs pack --target <triple> --bin <path> --out <dir>
//   node scripts/package-release.mjs sums --dir <dir>
//   node scripts/package-release.mjs names
//   node scripts/package-release.mjs missing --existing <file>
//
// Archives are written in plain Node (no system tar/zip) so every runner,
// including Windows with Git Bash's GNU tar, produces the same layout.

import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { crc32, deflateRawSync, gzipSync } from 'node:zlib'

// The build matrix in .github/workflows/release.yml must list the same
// targets; a test checks that.
export const TARGETS = [
  'aarch64-apple-darwin',
  'x86_64-apple-darwin',
  'x86_64-unknown-linux-musl',
  'aarch64-unknown-linux-musl',
  'x86_64-pc-windows-msvc',
]

const SUMS_FILE = 'SHA256SUMS'
const ARCHIVE = /\.(tar\.gz|zip)$/

const isWindows = (target) => target.includes('windows')

export function assetName(target) {
  return `jat-${target}.${isWindows(target) ? 'zip' : 'tar.gz'}`
}

export function binaryName(target) {
  return isWindows(target) ? 'jat.exe' : 'jat'
}

export function sumsFile(entries) {
  return [...entries]
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
    .map(({ hex, name }) => `${hex}  ${name}\n`)
    .join('')
}

export function releaseAssetNames() {
  return [...TARGETS.map(assetName), SUMS_FILE]
}

export function missingAssets(existing) {
  const have = new Set(existing)
  return releaseAssetNames().filter((name) => !have.has(name))
}

function octal(value, width) {
  return value.toString(8).padStart(width - 1, '0') + '\0'
}

export function tarGz(name, data, mtime) {
  const header = Buffer.alloc(512)
  header.write(name, 0)
  header.write(octal(0o755, 8), 100)
  header.write(octal(0, 8), 108)
  header.write(octal(0, 8), 116)
  header.write(octal(data.length, 12), 124)
  header.write(octal(mtime, 12), 136)
  header.fill(' ', 148, 156)
  header.write('0', 156)
  header.write('ustar\0', 257)
  header.write('00', 263)
  let checksum = 0
  for (const byte of header) checksum += byte
  header.write(octal(checksum, 7) + ' ', 148)
  const padding = Buffer.alloc((512 - (data.length % 512)) % 512)
  return gzipSync(Buffer.concat([header, data, padding, Buffer.alloc(1024)]))
}

function dosDateTime(date) {
  const time = (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1)
  const day = ((date.getFullYear() - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate()
  return { time, day }
}

export function zip(name, data, date) {
  const nameBytes = Buffer.from(name)
  const compressed = deflateRawSync(data)
  const crc = crc32(data)
  const { time, day } = dosDateTime(date)

  const local = Buffer.alloc(30)
  local.writeUInt32LE(0x04034b50, 0)
  local.writeUInt16LE(20, 4)
  local.writeUInt16LE(8, 8)
  local.writeUInt16LE(time, 10)
  local.writeUInt16LE(day, 12)
  local.writeUInt32LE(crc, 14)
  local.writeUInt32LE(compressed.length, 18)
  local.writeUInt32LE(data.length, 22)
  local.writeUInt16LE(nameBytes.length, 26)

  const central = Buffer.alloc(46)
  central.writeUInt32LE(0x02014b50, 0)
  central.writeUInt16LE(20, 4)
  central.writeUInt16LE(20, 6)
  central.writeUInt16LE(8, 10)
  central.writeUInt16LE(time, 12)
  central.writeUInt16LE(day, 14)
  central.writeUInt32LE(crc, 16)
  central.writeUInt32LE(compressed.length, 20)
  central.writeUInt32LE(data.length, 24)
  central.writeUInt16LE(nameBytes.length, 28)

  const centralOffset = local.length + nameBytes.length + compressed.length
  const centralSize = central.length + nameBytes.length
  const end = Buffer.alloc(22)
  end.writeUInt32LE(0x06054b50, 0)
  end.writeUInt16LE(1, 8)
  end.writeUInt16LE(1, 10)
  end.writeUInt32LE(centralSize, 12)
  end.writeUInt32LE(centralOffset, 16)

  return Buffer.concat([local, nameBytes, compressed, central, nameBytes, end])
}

export function pack({ target, bin, out }) {
  const data = readFileSync(bin)
  const name = binaryName(target)
  const now = new Date()
  const archive = isWindows(target) ? zip(name, data, now) : tarGz(name, data, Math.floor(now.getTime() / 1000))
  mkdirSync(out, { recursive: true })
  const path = join(out, assetName(target))
  writeFileSync(path, archive)
  return path
}

const sha256 = (path) => createHash('sha256').update(readFileSync(path)).digest('hex')

export function sums({ dir }) {
  const names = readdirSync(dir).filter((name) => ARCHIVE.test(name))
  if (names.length === 0) throw new Error(`No release archives in ${dir}.`)
  const path = join(dir, SUMS_FILE)
  writeFileSync(path, sumsFile(names.map((name) => ({ name, hex: sha256(join(dir, name)) }))))
  verifySums(dir)
  return path
}

export function verifySums(dir) {
  const lines = readFileSync(join(dir, SUMS_FILE), 'utf8').trim().split('\n')
  for (const line of lines) {
    const [hex, name] = line.split('  ')
    if (basename(name) !== name || sha256(join(dir, name)) !== hex) {
      throw new Error(`${SUMS_FILE} check failed for ${name}.`)
    }
  }
}

export function parseArgs(argv) {
  const args = {}
  for (let i = 0; i < argv.length; i += 2) {
    const flag = argv[i]
    const value = argv[i + 1]
    if (!flag.startsWith('--')) throw new Error(`Unexpected argument '${flag}'.`)
    if (value === undefined || value.startsWith('--')) throw new Error(`${flag} needs a value.`)
    args[flag.slice(2)] = value
  }
  return args
}

function main() {
  const [command, ...rest] = process.argv.slice(2)
  try {
    const args = parseArgs(rest)
    if (command === 'pack') {
      for (const key of ['target', 'bin', 'out']) if (!args[key]) throw new Error(`pack needs --${key}.`)
      console.log(pack({ target: args.target, bin: resolve(args.bin), out: resolve(args.out) }))
    } else if (command === 'sums') {
      if (!args.dir) throw new Error('sums needs --dir.')
      console.log(readFileSync(sums({ dir: resolve(args.dir) }), 'utf8'))
    } else if (command === 'names') {
      console.log(releaseAssetNames().join('\n'))
    } else if (command === 'missing') {
      if (!args.existing) throw new Error('missing needs --existing.')
      const existing = readFileSync(resolve(args.existing), 'utf8').split('\n').filter(Boolean)
      const missing = missingAssets(existing)
      if (missing.length > 0) {
        console.log(missing.join('\n'))
        return 1
      }
    } else {
      throw new Error(`Unknown command '${command ?? ''}'. Use pack, sums, names or missing.`)
    }
    return 0
  } catch (error) {
    console.error(`[ERROR] ${error instanceof Error ? error.message : String(error)}`)
    return 1
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main())
}
