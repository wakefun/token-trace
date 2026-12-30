#!/usr/bin/env node
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  ALL_PACKAGES,
  APP_PACKAGE,
  PLATFORM_PACKAGES,
  REPO_ROOT,
  expectedTarballFilename,
  extractTgzToDir,
} from './verify-npm-packages.mjs';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

function copyTree(src, dst) {
  fs.cpSync(src, dst, { recursive: true, force: true, verbatimSymlinks: true });
}

function resolveNpmPackCommand() {
  if (process.platform !== 'win32') {
    return { command: 'npm', prefixArgs: [], shell: false };
  }
  const candidates = [
    path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js'),
    process.env.APPDATA
      ? path.join(process.env.APPDATA, 'npm', 'node_modules', 'npm', 'bin', 'npm-cli.js')
      : '',
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return { command: process.execPath, prefixArgs: [candidate], shell: false };
    }
  }
  return { command: 'npm.cmd', prefixArgs: [], shell: true };
}

function computeSha512Integrity(filePath) {
  const digest = crypto.createHash('sha512').update(fs.readFileSync(filePath)).digest('base64');
  return `sha512-${digest}`;
}

function stagePlatformPayload(pkgSpec, stagedPkgDir, payloadsDir, iconPath) {
  const payloadRoot = path.join(payloadsDir, pkgSpec.dirName);
  if (!fs.existsSync(payloadRoot)) {
    throw new Error(`Missing payload directory for ${pkgSpec.name}: ${payloadRoot}`);
  }

  if (pkgSpec.kind === 'windows') {
    const srcExe = path.join(payloadRoot, 'token-trace.exe');
    if (!fs.existsSync(srcExe)) {
      throw new Error(`Missing Windows executable for ${pkgSpec.name}: ${srcExe}`);
    }
    const dstExe = path.join(stagedPkgDir, 'bin', 'token-trace.exe');
    fs.mkdirSync(path.dirname(dstExe), { recursive: true });
    fs.copyFileSync(srcExe, dstExe);
    return;
  }

  if (pkgSpec.kind === 'macos') {
    const srcTgz = path.join(payloadRoot, 'Token-Trace-app.tar.gz');
    const srcAppDir = path.join(payloadRoot, 'Token Trace.app');
    const dstAppDir = path.join(stagedPkgDir, 'Token Trace.app');
    fs.rmSync(dstAppDir, { recursive: true, force: true });

    if (fs.existsSync(srcTgz)) {
      extractTgzToDir(srcTgz, stagedPkgDir);
    } else if (fs.existsSync(srcAppDir)) {
      copyTree(srcAppDir, dstAppDir);
    } else {
      throw new Error(
        `Missing macOS payload for ${pkgSpec.name}: expected ${srcTgz} or ${srcAppDir}`
      );
    }

    const macBin = path.join(dstAppDir, 'Contents', 'MacOS', 'token-trace');
    if (!fs.existsSync(macBin)) {
      throw new Error(`Staged macOS bundle missing executable: ${macBin}`);
    }
    if (process.platform !== 'win32') {
      fs.chmodSync(macBin, 0o755);
    }
    return;
  }

  if (pkgSpec.kind === 'linux') {
    const srcTgz = path.join(payloadRoot, 'token-trace.tar.gz');
    const srcBin = path.join(payloadRoot, 'token-trace');
    const dstBinDir = path.join(stagedPkgDir, 'bin');
    const dstBin = path.join(dstBinDir, 'token-trace');
    fs.mkdirSync(dstBinDir, { recursive: true });

    if (fs.existsSync(srcTgz)) {
      extractTgzToDir(srcTgz, dstBinDir);
    } else if (fs.existsSync(srcBin)) {
      fs.copyFileSync(srcBin, dstBin);
    } else {
      throw new Error(
        `Missing Linux payload for ${pkgSpec.name}: expected ${srcTgz} or ${srcBin}`
      );
    }

    if (!fs.existsSync(dstBin)) {
      throw new Error(`Staged Linux binary missing after extraction: ${dstBin}`);
    }
    if (process.platform !== 'win32') {
      fs.chmodSync(dstBin, 0o755);
    }

    if (!fs.existsSync(iconPath)) {
      throw new Error(`Missing icon asset for ${pkgSpec.name}: ${iconPath}`);
    }
    const dstIcon = path.join(stagedPkgDir, 'assets', 'icon.png');
    fs.mkdirSync(path.dirname(dstIcon), { recursive: true });
    fs.copyFileSync(iconPath, dstIcon);
  }
}

export function stageAndPackNpmPackages({
  sourceDir = path.join(REPO_ROOT, 'npm'),
  payloadsDir,
  stageDir = null,
  outDir,
  iconPath = path.join(REPO_ROOT, 'assets', 'icon.png'),
  expectedVersion = null,
}) {
  if (!payloadsDir) {
    throw new Error('payloadsDir is required');
  }
  if (!outDir) {
    throw new Error('outDir is required');
  }

  let ownedStageDir = false;
  let effectiveStageDir = stageDir;
  if (!effectiveStageDir) {
    effectiveStageDir = fs.mkdtempSync(path.join(os.tmpdir(), 'token-trace-npm-stage-'));
    ownedStageDir = true;
  } else {
    fs.rmSync(effectiveStageDir, { recursive: true, force: true });
    fs.mkdirSync(effectiveStageDir, { recursive: true });
  }

  fs.mkdirSync(outDir, { recursive: true });

  const npmCmd = resolveNpmPackCommand();
  const packEnv = { ...process.env, COPYFILE_DISABLE: '1' };

  try {
    let resolvedVersion = expectedVersion;
    const packedRecords = [];

    for (const pkgSpec of ALL_PACKAGES) {
      const templateDir = path.join(sourceDir, pkgSpec.dirName);
      if (!fs.existsSync(templateDir)) {
        throw new Error(`Missing npm package template directory: ${templateDir}`);
      }

      const stagedPkgDir = path.join(effectiveStageDir, pkgSpec.dirName);
      copyTree(templateDir, stagedPkgDir);

      const pkgJsonPath = path.join(stagedPkgDir, 'package.json');
      const manifest = JSON.parse(fs.readFileSync(pkgJsonPath, 'utf8'));
      if (!resolvedVersion) {
        resolvedVersion = manifest.version;
      } else if (manifest.version !== resolvedVersion) {
        throw new Error(
          `Version mismatch in ${pkgSpec.dirName}/package.json: expected "${resolvedVersion}", got "${manifest.version}"`
        );
      }

      if (pkgSpec.kind === 'app') {
        const launcherPath = path.join(stagedPkgDir, 'bin', 'token-trace.js');
        if (!fs.existsSync(launcherPath)) {
          throw new Error(`Missing launcher in staged @token-trace/app: ${launcherPath}`);
        }
        if (process.platform !== 'win32') {
          fs.chmodSync(launcherPath, 0o755);
        }
      } else {
        stagePlatformPayload(pkgSpec, stagedPkgDir, payloadsDir, iconPath);
      }

      const args = [
        ...npmCmd.prefixArgs,
        'pack',
        '--ignore-scripts',
        '--pack-destination',
        outDir,
      ];
      const res = spawnSync(npmCmd.command, args, {
        cwd: stagedPkgDir,
        encoding: 'utf8',
        env: packEnv,
        shell: npmCmd.shell,
      });

      if (res.error) {
        throw new Error(`Failed to execute npm pack for ${pkgSpec.name}: ${res.error.message}`);
      }
      if (res.status !== 0) {
        throw new Error(
          `npm pack failed for ${pkgSpec.name} (exit ${res.status}):\n${res.stdout}\n${res.stderr}`
        );
      }

      const filename = expectedTarballFilename(pkgSpec, resolvedVersion);
      const tgzPath = path.join(outDir, filename);
      if (!fs.existsSync(tgzPath)) {
        throw new Error(
          `Expected packed tarball not found for ${pkgSpec.name}: ${tgzPath} (stdout: ${res.stdout.trim()})`
        );
      }

      packedRecords.push({
        name: pkgSpec.name,
        dirName: pkgSpec.dirName,
        kind: pkgSpec.kind,
        version: resolvedVersion,
        filename,
        size: fs.statSync(tgzPath).size,
        integrity: computeSha512Integrity(tgzPath),
      });
    }

    const platformRecords = PLATFORM_PACKAGES.map((spec) =>
      packedRecords.find((r) => r.name === spec.name)
    );
    const appRecord = packedRecords.find((r) => r.name === APP_PACKAGE.name);

    const packManifest = {
      version: resolvedVersion,
      platformPackages: platformRecords,
      appPackage: appRecord,
    };

    const manifestPath = path.join(outDir, 'pack-manifest.json');
    fs.writeFileSync(manifestPath, `${JSON.stringify(packManifest, null, 2)}\n`, 'utf8');

    return packManifest;
  } finally {
    if (ownedStageDir) {
      fs.rmSync(effectiveStageDir, { recursive: true, force: true });
    }
  }
}

function parseCliArgs(argv) {
  const opts = {
    sourceDir: path.join(REPO_ROOT, 'npm'),
    payloadsDir: null,
    stageDir: null,
    outDir: null,
    iconPath: path.join(REPO_ROOT, 'assets', 'icon.png'),
    expectedVersion: null,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--source-dir') {
      opts.sourceDir = path.resolve(argv[++i]);
    } else if (arg === '--payloads-dir') {
      opts.payloadsDir = path.resolve(argv[++i]);
    } else if (arg === '--stage-dir') {
      opts.stageDir = path.resolve(argv[++i]);
    } else if (arg === '--out-dir') {
      opts.outDir = path.resolve(argv[++i]);
    } else if (arg === '--icon') {
      opts.iconPath = path.resolve(argv[++i]);
    } else if (arg === '--version') {
      opts.expectedVersion = argv[++i];
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }

  return opts;
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  try {
    const opts = parseCliArgs(process.argv.slice(2));
    if (!opts.payloadsDir || !opts.outDir) {
      console.error(
        'Usage: node scripts/stage-npm-packages.mjs --payloads-dir <dir> --out-dir <dir> [--stage-dir <dir>] [--source-dir <dir>] [--icon <path>] [--version <semver>]'
      );
      process.exit(1);
    }

    const manifest = stageAndPackNpmPackages(opts);
    console.log(
      `Packed 7 @token-trace/* tarballs (version ${manifest.version}) into ${opts.outDir}:`
    );
    for (const pkg of [...manifest.platformPackages, manifest.appPackage]) {
      console.log(`  - ${pkg.filename} (${pkg.size} bytes)`);
    }
  } catch (err) {
    console.error(`ERROR: ${err.message}`);
    process.exit(1);
  }
}
