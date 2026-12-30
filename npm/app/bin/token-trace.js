#!/usr/bin/env node
'use strict';

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

const REPOSITORY_URL = 'https://github.com/wakefun/token-trace';
const RELEASES_URL = 'https://github.com/wakefun/token-trace/releases';

const PLATFORM_TARGETS = Object.freeze({
  'win32:x64': Object.freeze({
    platform: 'win32',
    arch: 'x64',
    pkgName: '@token-trace/win32-x64',
    dirName: 'win32-x64',
    binRelPath: Object.freeze(['bin', 'token-trace.exe']),
  }),
  'win32:arm64': Object.freeze({
    platform: 'win32',
    arch: 'arm64',
    pkgName: '@token-trace/win32-arm64',
    dirName: 'win32-arm64',
    binRelPath: Object.freeze(['bin', 'token-trace.exe']),
  }),
  'darwin:arm64': Object.freeze({
    platform: 'darwin',
    arch: 'arm64',
    pkgName: '@token-trace/darwin-arm64',
    dirName: 'darwin-arm64',
    binRelPath: Object.freeze(['Token Trace.app', 'Contents', 'MacOS', 'token-trace']),
  }),
  'darwin:x64': Object.freeze({
    platform: 'darwin',
    arch: 'x64',
    pkgName: '@token-trace/darwin-x64',
    dirName: 'darwin-x64',
    binRelPath: Object.freeze(['Token Trace.app', 'Contents', 'MacOS', 'token-trace']),
  }),
  'linux:x64': Object.freeze({
    platform: 'linux',
    arch: 'x64',
    pkgName: '@token-trace/linux-x64',
    dirName: 'linux-x64',
    binRelPath: Object.freeze(['bin', 'token-trace']),
  }),
  'linux:arm64': Object.freeze({
    platform: 'linux',
    arch: 'arm64',
    pkgName: '@token-trace/linux-arm64',
    dirName: 'linux-arm64',
    binRelPath: Object.freeze(['bin', 'token-trace']),
  }),
});

const SUPPORTED_TARGETS_LIST = Object.freeze(
  Object.keys(PLATFORM_TARGETS).map((key) => key.replace(':', '/'))
);

function resolvePlatformTarget(platform = process.platform, arch = process.arch) {
  return PLATFORM_TARGETS[`${platform}:${arch}`] || null;
}

function isNpxPath(candidatePath) {
  if (!candidatePath || typeof candidatePath !== 'string') {
    return false;
  }
  return candidatePath
    .split(/[\\/]+/)
    .some((segment) => segment.toLowerCase() === '_npx');
}

function safeRealpath(targetPath) {
  try {
    return fs.realpathSync(targetPath);
  } catch {
    return targetPath;
  }
}

function isFileSafe(filePath) {
  try {
    return fs.statSync(filePath).isFile();
  } catch {
    return false;
  }
}

function pathsReferToSameFile(a, b, platform = process.platform) {
  if (!a || !b) {
    return false;
  }
  const ra = safeRealpath(a);
  const rb = safeRealpath(b);
  if (platform === 'win32') {
    return ra.toLowerCase() === rb.toLowerCase();
  }
  return ra === rb;
}

function parseSemver(versionStr) {
  if (typeof versionStr !== 'string') {
    return null;
  }
  const trimmed = versionStr.trim().replace(/^v/i, '');
  const match =
    /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/.exec(
      trimmed
    );
  if (!match) {
    return null;
  }
  const prerelease = match[4]
    ? match[4].split('.').map((ident) => {
        if (/^(0|[1-9]\d*)$/.test(ident)) {
          return Number(ident);
        }
        return ident;
      })
    : [];
  // Reject leading-zero numeric prerelease identifiers per SemVer 2.0.0
  if (match[4]) {
    for (const rawIdent of match[4].split('.')) {
      if (/^0\d+$/.test(rawIdent)) {
        return null;
      }
    }
  }
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    prerelease,
    raw: trimmed,
  };
}

function compareSemver(a, b) {
  const va = typeof a === 'string' ? parseSemver(a) : a;
  const vb = typeof b === 'string' ? parseSemver(b) : b;
  if (!va || !vb) {
    throw new Error(`Invalid SemVer comparison: "${a}" vs "${b}"`);
  }
  if (va.major !== vb.major) return va.major > vb.major ? 1 : -1;
  if (va.minor !== vb.minor) return va.minor > vb.minor ? 1 : -1;
  if (va.patch !== vb.patch) return va.patch > vb.patch ? 1 : -1;

  const aPre = va.prerelease;
  const bPre = vb.prerelease;
  if (aPre.length === 0 && bPre.length === 0) return 0;
  if (aPre.length === 0) return 1; // Release > pre-release
  if (bPre.length === 0) return -1;

  const len = Math.max(aPre.length, bPre.length);
  for (let i = 0; i < len; i += 1) {
    if (i >= aPre.length) return -1;
    if (i >= bPre.length) return 1;
    const ai = aPre[i];
    const bi = bPre[i];
    if (ai === bi) continue;
    const aNum = typeof ai === 'number';
    const bNum = typeof bi === 'number';
    if (aNum && bNum) return ai > bi ? 1 : -1;
    if (aNum && !bNum) return -1; // Numeric < alphanumeric
    if (!aNum && bNum) return 1;
    return ai > bi ? 1 : -1;
  }
  return 0;
}

function parseVersionOutput(stdout) {
  if (typeof stdout !== 'string') {
    return null;
  }
  const lines = stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  for (const line of lines) {
    const match = /^token-trace\s+v?(\S+)$/i.exec(line);
    if (match) {
      const parsed = parseSemver(match[1]);
      if (parsed) {
        return parsed.raw;
      }
    }
  }
  return null;
}

function getAppPackageVersion(packageRoot = path.resolve(__dirname, '..')) {
  try {
    const pkgPath = path.join(packageRoot, 'package.json');
    const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
    if (typeof pkg.version === 'string' && parseSemver(pkg.version)) {
      return pkg.version;
    }
  } catch {
    // Fall through to null
  }
  return null;
}

function formatUnsupportedPlatformError(platform, arch) {
  return [
    `token-trace: unsupported platform "${platform}/${arch}".`,
    `Supported platforms: ${SUPPORTED_TARGETS_LIST.join(', ')}.`,
    `Download prebuilt archives from ${RELEASES_URL} or build from source with Cargo (${REPOSITORY_URL}).`,
  ].join('\n');
}

function formatMissingPackageError(target, expectedBinaryPath) {
  const details = expectedBinaryPath
    ? ` (expected binary at ${expectedBinaryPath})`
    : '';
  return [
    `token-trace: required platform package "${target.pkgName}" is missing or incomplete${details}.`,
    'This usually happens if optional dependencies were skipped (for example with --omit=optional or --no-optional).',
    'Reinstall with optional dependencies enabled:',
    '  npm install -g @token-trace/app',
    '  # or run directly via:',
    '  npx @token-trace/app@latest',
    `You can also download standalone binaries from ${RELEASES_URL}.`,
  ].join('\n');
}

function resolveBundledBinary(options = {}) {
  const env = options.env || process.env;
  const platform = options.platform || env.TOKEN_TRACE_TEST_PLATFORM || process.platform;
  const arch = options.arch || env.TOKEN_TRACE_TEST_ARCH || process.arch;
  const packageRoot = options.packageRoot || path.resolve(__dirname, '..');

  const target = resolvePlatformTarget(platform, arch);
  if (!target) {
    return {
      ok: false,
      reason: 'unsupported_platform',
      error: formatUnsupportedPlatformError(platform, arch),
    };
  }

  if (Object.prototype.hasOwnProperty.call(env, 'TOKEN_TRACE_TEST_BUNDLED_BIN')) {
    const overridePath = env.TOKEN_TRACE_TEST_BUNDLED_BIN;
    if (!overridePath || overridePath === '__MISSING__' || !isFileSafe(overridePath)) {
      return {
        ok: false,
        reason: 'missing_package',
        target,
        error: formatMissingPackageError(target, overridePath === '__MISSING__' ? '' : overridePath),
      };
    }
    return {
      ok: true,
      target,
      binaryPath: overridePath,
      packageJsonPath: null,
    };
  }

  let pkgJsonPath = null;
  const searchPaths = [packageRoot, path.resolve(packageRoot, '..')];
  if (env.TOKEN_TRACE_TEST_NODE_MODULES_ROOT) {
    searchPaths.unshift(env.TOKEN_TRACE_TEST_NODE_MODULES_ROOT);
  }

  try {
    pkgJsonPath = require.resolve(`${target.pkgName}/package.json`, {
      paths: searchPaths,
    });
  } catch {
    const fallbackCandidates = [
      path.join(packageRoot, 'node_modules', ...target.pkgName.split('/'), 'package.json'),
      path.join(packageRoot, '..', target.dirName, 'package.json'),
    ];
    for (const candidate of fallbackCandidates) {
      if (isFileSafe(candidate)) {
        pkgJsonPath = candidate;
        break;
      }
    }
  }

  if (!pkgJsonPath) {
    return {
      ok: false,
      reason: 'missing_package',
      target,
      error: formatMissingPackageError(target, ''),
    };
  }

  const binaryPath = path.join(path.dirname(pkgJsonPath), ...target.binRelPath);
  if (!isFileSafe(binaryPath)) {
    return {
      ok: false,
      reason: 'missing_binary',
      target,
      error: formatMissingPackageError(target, binaryPath),
    };
  }

  if (platform !== 'win32' && process.platform !== 'win32') {
    try {
      const st = fs.statSync(binaryPath);
      if ((st.mode & 0o111) === 0) {
        fs.chmodSync(binaryPath, 0o755);
      }
    } catch {
      // Best-effort permission repair only
    }
  }

  return {
    ok: true,
    target,
    binaryPath,
    packageJsonPath: pkgJsonPath,
  };
}

function getDesktopCandidatePaths(platform = process.platform, env = process.env, homedir = os.homedir()) {
  if (Object.prototype.hasOwnProperty.call(env, 'TOKEN_TRACE_TEST_DESKTOP_PATHS')) {
    const raw = (env.TOKEN_TRACE_TEST_DESKTOP_PATHS || '').trim();
    if (!raw) {
      return [];
    }
    if (raw.startsWith('[')) {
      try {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          return parsed.filter((p) => typeof p === 'string' && p.length > 0);
        }
      } catch {
        return [];
      }
    }
    return raw.split(path.delimiter).filter(Boolean);
  }

  if (platform === 'win32') {
    const localAppData =
      env.LOCALAPPDATA ||
      (env.USERPROFILE
        ? path.win32.join(env.USERPROFILE, 'AppData', 'Local')
        : homedir
          ? path.win32.join(homedir, 'AppData', 'Local')
          : '');
    if (!localAppData) {
      return [];
    }
    return [path.win32.join(localAppData, 'Programs', 'Token Trace', 'token-trace.exe')];
  }

  if (platform === 'darwin') {
    const candidates = ['/Applications/Token Trace.app/Contents/MacOS/token-trace'];
    const home = env.HOME || homedir;
    if (home) {
      candidates.push(
        path.posix.join(home, 'Applications', 'Token Trace.app', 'Contents', 'MacOS', 'token-trace')
      );
    }
    return candidates;
  }

  if (platform === 'linux') {
    const home = env.HOME || homedir;
    const xdgDataHome = env.XDG_DATA_HOME || (home ? path.posix.join(home, '.local', 'share') : '');
    if (!xdgDataHome) {
      return [];
    }
    return [path.posix.join(xdgDataHome, 'token-trace', 'token-trace')];
  }

  return [];
}

function spawnBinary(binaryPath, args, spawnOptions = {}, env = process.env) {
  if (env && env.TOKEN_TRACE_TEST_NODE_SHIM === '1' && /\.(?:c|m)?js$/i.test(binaryPath)) {
    return spawnSync(process.execPath, [binaryPath, ...args], spawnOptions);
  }
  return spawnSync(binaryPath, args, spawnOptions);
}

function probeBinaryVersion(binaryPath, env = process.env) {
  try {
    const result = spawnBinary(
      binaryPath,
      ['--version'],
      {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
        timeout: 3000,
        windowsHide: true,
        env,
      },
      env
    );
    if (result.error || result.status !== 0) {
      return null;
    }
    return parseVersionOutput(result.stdout || '');
  } catch {
    return null;
  }
}

function detectNpxInvocation(bundledBinaryPath, env = process.env, launcherDir = __dirname) {
  if (Object.prototype.hasOwnProperty.call(env, 'TOKEN_TRACE_TEST_LAUNCHER_PATH')) {
    return isNpxPath(env.TOKEN_TRACE_TEST_LAUNCHER_PATH);
  }
  if (isNpxPath(launcherDir) || isNpxPath(safeRealpath(launcherDir))) {
    return true;
  }
  if (bundledBinaryPath && (isNpxPath(bundledBinaryPath) || isNpxPath(safeRealpath(bundledBinaryPath)))) {
    return true;
  }
  return false;
}

function selectExecutionPlan(options) {
  const {
    args = [],
    bundledBinaryPath,
    bundledVersion = null,
    isNpx = false,
    platform = process.platform,
    env = process.env,
    desktopCandidates = [],
    fileExists = isFileSafe,
    probeVersion = (binPath) => probeBinaryVersion(binPath, env),
  } = options;

  // Ephemeral npx runs and explicit lifecycle commands always execute the bundled binary directly.
  if (isNpx || args.includes('--install') || args.includes('--uninstall')) {
    return {
      targetBin: bundledBinaryPath,
      upgradeDesktopFirst: false,
      reason: isNpx ? 'npx_ephemeral' : 'explicit_lifecycle_flag',
    };
  }

  const existingDesktopBins = desktopCandidates.filter(
    (candidate) =>
      candidate &&
      fileExists(candidate) &&
      !pathsReferToSameFile(candidate, bundledBinaryPath, platform)
  );

  if (existingDesktopBins.length === 0) {
    return {
      targetBin: bundledBinaryPath,
      upgradeDesktopFirst: false,
      reason: 'no_desktop_install',
    };
  }

  let bestDesktop = null;
  for (const candidate of existingDesktopBins) {
    const version = probeVersion(candidate);
    if (!version || !parseSemver(version)) {
      continue;
    }
    if (!bestDesktop || compareSemver(version, bestDesktop.version) > 0) {
      bestDesktop = { path: candidate, version };
    }
  }

  if (!bestDesktop) {
    return {
      targetBin: bundledBinaryPath,
      upgradeDesktopFirst: false,
      reason: 'desktop_version_unavailable',
    };
  }

  const effectiveBundledVersion =
    (bundledVersion && parseSemver(bundledVersion) ? bundledVersion : null) ||
    probeVersion(bundledBinaryPath);

  if (!effectiveBundledVersion || !parseSemver(effectiveBundledVersion)) {
    return {
      targetBin: bundledBinaryPath,
      upgradeDesktopFirst: false,
      reason: 'bundled_version_unavailable',
    };
  }

  const cmp = compareSemver(effectiveBundledVersion, bestDesktop.version);
  if (cmp > 0) {
    const noDesktop = env.TOKEN_TRACE_NO_DESKTOP === '1';
    return {
      targetBin: bundledBinaryPath,
      upgradeDesktopFirst: !noDesktop,
      reason: noDesktop ? 'bundled_newer_upgrade_suppressed' : 'bundled_newer_upgrade_desktop',
      desktopBin: bestDesktop.path,
      desktopVersion: bestDesktop.version,
      bundledVersion: effectiveBundledVersion,
    };
  }

  if (cmp < 0) {
    return {
      targetBin: bestDesktop.path,
      upgradeDesktopFirst: false,
      reason: 'desktop_newer_forward',
      desktopBin: bestDesktop.path,
      desktopVersion: bestDesktop.version,
      bundledVersion: effectiveBundledVersion,
    };
  }

  return {
    targetBin: bundledBinaryPath,
    upgradeDesktopFirst: false,
    reason: 'versions_equal',
    desktopBin: bestDesktop.path,
    desktopVersion: bestDesktop.version,
    bundledVersion: effectiveBundledVersion,
  };
}

function runCli(argv = process.argv.slice(2), options = {}) {
  const env = options.env || process.env;
  const platform = options.platform || env.TOKEN_TRACE_TEST_PLATFORM || process.platform;
  const arch = options.arch || env.TOKEN_TRACE_TEST_ARCH || process.arch;
  const stderr = options.stderr || process.stderr;
  const packageRoot = options.packageRoot || path.resolve(__dirname, '..');

  const resolved = resolveBundledBinary({ env, platform, arch, packageRoot });
  if (!resolved.ok) {
    stderr.write(`${resolved.error}\n`);
    return 1;
  }

  const bundledBinaryPath = resolved.binaryPath;
  const isNpx = detectNpxInvocation(bundledBinaryPath, env, options.launcherDir || __dirname);
  const bundledVersion =
    env.TOKEN_TRACE_TEST_BUNDLED_VERSION || getAppPackageVersion(packageRoot);
  const desktopCandidates = getDesktopCandidatePaths(platform, env, options.homedir);

  const plan = selectExecutionPlan({
    args: argv,
    bundledBinaryPath,
    bundledVersion,
    isNpx,
    platform,
    env,
    desktopCandidates,
  });

  if (plan.upgradeDesktopFirst) {
    try {
      spawnBinary(
        bundledBinaryPath,
        ['--install', '--quiet'],
        {
          stdio: 'ignore',
          timeout: 15000,
          windowsHide: true,
          env,
        },
        env
      );
    } catch {
      // Non-fatal: continue executing the bundled binary
    }
  }

  const result = spawnBinary(
    plan.targetBin,
    argv,
    {
      stdio: 'inherit',
      windowsHide: false,
      env,
    },
    env
  );

  if (result.error) {
    stderr.write(`token-trace: failed to launch "${plan.targetBin}": ${result.error.message}\n`);
    return 1;
  }

  return typeof result.status === 'number' ? result.status : 1;
}

module.exports = {
  PLATFORM_TARGETS,
  SUPPORTED_TARGETS_LIST,
  resolvePlatformTarget,
  resolveBundledBinary,
  isNpxPath,
  detectNpxInvocation,
  parseSemver,
  compareSemver,
  parseVersionOutput,
  getDesktopCandidatePaths,
  spawnBinary,
  probeBinaryVersion,
  selectExecutionPlan,
  runCli,
};

if (require.main === module) {
  const exitCode = runCli(process.argv.slice(2));
  process.exit(exitCode);
}
