'use strict';

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { stageAndPackNpmPackages } from '../stage-npm-packages.mjs';
import {
  APP_PACKAGE,
  PLATFORM_PACKAGES,
  REPO_ROOT,
  expectedTarballFilename,
  parseCargoWorkspaceVersion,
  parseTgzEntries,
  verifyNpmTarballs,
  verifySingleTarball,
} from '../verify-npm-packages.mjs';

const ACTIVE_VERSION = parseCargoWorkspaceVersion(path.join(REPO_ROOT, 'Cargo.toml'));
const ACTIVE_TAG = `v${ACTIVE_VERSION}`;

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function buildSyntheticTgz(entries) {
  const blocks = [];
  for (const entry of entries) {
    const header = Buffer.alloc(512, 0);
    const data = Buffer.isBuffer(entry.data) ? entry.data : Buffer.from(entry.data || '', 'utf8');
    const mode = entry.mode ?? 0o644;
    const typeflag = entry.typeflag ?? '0';

    // Handle paths > 100 chars via PAX extended header if needed
    const pathBytes = Buffer.from(entry.path, 'utf8');
    if (pathBytes.length <= 100) {
      pathBytes.copy(header, 0);
    } else {
      const paxLine = `path=${entry.path}\n`;
      const fullLen = Buffer.byteLength(`${paxLine.length + 3} ${paxLine}`, 'utf8');
      const paxPayload = Buffer.from(`${fullLen} ${paxLine}`, 'utf8');
      const paxHeader = Buffer.alloc(512, 0);
      Buffer.from('PaxHeader/entry', 'utf8').copy(paxHeader, 0);
      Buffer.from('0000644\0', 'ascii').copy(paxHeader, 100);
      Buffer.from('0000000\0', 'ascii').copy(paxHeader, 108);
      Buffer.from('0000000\0', 'ascii').copy(paxHeader, 116);
      Buffer.from(`${paxPayload.length.toString(8).padStart(11, '0')}\0`, 'ascii').copy(paxHeader, 124);
      Buffer.from('00000000000\0', 'ascii').copy(paxHeader, 136);
      paxHeader.fill(0x20, 148, 156);
      paxHeader[156] = 'x'.charCodeAt(0);
      Buffer.from('ustar\0', 'ascii').copy(paxHeader, 257);
      Buffer.from('00', 'ascii').copy(paxHeader, 263);
      let paxSum = 0;
      for (let i = 0; i < 512; i += 1) paxSum += paxHeader[i];
      Buffer.from(`${paxSum.toString(8).padStart(6, '0')}\0 `, 'ascii').copy(paxHeader, 148);
      blocks.push(paxHeader);
      const paxPad = Math.ceil(paxPayload.length / 512) * 512;
      const paxData = Buffer.alloc(paxPad, 0);
      paxPayload.copy(paxData, 0);
      blocks.push(paxData);
      pathBytes.subarray(0, 100).copy(header, 0);
    }

    Buffer.from(`${mode.toString(8).padStart(7, '0')}\0`, 'ascii').copy(header, 100);
    Buffer.from('0000000\0', 'ascii').copy(header, 108);
    Buffer.from('0000000\0', 'ascii').copy(header, 116);
    Buffer.from(`${data.length.toString(8).padStart(11, '0')}\0`, 'ascii').copy(header, 124);
    Buffer.from('00000000000\0', 'ascii').copy(header, 136);
    header.fill(0x20, 148, 156);
    header[156] = typeflag.charCodeAt(0);
    Buffer.from('ustar\0', 'ascii').copy(header, 257);
    Buffer.from('00', 'ascii').copy(header, 263);

    let sum = 0;
    for (let i = 0; i < 512; i += 1) sum += header[i];
    Buffer.from(`${sum.toString(8).padStart(6, '0')}\0 `, 'ascii').copy(header, 148);

    blocks.push(header);
    if (data.length > 0) {
      const paddedLen = Math.ceil(data.length / 512) * 512;
      const padded = Buffer.alloc(paddedLen, 0);
      data.copy(padded, 0);
      blocks.push(padded);
    }
  }
  blocks.push(Buffer.alloc(1024, 0));
  return zlib.gzipSync(Buffer.concat(blocks));
}

function createSyntheticPayloadsDir(root) {
  const payloadsDir = path.join(root, 'payloads');

  // Windows payloads
  for (const dir of ['win32-x64', 'win32-arm64']) {
    const p = path.join(payloadsDir, dir, 'token-trace.exe');
    fs.mkdirSync(path.dirname(p), { recursive: true });
    fs.writeFileSync(p, Buffer.from(`MZ-synthetic-${dir}-${ACTIVE_TAG}`));
  }

  // macOS payloads as mode-preserving Token-Trace-app.tar.gz (matching CI artifact layout)
  const fakeIcns = Buffer.concat([Buffer.from('icns', 'ascii'), Buffer.alloc(128, 0x42)]);
  for (const dir of ['darwin-arm64', 'darwin-x64']) {
    const p = path.join(payloadsDir, dir, 'Token-Trace-app.tar.gz');
    fs.mkdirSync(path.dirname(p), { recursive: true });
    const appTgz = buildSyntheticTgz([
      {
        path: 'Token Trace.app/Contents/Info.plist',
        mode: 0o644,
        data: `<plist><dict><key>CFBundleVersion</key><string>${ACTIVE_VERSION}</string></dict></plist>\n`,
      },
      {
        path: 'Token Trace.app/Contents/PkgInfo',
        mode: 0o644,
        data: 'APPL????',
      },
      {
        path: 'Token Trace.app/Contents/Resources/AppIcon.icns',
        mode: 0o644,
        data: fakeIcns,
      },
      {
        path: 'Token Trace.app/Contents/MacOS/token-trace',
        mode: 0o755,
        data: Buffer.from(`MACHO-synthetic-${dir}-${ACTIVE_TAG}`),
      },
      {
        path: 'Token Trace.app/Contents/_CodeSignature/CodeResources',
        mode: 0o644,
        data: '<plist><dict/></plist>\n',
      },
    ]);
    fs.writeFileSync(p, appTgz);
  }

  // Linux payloads as mode-preserving token-trace.tar.gz (matching CI artifact layout)
  for (const dir of ['linux-x64', 'linux-arm64']) {
    const p = path.join(payloadsDir, dir, 'token-trace.tar.gz');
    fs.mkdirSync(path.dirname(p), { recursive: true });
    const linTgz = buildSyntheticTgz([
      {
        path: 'token-trace',
        mode: 0o755,
        data: Buffer.from(`ELF-synthetic-${dir}-${ACTIVE_TAG}`),
      },
    ]);
    fs.writeFileSync(p, linTgz);
  }

  return payloadsDir;
}

test('packaging scripts have LF-only line endings', () => {
  for (const rel of ['scripts/stage-npm-packages.mjs', 'scripts/verify-npm-packages.mjs']) {
    const bytes = fs.readFileSync(path.join(REPO_ROOT, rel));
    assert.equal(bytes.includes(0x0d), false, `${rel} must not contain CR bytes`);
  }
});

test('offline 7-package staging + npm pack + verify-npm-packages succeeds in isolated temp dir', () => {
  assert.equal(ACTIVE_VERSION, '0.6.0');
  assert.equal(ACTIVE_TAG, 'v0.6.0');

  const tmp = makeTempDir('tt-pack-offline-');
  try {
    const payloadsDir = createSyntheticPayloadsDir(tmp);
    const stageDir = path.join(tmp, 'stage');
    const outDir = path.join(tmp, 'tarballs');

    const packManifest = stageAndPackNpmPackages({
      sourceDir: path.join(REPO_ROOT, 'npm'),
      payloadsDir,
      stageDir,
      outDir,
      iconPath: path.join(REPO_ROOT, 'assets', 'icon.png'),
      expectedVersion: ACTIVE_VERSION,
    });

    assert.equal(packManifest.version, ACTIVE_VERSION);
    assert.equal(packManifest.platformPackages.length, 6);
    assert.equal(packManifest.appPackage.name, '@token-trace/app');

    const verifyRes = verifyNpmTarballs({
      tarballsDir: outDir,
      cargoTomlPath: path.join(REPO_ROOT, 'Cargo.toml'),
      sourceDir: path.join(REPO_ROOT, 'npm'),
      expectedTag: ACTIVE_TAG,
      requirePosixModes: process.platform !== 'win32',
      requireMacosCodesign: true,
    });

    assert.equal(verifyRes.ok, true, `Verification failed:\n${verifyRes.errors.join('\n')}`);
    assert.equal(verifyRes.verifiedCount, 7);

    // Double-check macOS tarball contains Token Trace.app entries with spaces preserved
    const macTgz = path.join(outDir, expectedTarballFilename(PLATFORM_PACKAGES[2], ACTIVE_VERSION));
    const macEntries = parseTgzEntries(fs.readFileSync(macTgz)).map((e) => e.path);
    assert.ok(macEntries.includes('package/Token Trace.app/Contents/Info.plist'));
    assert.ok(macEntries.includes('package/Token Trace.app/Contents/MacOS/token-trace'));
    assert.ok(macEntries.includes('package/Token Trace.app/Contents/_CodeSignature/CodeResources'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('verifySingleTarball rejects CRLF shebang, missing 0755 mode, AppleDouble sidecars, missing binary, and version mismatch', () => {
  const tmp = makeTempDir('tt-pack-neg-');
  try {
    const validAppManifest = fs.readFileSync(path.join(REPO_ROOT, 'npm', 'app', 'package.json'), 'utf8');

    // 1. CRLF shebang in @token-trace/app
    const crlfAppTgz = path.join(tmp, 'crlf-app.tgz');
    fs.writeFileSync(
      crlfAppTgz,
      buildSyntheticTgz([
        { path: 'package/package.json', mode: 0o644, data: validAppManifest },
        { path: 'package/README.md', mode: 0o644, data: '# app\n' },
        { path: 'package/bin/token-trace.js', mode: 0o755, data: '#!/usr/bin/env node\r\nconsole.log(1);\r\n' },
        { path: 'package/scripts/postinstall.js', mode: 0o644, data: "'use strict';\n" },
      ])
    );
    const crlfRes = verifySingleTarball({
      tgzPath: crlfAppTgz,
      pkgSpec: APP_PACKAGE,
      expectedVersion: ACTIVE_VERSION,
      requirePosixModes: true,
    });
    assert.equal(crlfRes.ok, false);
    assert.ok(crlfRes.errors.some((e) => /CR \(0x0D\)/.test(e)));

    // 2. Non-0755 mode on bin/token-trace.js under --require-posix-modes
    const badModeAppTgz = path.join(tmp, 'badmode-app.tgz');
    fs.writeFileSync(
      badModeAppTgz,
      buildSyntheticTgz([
        { path: 'package/package.json', mode: 0o644, data: validAppManifest },
        { path: 'package/README.md', mode: 0o644, data: '# app\n' },
        { path: 'package/bin/token-trace.js', mode: 0o644, data: '#!/usr/bin/env node\nconsole.log(1);\n' },
        { path: 'package/scripts/postinstall.js', mode: 0o644, data: "'use strict';\n" },
      ])
    );
    const badModeRes = verifySingleTarball({
      tgzPath: badModeAppTgz,
      pkgSpec: APP_PACKAGE,
      expectedVersion: ACTIVE_VERSION,
      requirePosixModes: true,
    });
    assert.equal(badModeRes.ok, false);
    assert.ok(badModeRes.errors.some((e) => /mode 0755/.test(e)));

    // 3. AppleDouble ._* sidecar in macOS tarball
    const macSpec = PLATFORM_PACKAGES.find((p) => p.dirName === 'darwin-arm64');
    const validMacManifest = fs.readFileSync(
      path.join(REPO_ROOT, 'npm', 'darwin-arm64', 'package.json'),
      'utf8'
    );
    const fakeIcns = Buffer.concat([Buffer.from('icns', 'ascii'), Buffer.alloc(64, 1)]);
    const sidecarMacTgz = path.join(tmp, 'sidecar-mac.tgz');
    fs.writeFileSync(
      sidecarMacTgz,
      buildSyntheticTgz([
        { path: 'package/package.json', mode: 0o644, data: validMacManifest },
        { path: 'package/README.md', mode: 0o644, data: '# mac\n' },
        { path: 'package/index.js', mode: 0o644, data: "'use strict';\n" },
        { path: 'package/Token Trace.app/Contents/Info.plist', mode: 0o644, data: '<plist/>' },
        { path: 'package/Token Trace.app/Contents/PkgInfo', mode: 0o644, data: 'APPL????' },
        { path: 'package/Token Trace.app/Contents/Resources/AppIcon.icns', mode: 0o644, data: fakeIcns },
        { path: 'package/Token Trace.app/Contents/MacOS/token-trace', mode: 0o755, data: 'macho' },
        { path: 'package/Token Trace.app/Contents/MacOS/._token-trace', mode: 0o644, data: 'junk' },
      ])
    );
    const sidecarRes = verifySingleTarball({
      tgzPath: sidecarMacTgz,
      pkgSpec: macSpec,
      expectedVersion: ACTIVE_VERSION,
      requirePosixModes: true,
    });
    assert.equal(sidecarRes.ok, false);
    assert.ok(sidecarRes.errors.some((e) => /AppleDouble/.test(e)));

    // 4. Missing binary in Linux tarball
    const linuxSpec = PLATFORM_PACKAGES.find((p) => p.dirName === 'linux-x64');
    const validLinuxManifest = fs.readFileSync(
      path.join(REPO_ROOT, 'npm', 'linux-x64', 'package.json'),
      'utf8'
    );
    const missingBinTgz = path.join(tmp, 'missing-bin-linux.tgz');
    fs.writeFileSync(
      missingBinTgz,
      buildSyntheticTgz([
        { path: 'package/package.json', mode: 0o644, data: validLinuxManifest },
        { path: 'package/README.md', mode: 0o644, data: '# linux\n' },
        { path: 'package/index.js', mode: 0o644, data: "'use strict';\n" },
        { path: 'package/assets/icon.png', mode: 0o644, data: fs.readFileSync(path.join(REPO_ROOT, 'assets', 'icon.png')) },
      ])
    );
    const missingBinRes = verifySingleTarball({
      tgzPath: missingBinTgz,
      pkgSpec: linuxSpec,
      expectedVersion: ACTIVE_VERSION,
      requirePosixModes: true,
    });
    assert.equal(missingBinRes.ok, false);
    assert.ok(missingBinRes.errors.some((e) => /package\/bin\/token-trace/.test(e)));

    // 5. Version mismatch against expected version / tag
    const mismatchRes = verifySingleTarball({
      tgzPath: badModeAppTgz,
      pkgSpec: APP_PACKAGE,
      expectedVersion: '0.9.9',
      requirePosixModes: false,
    });
    assert.equal(mismatchRes.ok, false);
    assert.ok(
      mismatchRes.errors.some((e) => e.includes(`expected version "0.9.9", got "${ACTIVE_VERSION}"`))
    );

    // 6. Cargo.toml vs release tag mismatch fails verifyNpmTarballs
    const mismatchCargo = path.join(tmp, 'Cargo-mismatch.toml');
    fs.writeFileSync(mismatchCargo, '[workspace.package]\nversion = "0.1.1"\n', 'utf8');
    const tagMismatchRes = verifyNpmTarballs({
      tarballsDir: tmp,
      cargoTomlPath: mismatchCargo,
      sourceDir: path.join(REPO_ROOT, 'npm'),
      expectedTag: ACTIVE_TAG,
      checkSourceManifests: true,
    });
    assert.equal(tagMismatchRes.ok, false);
    assert.ok(
      tagMismatchRes.errors.some((e) => new RegExp(`Release tag "${ACTIVE_TAG}".*Cargo\\.toml`).test(e))
    );
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
