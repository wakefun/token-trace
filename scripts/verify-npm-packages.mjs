#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, '..');

export const EXPECTED_LICENSE = 'Apache-2.0';
export const EXPECTED_REPO_TYPE = 'git';
export const EXPECTED_REPO_URL = 'git+https://github.com/wakefun/token-trace.git';
export const EXPECTED_ACCESS = 'public';

export const PLATFORM_PACKAGES = Object.freeze([
  Object.freeze({
    dirName: 'win32-x64',
    name: '@token-trace/win32-x64',
    os: 'win32',
    cpu: 'x64',
    kind: 'windows',
  }),
  Object.freeze({
    dirName: 'win32-arm64',
    name: '@token-trace/win32-arm64',
    os: 'win32',
    cpu: 'arm64',
    kind: 'windows',
  }),
  Object.freeze({
    dirName: 'darwin-arm64',
    name: '@token-trace/darwin-arm64',
    os: 'darwin',
    cpu: 'arm64',
    kind: 'macos',
  }),
  Object.freeze({
    dirName: 'darwin-x64',
    name: '@token-trace/darwin-x64',
    os: 'darwin',
    cpu: 'x64',
    kind: 'macos',
  }),
  Object.freeze({
    dirName: 'linux-x64',
    name: '@token-trace/linux-x64',
    os: 'linux',
    cpu: 'x64',
    kind: 'linux',
  }),
  Object.freeze({
    dirName: 'linux-arm64',
    name: '@token-trace/linux-arm64',
    os: 'linux',
    cpu: 'arm64',
    kind: 'linux',
  }),
]);

export const APP_PACKAGE = Object.freeze({
  dirName: 'app',
  name: '@token-trace/app',
  kind: 'app',
});

export const ALL_PACKAGES = Object.freeze([...PLATFORM_PACKAGES, APP_PACKAGE]);

const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const ICNS_MAGIC = Buffer.from('icns', 'ascii');
const PKGINFO_BYTES = Buffer.from('APPL????', 'ascii');

export function parseCargoWorkspaceVersion(cargoTomlPath) {
  const content = fs.readFileSync(cargoTomlPath, 'utf8');
  const lines = content.split(/\r?\n/);
  let inWorkspacePackage = false;
  for (const rawLine of lines) {
    const line = rawLine.replace(/#.*$/, '').trim();
    if (!line) continue;
    if (line.startsWith('[')) {
      inWorkspacePackage = line === '[workspace.package]';
      continue;
    }
    if (inWorkspacePackage) {
      const match = /^version\s*=\s*"([^"]+)"$/.exec(line);
      if (match) {
        return match[1];
      }
    }
  }
  throw new Error(`Failed to find [workspace.package].version in ${cargoTomlPath}`);
}

function readTarString(buf, start, length) {
  let end = start;
  const max = start + length;
  while (end < max && buf[end] !== 0) {
    end += 1;
  }
  return buf.subarray(start, end).toString('utf8');
}

function parseTarNumber(buf, start, length) {
  // Handle GNU/POSIX base-256 binary numeric extension
  if ((buf[start] & 0x80) !== 0) {
    let val = 0n;
    for (let i = start + 1; i < start + length; i += 1) {
      val = (val << 8n) | BigInt(buf[i]);
    }
    return Number(val);
  }
  const str = readTarString(buf, start, length).trim();
  if (!str) return 0;
  return parseInt(str, 8);
}

function parsePaxRecords(data) {
  const records = {};
  let pos = 0;
  while (pos < data.length) {
    const spaceIdx = data.indexOf(0x20, pos);
    if (spaceIdx === -1) break;
    const len = parseInt(data.subarray(pos, spaceIdx).toString('ascii'), 10);
    if (!Number.isFinite(len) || len <= 0 || pos + len > data.length) break;
    const record = data.subarray(spaceIdx + 1, pos + len - 1).toString('utf8');
    const eqIdx = record.indexOf('=');
    if (eqIdx !== -1) {
      const key = record.slice(0, eqIdx);
      const val = record.slice(eqIdx + 1);
      records[key] = val;
    }
    pos += len;
  }
  return records;
}

function isZeroBlock(buf, offset) {
  for (let i = offset; i < offset + 512; i += 1) {
    if (buf[i] !== 0) return false;
  }
  return true;
}

export function parseTgzEntries(tgzBuffer) {
  const tarBuf = zlib.gunzipSync(tgzBuffer);
  const entries = [];
  let offset = 0;
  let globalPax = {};
  let nextPax = null;
  let nextGnuLongName = null;
  let nextGnuLongLink = null;

  while (offset + 512 <= tarBuf.length) {
    if (isZeroBlock(tarBuf, offset)) {
      offset += 512;
      continue;
    }

    const name = readTarString(tarBuf, offset, 100);
    const mode = parseTarNumber(tarBuf, offset + 100, 8);
    let size = parseTarNumber(tarBuf, offset + 124, 12);
    const typeByte = tarBuf[offset + 156];
    const typeflag = typeByte === 0 ? '0' : String.fromCharCode(typeByte);
    let linkname = readTarString(tarBuf, offset + 157, 100);
    const prefix = readTarString(tarBuf, offset + 345, 155);

    const pax = nextPax ? { ...globalPax, ...nextPax } : { ...globalPax };
    if (pax.size !== undefined) {
      const parsedPaxSize = Number(pax.size);
      if (Number.isFinite(parsedPaxSize) && parsedPaxSize >= 0) {
        size = parsedPaxSize;
      }
    }

    const dataStart = offset + 512;
    const dataEnd = dataStart + size;
    if (dataEnd > tarBuf.length) {
      throw new Error(`Truncated tar entry "${name}" at offset ${offset} (size=${size})`);
    }
    const data = Buffer.from(tarBuf.subarray(dataStart, dataEnd));
    const paddedSize = Math.ceil(size / 512) * 512;
    offset = dataStart + paddedSize;

    if (typeflag === 'x') {
      nextPax = parsePaxRecords(data);
      continue;
    }
    if (typeflag === 'g') {
      globalPax = { ...globalPax, ...parsePaxRecords(data) };
      continue;
    }
    if (typeflag === 'L') {
      nextGnuLongName = data.toString('utf8').replace(/\0+$/, '');
      continue;
    }
    if (typeflag === 'K') {
      nextGnuLongLink = data.toString('utf8').replace(/\0+$/, '');
      continue;
    }

    let entryPath = prefix ? `${prefix}/${name}` : name;
    if (nextGnuLongName !== null) {
      entryPath = nextGnuLongName;
    }
    if (pax.path !== undefined) {
      entryPath = pax.path;
    }
    if (nextGnuLongLink !== null) {
      linkname = nextGnuLongLink;
    }
    if (pax.linkpath !== undefined) {
      linkname = pax.linkpath;
    }

    nextPax = null;
    nextGnuLongName = null;
    nextGnuLongLink = null;

    entries.push({
      path: entryPath,
      mode,
      size,
      typeflag,
      linkname,
      data,
    });
  }

  return entries;
}

export function extractTgzToDir(tgzPath, destDir) {
  const tgzBuf = fs.readFileSync(tgzPath);
  const entries = parseTgzEntries(tgzBuf);
  const resolvedDest = path.resolve(destDir);
  fs.mkdirSync(resolvedDest, { recursive: true });

  for (const entry of entries) {
    const rawPath = entry.path.replace(/^\.\//, '');
    if (!rawPath || rawPath === '.') continue;
    if (rawPath.startsWith('/') || rawPath.includes('\\')) {
      throw new Error(`Refusing unsafe tar entry path "${entry.path}" in ${tgzPath}`);
    }
    const segments = rawPath.split('/').filter(Boolean);
    if (segments.some((seg) => seg === '..' || /^[A-Za-z]:/.test(seg))) {
      throw new Error(`Refusing path-traversal tar entry "${entry.path}" in ${tgzPath}`);
    }
    if (segments.some((seg) => seg.startsWith('._'))) {
      throw new Error(`Refusing AppleDouble sidecar entry "${entry.path}" in ${tgzPath}`);
    }

    const outPath = path.join(resolvedDest, ...segments);
    if (!outPath.startsWith(resolvedDest + path.sep) && outPath !== resolvedDest) {
      throw new Error(`Tar entry "${entry.path}" escapes destination "${resolvedDest}"`);
    }

    if (entry.typeflag === '5') {
      fs.mkdirSync(outPath, { recursive: true });
    } else if (entry.typeflag === '0') {
      fs.mkdirSync(path.dirname(outPath), { recursive: true });
      fs.writeFileSync(outPath, entry.data);
      if (process.platform !== 'win32') {
        const perm = (entry.mode & 0o111) !== 0 ? 0o755 : 0o644;
        fs.chmodSync(outPath, perm);
      }
    } else if (entry.typeflag === '2') {
      if (entry.linkname.startsWith('/') || entry.linkname.includes('\\')) {
        throw new Error(`Refusing absolute symlink "${entry.path}" -> "${entry.linkname}"`);
      }
      fs.mkdirSync(path.dirname(outPath), { recursive: true });
      try {
        fs.rmSync(outPath, { force: true });
      } catch {
        // Ignore
      }
      fs.symlinkSync(entry.linkname, outPath);
    }
  }

  return entries;
}

export function expectedTarballFilename(pkgSpec, version) {
  return `token-trace-${pkgSpec.dirName}-${version}.tgz`;
}

function assertCommonManifest(manifest, pkgSpec, expectedVersion, errors, context) {
  if (manifest.name !== pkgSpec.name) {
    errors.push(`${context}: expected name "${pkgSpec.name}", got "${manifest.name}"`);
  }
  if (manifest.version !== expectedVersion) {
    errors.push(`${context}: expected version "${expectedVersion}", got "${manifest.version}"`);
  }
  if (manifest.license !== EXPECTED_LICENSE) {
    errors.push(`${context}: expected license "${EXPECTED_LICENSE}", got "${manifest.license}"`);
  }
  if (!manifest.repository || manifest.repository.type !== EXPECTED_REPO_TYPE) {
    errors.push(`${context}: expected repository.type "${EXPECTED_REPO_TYPE}"`);
  }
  if (!manifest.repository || manifest.repository.url !== EXPECTED_REPO_URL) {
    errors.push(
      `${context}: expected repository.url "${EXPECTED_REPO_URL}", got "${manifest.repository?.url}"`
    );
  }
  if (!manifest.publishConfig || manifest.publishConfig.access !== EXPECTED_ACCESS) {
    errors.push(`${context}: expected publishConfig.access "${EXPECTED_ACCESS}"`);
  }
  if (!Array.isArray(manifest.files) || manifest.files.length === 0) {
    errors.push(`${context}: expected non-empty "files" whitelist`);
  }

  if (pkgSpec.kind === 'app') {
    if (!manifest.bin || manifest.bin['token-trace'] !== 'bin/token-trace.js') {
      errors.push(`${context}: expected bin["token-trace"] === "bin/token-trace.js"`);
    }
    if (!manifest.scripts || manifest.scripts.postinstall !== 'node scripts/postinstall.js') {
      errors.push(`${context}: expected scripts.postinstall === "node scripts/postinstall.js"`);
    }
    if (manifest.dependencies && Object.keys(manifest.dependencies).length > 0) {
      errors.push(`${context}: @token-trace/app must have zero runtime dependencies`);
    }
    const optDeps = manifest.optionalDependencies;
    if (!optDeps || typeof optDeps !== 'object') {
      errors.push(`${context}: missing optionalDependencies`);
    } else {
      const expectedOptNames = PLATFORM_PACKAGES.map((p) => p.name).sort();
      const actualOptNames = Object.keys(optDeps).sort();
      if (JSON.stringify(actualOptNames) !== JSON.stringify(expectedOptNames)) {
        errors.push(
          `${context}: optionalDependencies keys mismatch: got [${actualOptNames.join(', ')}]`
        );
      }
      for (const optName of expectedOptNames) {
        const pinned = optDeps[optName];
        if (pinned !== expectedVersion) {
          errors.push(
            `${context}: optionalDependencies["${optName}"] must be exact "${expectedVersion}", got "${pinned}"`
          );
        }
        if (typeof pinned === 'string' && /[\^~><*\s]/.test(pinned)) {
          errors.push(
            `${context}: optionalDependencies["${optName}"] must not use range operators ("${pinned}")`
          );
        }
      }
    }
  } else {
    if (!Array.isArray(manifest.os) || manifest.os.length !== 1 || manifest.os[0] !== pkgSpec.os) {
      errors.push(`${context}: expected os === ["${pkgSpec.os}"], got ${JSON.stringify(manifest.os)}`);
    }
    if (
      !Array.isArray(manifest.cpu) ||
      manifest.cpu.length !== 1 ||
      manifest.cpu[0] !== pkgSpec.cpu
    ) {
      errors.push(
        `${context}: expected cpu === ["${pkgSpec.cpu}"], got ${JSON.stringify(manifest.cpu)}`
      );
    }
  }
}

export function verifySourceManifests({
  sourceDir = path.join(REPO_ROOT, 'npm'),
  cargoTomlPath = path.join(REPO_ROOT, 'Cargo.toml'),
  expectedTag = null,
  expectedVersion = null,
} = {}) {
  const errors = [];
  const cargoVersion = parseCargoWorkspaceVersion(cargoTomlPath);
  const targetVersion = expectedVersion || cargoVersion;

  if (expectedVersion && expectedVersion !== cargoVersion) {
    errors.push(
      `Cargo.toml [workspace.package].version ("${cargoVersion}") != expected version ("${expectedVersion}")`
    );
  }

  if (expectedTag) {
    if (!expectedTag.startsWith('v')) {
      errors.push(`Expected release tag to start with "v", got "${expectedTag}"`);
    } else {
      const strippedTag = expectedTag.slice(1);
      if (strippedTag !== cargoVersion) {
        errors.push(
          `Release tag "${expectedTag}" (version "${strippedTag}") != Cargo.toml [workspace.package].version ("${cargoVersion}")`
        );
      }
      if (strippedTag !== targetVersion) {
        errors.push(
          `Release tag "${expectedTag}" (version "${strippedTag}") != target version ("${targetVersion}")`
        );
      }
    }
  }

  for (const pkgSpec of ALL_PACKAGES) {
    const manifestPath = path.join(sourceDir, pkgSpec.dirName, 'package.json');
    if (!fs.existsSync(manifestPath)) {
      errors.push(`Missing source manifest: ${manifestPath}`);
      continue;
    }
    let manifest;
    try {
      manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
    } catch (err) {
      errors.push(`Invalid JSON in ${manifestPath}: ${err.message}`);
      continue;
    }
    assertCommonManifest(manifest, pkgSpec, targetVersion, errors, `source:${pkgSpec.dirName}/package.json`);
  }

  return {
    ok: errors.length === 0,
    version: targetVersion,
    cargoVersion,
    errors,
  };
}

export function verifySingleTarball({
  tgzPath,
  pkgSpec,
  expectedVersion,
  requirePosixModes = false,
  requireMacosCodesign = false,
}) {
  const errors = [];
  const label = `${pkgSpec.name} (${path.basename(tgzPath)})`;

  if (!fs.existsSync(tgzPath)) {
    return { ok: false, errors: [`${label}: tarball not found at ${tgzPath}`], entries: [] };
  }

  let entries;
  try {
    entries = parseTgzEntries(fs.readFileSync(tgzPath));
  } catch (err) {
    return { ok: false, errors: [`${label}: failed to parse .tgz: ${err.message}`], entries: [] };
  }

  const byPath = new Map();
  for (const entry of entries) {
    const normalized = entry.path.replace(/^\.\//, '').replace(/\/+$/, '');
    if (!normalized) continue;
    if (normalized.startsWith('/') || normalized.includes('\\')) {
      errors.push(`${label}: unsafe tar path "${entry.path}"`);
      continue;
    }
    const segs = normalized.split('/');
    if (segs[0] !== 'package') {
      errors.push(`${label}: tar entry outside package/: "${entry.path}"`);
    }
    if (segs.some((s) => s === '..')) {
      errors.push(`${label}: tar entry contains path traversal: "${entry.path}"`);
    }
    if (segs.some((s) => s.startsWith('._'))) {
      errors.push(`${label}: AppleDouble sidecar entry forbidden: "${entry.path}"`);
    }
    byPath.set(normalized, entry);
  }

  const pkgJsonEntry = byPath.get('package/package.json');
  if (!pkgJsonEntry || pkgJsonEntry.typeflag !== '0') {
    errors.push(`${label}: missing package/package.json`);
  } else {
    try {
      const manifest = JSON.parse(pkgJsonEntry.data.toString('utf8'));
      assertCommonManifest(manifest, pkgSpec, expectedVersion, errors, `${label}:package/package.json`);
    } catch (err) {
      errors.push(`${label}: invalid package/package.json: ${err.message}`);
    }
  }

  const readmeEntry = byPath.get('package/README.md');
  if (!readmeEntry || readmeEntry.typeflag !== '0' || readmeEntry.size === 0) {
    errors.push(`${label}: missing or empty package/README.md`);
  }

  if (pkgSpec.kind === 'app') {
    const binEntry = byPath.get('package/bin/token-trace.js');
    if (!binEntry || binEntry.typeflag !== '0' || binEntry.size === 0) {
      errors.push(`${label}: missing or empty package/bin/token-trace.js`);
    } else {
      if (!binEntry.data.subarray(0, 20).toString('utf8').startsWith('#!/usr/bin/env node\n')) {
        errors.push(`${label}: package/bin/token-trace.js must start with "#!/usr/bin/env node\\n"`);
      }
      if (binEntry.data.includes(0x0d)) {
        errors.push(`${label}: package/bin/token-trace.js contains CR (0x0D) byte(s)`);
      }
      if (requirePosixModes && (binEntry.mode & 0o777) !== 0o755) {
        errors.push(
          `${label}: package/bin/token-trace.js must have mode 0755, got 0${(binEntry.mode & 0o777).toString(8)}`
        );
      }
    }

    const postinstallEntry = byPath.get('package/scripts/postinstall.js');
    if (!postinstallEntry || postinstallEntry.typeflag !== '0' || postinstallEntry.size === 0) {
      errors.push(`${label}: missing or empty package/scripts/postinstall.js`);
    } else if (postinstallEntry.data.includes(0x0d)) {
      errors.push(`${label}: package/scripts/postinstall.js contains CR (0x0D) byte(s)`);
    }
  } else {
    const indexEntry = byPath.get('package/index.js');
    if (!indexEntry || indexEntry.typeflag !== '0' || indexEntry.size === 0) {
      errors.push(`${label}: missing or empty package/index.js`);
    } else if (indexEntry.data.includes(0x0d)) {
      errors.push(`${label}: package/index.js contains CR (0x0D) byte(s)`);
    }

    if (pkgSpec.kind === 'windows') {
      const exeEntry = byPath.get('package/bin/token-trace.exe');
      if (!exeEntry || exeEntry.typeflag !== '0' || exeEntry.size === 0) {
        errors.push(`${label}: missing or empty package/bin/token-trace.exe`);
      }
    } else if (pkgSpec.kind === 'macos') {
      if (byPath.has('package/Applications')) {
        errors.push(`${label}: unexpected top-level package/Applications entry inside darwin tarball`);
      }

      const plistEntry = byPath.get('package/Token Trace.app/Contents/Info.plist');
      if (!plistEntry || plistEntry.typeflag !== '0' || plistEntry.size === 0) {
        errors.push(`${label}: missing or empty package/Token Trace.app/Contents/Info.plist`);
      }

      const pkgInfoEntry = byPath.get('package/Token Trace.app/Contents/PkgInfo');
      if (!pkgInfoEntry || pkgInfoEntry.typeflag !== '0' || !pkgInfoEntry.data.equals(PKGINFO_BYTES)) {
        errors.push(`${label}: missing or invalid package/Token Trace.app/Contents/PkgInfo`);
      }

      const icnsEntry = byPath.get('package/Token Trace.app/Contents/Resources/AppIcon.icns');
      if (
        !icnsEntry ||
        icnsEntry.typeflag !== '0' ||
        icnsEntry.size <= 4 ||
        !icnsEntry.data.subarray(0, 4).equals(ICNS_MAGIC)
      ) {
        errors.push(
          `${label}: missing or invalid package/Token Trace.app/Contents/Resources/AppIcon.icns`
        );
      }

      const binEntry = byPath.get('package/Token Trace.app/Contents/MacOS/token-trace');
      if (!binEntry || binEntry.typeflag !== '0' || binEntry.size === 0) {
        errors.push(`${label}: missing or empty package/Token Trace.app/Contents/MacOS/token-trace`);
      } else if (requirePosixModes && (binEntry.mode & 0o777) !== 0o755) {
        errors.push(
          `${label}: package/Token Trace.app/Contents/MacOS/token-trace must have mode 0755, got 0${(binEntry.mode & 0o777).toString(8)}`
        );
      }

      if (requireMacosCodesign) {
        const sigEntry = byPath.get('package/Token Trace.app/Contents/_CodeSignature/CodeResources');
        if (!sigEntry || sigEntry.typeflag !== '0' || sigEntry.size === 0) {
          errors.push(
            `${label}: missing or empty package/Token Trace.app/Contents/_CodeSignature/CodeResources`
          );
        }
      }
    } else if (pkgSpec.kind === 'linux') {
      const binEntry = byPath.get('package/bin/token-trace');
      if (!binEntry || binEntry.typeflag !== '0' || binEntry.size === 0) {
        errors.push(`${label}: missing or empty package/bin/token-trace`);
      } else if (requirePosixModes && (binEntry.mode & 0o777) !== 0o755) {
        errors.push(
          `${label}: package/bin/token-trace must have mode 0755, got 0${(binEntry.mode & 0o777).toString(8)}`
        );
      }

      const iconEntry = byPath.get('package/assets/icon.png');
      if (
        !iconEntry ||
        iconEntry.typeflag !== '0' ||
        iconEntry.size < 24 ||
        !iconEntry.data.subarray(0, 8).equals(PNG_MAGIC)
      ) {
        errors.push(`${label}: missing or invalid PNG package/assets/icon.png`);
      }
    }
  }

  return { ok: errors.length === 0, errors, entries };
}

export function verifyNpmTarballs({
  tarballsDir,
  cargoTomlPath = path.join(REPO_ROOT, 'Cargo.toml'),
  sourceDir = path.join(REPO_ROOT, 'npm'),
  expectedTag = null,
  expectedVersion = null,
  requirePosixModes = false,
  requireMacosCodesign = false,
  checkSourceManifests = true,
}) {
  const errors = [];
  let cargoVersion = null;
  try {
    cargoVersion = parseCargoWorkspaceVersion(cargoTomlPath);
  } catch (err) {
    errors.push(err.message);
  }

  const version = expectedVersion || cargoVersion;
  if (cargoVersion && expectedVersion && cargoVersion !== expectedVersion) {
    errors.push(
      `Cargo.toml [workspace.package].version ("${cargoVersion}") != expected version ("${expectedVersion}")`
    );
  }

  if (expectedTag) {
    if (!expectedTag.startsWith('v')) {
      errors.push(`Expected release tag to start with "v", got "${expectedTag}"`);
    } else {
      const stripped = expectedTag.slice(1);
      if (cargoVersion && stripped !== cargoVersion) {
        errors.push(
          `Release tag "${expectedTag}" ("${stripped}") != Cargo.toml version ("${cargoVersion}")`
        );
      }
      if (version && stripped !== version) {
        errors.push(`Release tag "${expectedTag}" ("${stripped}") != target version ("${version}")`);
      }
    }
  }

  if (checkSourceManifests && sourceDir && fs.existsSync(sourceDir) && cargoVersion) {
    const srcRes = verifySourceManifests({
      sourceDir,
      cargoTomlPath,
      expectedTag,
      expectedVersion: version,
    });
    errors.push(...srcRes.errors);
  }

  if (!version) {
    return { ok: false, version: null, cargoVersion, errors, verifiedCount: 0 };
  }

  let verifiedCount = 0;
  for (const pkgSpec of ALL_PACKAGES) {
    const tgzPath = path.join(tarballsDir, expectedTarballFilename(pkgSpec, version));
    const res = verifySingleTarball({
      tgzPath,
      pkgSpec,
      expectedVersion: version,
      requirePosixModes,
      requireMacosCodesign,
    });
    if (res.ok) {
      verifiedCount += 1;
    } else {
      errors.push(...res.errors);
    }
  }

  return {
    ok: errors.length === 0,
    version,
    cargoVersion,
    errors,
    verifiedCount,
  };
}

function parseCliArgs(argv) {
  const opts = {
    tarballsDir: null,
    cargoTomlPath: path.join(REPO_ROOT, 'Cargo.toml'),
    sourceDir: path.join(REPO_ROOT, 'npm'),
    expectedTag: null,
    expectedVersion: null,
    requirePosixModes: false,
    requireMacosCodesign: false,
    manifestsOnly: false,
    checkSourceManifests: true,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--tarballs-dir') {
      opts.tarballsDir = path.resolve(argv[++i]);
    } else if (arg === '--cargo-toml') {
      opts.cargoTomlPath = path.resolve(argv[++i]);
    } else if (arg === '--source-dir') {
      opts.sourceDir = path.resolve(argv[++i]);
    } else if (arg === '--expected-tag' || arg === '--tag') {
      opts.expectedTag = argv[++i];
    } else if (arg === '--expected-version') {
      opts.expectedVersion = argv[++i];
    } else if (arg === '--require-posix-modes') {
      opts.requirePosixModes = true;
    } else if (arg === '--require-macos-codesign') {
      opts.requireMacosCodesign = true;
    } else if (arg === '--manifests-only') {
      opts.manifestsOnly = true;
    } else if (arg === '--skip-source-manifests') {
      opts.checkSourceManifests = false;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }

  return opts;
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  try {
    const opts = parseCliArgs(process.argv.slice(2));
    if (opts.manifestsOnly) {
      const res = verifySourceManifests({
        sourceDir: opts.sourceDir,
        cargoTomlPath: opts.cargoTomlPath,
        expectedTag: opts.expectedTag,
        expectedVersion: opts.expectedVersion,
      });
      if (!res.ok) {
        for (const err of res.errors) {
          console.error(`ERROR: ${err}`);
        }
        process.exit(1);
      }
      console.log(
        `Verified Cargo.toml and all 7 npm manifests at version ${res.version}` +
          (opts.expectedTag ? ` (tag ${opts.expectedTag})` : '')
      );
      process.exit(0);
    }

    if (!opts.tarballsDir) {
      console.error('Usage: node scripts/verify-npm-packages.mjs --tarballs-dir <dir> [options]');
      process.exit(1);
    }

    const res = verifyNpmTarballs(opts);
    if (!res.ok) {
      for (const err of res.errors) {
        console.error(`ERROR: ${err}`);
      }
      process.exit(1);
    }
    console.log(
      `Verified all ${res.verifiedCount} @token-trace/* npm tarballs at version ${res.version}` +
        (opts.requirePosixModes ? ' (POSIX 0755 modes enforced)' : '')
    );
  } catch (err) {
    console.error(`ERROR: ${err.message}`);
    process.exit(1);
  }
}
