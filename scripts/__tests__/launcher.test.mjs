'use strict';

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..', '..');
const LAUNCHER_PATH = path.join(REPO_ROOT, 'npm', 'app', 'bin', 'token-trace.js');

const require = createRequire(import.meta.url);
const launcher = require(LAUNCHER_PATH);

function makeTempDir(prefix) {
  return fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), prefix)));
}

function writeMockBinary(filePath, { name, version, logFile, exitCode = 0, failInstall = false }) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const script = `'use strict';
const fs = require('fs');
const args = process.argv.slice(2);
const logFile = ${JSON.stringify(logFile)};
fs.appendFileSync(logFile, JSON.stringify({ binary: ${JSON.stringify(name)}, args }) + '\\n', 'utf8');
if (args.length === 1 && args[0] === '--version') {
  process.stdout.write('token-trace ' + ${JSON.stringify(version)} + '\\n');
  process.exit(0);
}
if (${JSON.stringify(failInstall)} && args.includes('--install')) {
  process.stderr.write('simulated install failure\\n');
  process.exit(2);
}
process.stdout.write('RAN:' + ${JSON.stringify(name)} + ':' + args.join(' ') + '\\n');
process.exit(${Number(exitCode)});
`;
  fs.writeFileSync(filePath, script, 'utf8');
}

function readLog(logFile) {
  if (!fs.existsSync(logFile)) return [];
  return fs
    .readFileSync(logFile, 'utf8')
    .trim()
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

function runLauncherProcess(args, envOverrides = {}) {
  const env = { ...process.env };
  delete env.TOKEN_TRACE_NO_DESKTOP;
  delete env.TOKEN_TRACE_TEST_BUNDLED_BIN;
  delete env.TOKEN_TRACE_TEST_BUNDLED_VERSION;
  delete env.TOKEN_TRACE_TEST_DESKTOP_PATHS;
  delete env.TOKEN_TRACE_TEST_LAUNCHER_PATH;
  delete env.TOKEN_TRACE_TEST_PLATFORM;
  delete env.TOKEN_TRACE_TEST_ARCH;
  delete env.TOKEN_TRACE_TEST_NODE_MODULES_ROOT;
  Object.assign(env, { TOKEN_TRACE_TEST_NODE_SHIM: '1' }, envOverrides);

  return spawnSync(process.execPath, [LAUNCHER_PATH, ...args], {
    encoding: 'utf8',
    env,
  });
}

test('bin/token-trace.js has LF-only line endings and valid node shebang', () => {
  const bytes = fs.readFileSync(LAUNCHER_PATH);
  assert.equal(bytes.includes(0x0d), false, 'bin/token-trace.js must not contain CR bytes');
  assert.ok(
    bytes.subarray(0, 20).toString('utf8').startsWith('#!/usr/bin/env node\n'),
    'bin/token-trace.js must begin with #!/usr/bin/env node\\n'
  );
});

test('resolvePlatformTarget maps all 6 supported targets and rejects unsupported ones', () => {
  const cases = [
    ['win32', 'x64', '@token-trace/win32-x64', ['bin', 'token-trace.exe']],
    ['win32', 'arm64', '@token-trace/win32-arm64', ['bin', 'token-trace.exe']],
    ['darwin', 'arm64', '@token-trace/darwin-arm64', ['Token Trace.app', 'Contents', 'MacOS', 'token-trace']],
    ['darwin', 'x64', '@token-trace/darwin-x64', ['Token Trace.app', 'Contents', 'MacOS', 'token-trace']],
    ['linux', 'x64', '@token-trace/linux-x64', ['bin', 'token-trace']],
    ['linux', 'arm64', '@token-trace/linux-arm64', ['bin', 'token-trace']],
  ];
  for (const [platform, arch, expectedPkg, expectedBin] of cases) {
    const res = launcher.resolvePlatformTarget(platform, arch);
    assert.ok(res, `expected target for ${platform}/${arch}`);
    assert.equal(res.pkgName, expectedPkg);
    assert.deepEqual([...res.binRelPath], expectedBin);
  }
  assert.equal(launcher.resolvePlatformTarget('freebsd', 'x64'), null);
  assert.equal(launcher.resolvePlatformTarget('linux', 'ia32'), null);
});

test('isNpxPath detects Unix and Windows _npx segments case-insensitively', () => {
  assert.equal(launcher.isNpxPath('/home/user/.npm/_npx/abc123/node_modules/@token-trace/app/bin'), true);
  assert.equal(launcher.isNpxPath('C:\\Users\\dev\\AppData\\Local\\npm-cache\\_npx\\123\\node_modules'), true);
  assert.equal(launcher.isNpxPath('C:\\Users\\dev\\AppData\\Local\\npm-cache\\_NPX\\123'), true);
  assert.equal(launcher.isNpxPath('/usr/local/lib/node_modules/@token-trace/app/bin'), false);
  assert.equal(launcher.isNpxPath('C:\\Users\\dev\\AppData\\Roaming\\npm\\node_modules\\@token-trace\\app'), false);
  assert.equal(launcher.isNpxPath('/tmp/not_npx_dir/app'), false);
});

test('compareSemver implements SemVer 2.0.0 precedence including prereleases', () => {
  assert.equal(launcher.compareSemver('0.2.0', '0.1.1'), 1);
  assert.equal(launcher.compareSemver('0.1.1', '0.2.0'), -1);
  assert.equal(launcher.compareSemver('0.2.0', '0.2.0'), 0);
  assert.equal(launcher.compareSemver('0.2.0', '0.2.0-rc.1'), 1);
  assert.equal(launcher.compareSemver('0.2.0-rc.1', '0.2.0'), -1);
  assert.equal(launcher.compareSemver('0.2.0-rc.10', '0.2.0-rc.2'), 1);
  assert.equal(launcher.compareSemver('0.2.0-beta.1', '0.2.0-alpha.9'), 1);
  assert.equal(launcher.compareSemver('0.2.0-1', '0.2.0-alpha'), -1);
  assert.equal(launcher.compareSemver('0.2.0+build.1', '0.2.0+build.2'), 0);
});

test('getDesktopCandidatePaths returns canonical paths for Windows, macOS, and Linux', () => {
  const winPaths = launcher.getDesktopCandidatePaths('win32', { LOCALAPPDATA: 'C:\\Users\\u\\AppData\\Local' }, 'C:\\Users\\u');
  assert.deepEqual(winPaths, ['C:\\Users\\u\\AppData\\Local\\Programs\\Token Trace\\token-trace.exe']);

  const macPaths = launcher.getDesktopCandidatePaths('darwin', { HOME: '/Users/u' }, '/Users/u');
  assert.deepEqual(macPaths, [
    '/Applications/Token Trace.app/Contents/MacOS/token-trace',
    '/Users/u/Applications/Token Trace.app/Contents/MacOS/token-trace',
  ]);

  const linuxPaths = launcher.getDesktopCandidatePaths('linux', { XDG_DATA_HOME: '/home/u/.xdg' }, '/home/u');
  assert.deepEqual(linuxPaths, ['/home/u/.xdg/token-trace/token-trace']);

  const linuxFallback = launcher.getDesktopCandidatePaths('linux', { HOME: '/home/u' }, '/home/u');
  assert.deepEqual(linuxFallback, ['/home/u/.local/share/token-trace/token-trace']);
});

test('unsupported platform exits 1 with actionable stderr listing 6 targets and release URL', () => {
  const res = runLauncherProcess(['--version'], {
    TOKEN_TRACE_TEST_PLATFORM: 'freebsd',
    TOKEN_TRACE_TEST_ARCH: 'x64',
  });
  assert.equal(res.status, 1);
  assert.match(res.stderr, /unsupported platform "freebsd\/x64"/i);
  assert.match(res.stderr, /win32\/x64/);
  assert.match(res.stderr, /darwin\/arm64/);
  assert.match(res.stderr, /linux\/arm64/);
  assert.match(res.stderr, /github\.com\/wakefun\/token-trace\/releases/);
});

test('missing optional platform dependency exits 1 with actionable reinstall hint', () => {
  const res = runLauncherProcess(['--version'], {
    TOKEN_TRACE_TEST_PLATFORM: 'linux',
    TOKEN_TRACE_TEST_ARCH: 'x64',
    TOKEN_TRACE_TEST_BUNDLED_BIN: '__MISSING__',
  });
  assert.equal(res.status, 1);
  assert.match(res.stderr, /@token-trace\/linux-x64/);
  assert.match(res.stderr, /--omit=optional|--no-optional/);
});

test('ephemeral _npx invocation runs bundled binary directly with zero desktop mutations and propagates exit code', () => {
  const tmp = makeTempDir('tt-launcher-npx-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.3.0', logFile, exitCode: 7 });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.1.0', logFile, exitCode: 0 });

    const res = runLauncherProcess(['--verify-local', '--json'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.3.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/home/dev/.npm/_npx/abcdef/node_modules/@token-trace/app/bin',
    });

    assert.equal(res.status, 7);
    assert.match(res.stdout, /RAN:bundled:--verify-local --json/);
    const calls = readLog(logFile);
    assert.deepEqual(calls, [{ binary: 'bundled', args: ['--verify-local', '--json'] }]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('ephemeral _npx with explicit --install or --uninstall forwards exact flags to bundled binary', () => {
  const tmp = makeTempDir('tt-launcher-npx-flags-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.2.0', logFile, exitCode: 0 });

    const resInstall = runLauncherProcess(['--install', '--quiet'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: '[]',
      TOKEN_TRACE_TEST_LAUNCHER_PATH: 'C:\\Users\\u\\AppData\\Local\\npm-cache\\_npx\\123\\bin',
    });
    assert.equal(resInstall.status, 0);

    const resUninstall = runLauncherProcess(['--uninstall'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: '[]',
      TOKEN_TRACE_TEST_LAUNCHER_PATH: 'C:\\Users\\u\\AppData\\Local\\npm-cache\\_npx\\123\\bin',
    });
    assert.equal(resUninstall.status, 0);

    assert.deepEqual(readLog(logFile), [
      { binary: 'bundled', args: ['--install', '--quiet'] },
      { binary: 'bundled', args: ['--uninstall'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx with node_modules > desktop silently runs --install --quiet then executes bundled binary', () => {
  const tmp = makeTempDir('tt-launcher-upgrade-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.3.0', logFile });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.2.0', logFile });

    const res = runLauncherProcess(['--verify-local'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.3.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });

    assert.equal(res.status, 0);
    assert.match(res.stdout, /RAN:bundled:--verify-local/);
    assert.deepEqual(readLog(logFile), [
      { binary: 'desktop', args: ['--version'] },
      { binary: 'bundled', args: ['--install', '--quiet'] },
      { binary: 'bundled', args: ['--verify-local'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx silent desktop upgrade error is non-fatal and still launches bundled binary', () => {
  const tmp = makeTempDir('tt-launcher-upgrade-fail-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.3.0', logFile, failInstall: true });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.2.0', logFile });

    const res = runLauncherProcess(['--verify-local'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.3.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });

    assert.equal(res.status, 0);
    assert.match(res.stdout, /RAN:bundled:--verify-local/);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx with TOKEN_TRACE_NO_DESKTOP=1 suppresses silent desktop upgrade', () => {
  const tmp = makeTempDir('tt-launcher-nodesktop-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.3.0', logFile });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.2.0', logFile });

    const res = runLauncherProcess(['--verify-local'], {
      TOKEN_TRACE_NO_DESKTOP: '1',
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.3.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });

    assert.equal(res.status, 0);
    assert.deepEqual(readLog(logFile), [
      { binary: 'desktop', args: ['--version'] },
      { binary: 'bundled', args: ['--verify-local'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx with desktop > node_modules forwards execution and exit code to highest desktop binary (including macOS multi-candidate)', () => {
  const tmp = makeTempDir('tt-launcher-forward-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const systemMacBin = path.join(tmp, 'sys-mac.js');
    const userMacBin = path.join(tmp, 'user-mac.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.2.0', logFile });
    writeMockBinary(systemMacBin, { name: 'sys-mac', version: '0.2.1', logFile, exitCode: 3 });
    writeMockBinary(userMacBin, { name: 'user-mac', version: '0.4.0', logFile, exitCode: 5 });

    const res = runLauncherProcess(['--verify-local', '--json'], {
      TOKEN_TRACE_TEST_PLATFORM: 'darwin',
      TOKEN_TRACE_TEST_ARCH: 'arm64',
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([systemMacBin, userMacBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/opt/homebrew/lib/node_modules/@token-trace/app/bin',
    });

    assert.equal(res.status, 5);
    assert.match(res.stdout, /RAN:user-mac:--verify-local --json/);
    assert.deepEqual(readLog(logFile), [
      { binary: 'sys-mac', args: ['--version'] },
      { binary: 'user-mac', args: ['--version'] },
      { binary: 'user-mac', args: ['--verify-local', '--json'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx with absent desktop copy or equal versions runs bundled binary with zero --install calls', () => {
  const tmp = makeTempDir('tt-launcher-noop-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.2.0', logFile });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.2.0', logFile });

    // Absent desktop
    const resAbsent = runLauncherProcess(['--verify-local'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([path.join(tmp, 'does-not-exist.js')]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });
    assert.equal(resAbsent.status, 0);

    // Equal desktop version
    const resEqual = runLauncherProcess(['--verify-local'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });
    assert.equal(resEqual.status, 0);

    assert.deepEqual(readLog(logFile), [
      { binary: 'bundled', args: ['--verify-local'] },
      { binary: 'desktop', args: ['--version'] },
      { binary: 'bundled', args: ['--verify-local'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('non-_npx with explicit --install or --uninstall bypasses newer desktop forwarding and runs bundled binary', () => {
  const tmp = makeTempDir('tt-launcher-explicit-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const bundledBin = path.join(tmp, 'bundled.js');
    const desktopBin = path.join(tmp, 'desktop.js');
    writeMockBinary(bundledBin, { name: 'bundled', version: '0.2.0', logFile });
    writeMockBinary(desktopBin, { name: 'desktop', version: '0.9.0', logFile });

    const resInstall = runLauncherProcess(['--install'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });
    assert.equal(resInstall.status, 0);

    const resUninstall = runLauncherProcess(['--uninstall'], {
      TOKEN_TRACE_TEST_BUNDLED_BIN: bundledBin,
      TOKEN_TRACE_TEST_BUNDLED_VERSION: '0.2.0',
      TOKEN_TRACE_TEST_DESKTOP_PATHS: JSON.stringify([desktopBin]),
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app/bin',
    });
    assert.equal(resUninstall.status, 0);

    assert.deepEqual(readLog(logFile), [
      { binary: 'bundled', args: ['--install'] },
      { binary: 'bundled', args: ['--uninstall'] },
    ]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('resolveBundledBinary locates platform binaries across staged node_modules/@token-trace/* layout for all 6 targets', () => {
  const tmp = makeTempDir('tt-launcher-resolve-');
  try {
    const scopeDir = path.join(tmp, 'node_modules', '@token-trace');
    const appDir = path.join(scopeDir, 'app');
    fs.mkdirSync(appDir, { recursive: true });
    fs.writeFileSync(path.join(appDir, 'package.json'), JSON.stringify({ name: '@token-trace/app', version: '0.2.0' }));

    const targets = [
      ['win32', 'x64', 'win32-x64', ['bin', 'token-trace.exe']],
      ['win32', 'arm64', 'win32-arm64', ['bin', 'token-trace.exe']],
      ['darwin', 'arm64', 'darwin-arm64', ['Token Trace.app', 'Contents', 'MacOS', 'token-trace']],
      ['darwin', 'x64', 'darwin-x64', ['Token Trace.app', 'Contents', 'MacOS', 'token-trace']],
      ['linux', 'x64', 'linux-x64', ['bin', 'token-trace']],
      ['linux', 'arm64', 'linux-arm64', ['bin', 'token-trace']],
    ];

    for (const [platform, arch, dirName, binRel] of targets) {
      const pkgDir = path.join(scopeDir, dirName);
      const binPath = path.join(pkgDir, ...binRel);
      fs.mkdirSync(path.dirname(binPath), { recursive: true });
      fs.writeFileSync(
        path.join(pkgDir, 'package.json'),
        JSON.stringify({ name: `@token-trace/${dirName}`, version: '0.2.0' })
      );
      fs.writeFileSync(binPath, 'mock-binary');

      const resolved = launcher.resolveBundledBinary({
        platform,
        arch,
        packageRoot: appDir,
        env: {},
      });
      assert.equal(resolved.ok, true, `expected ${platform}/${arch} to resolve`);
      assert.equal(resolved.binaryPath, binPath);
    }

    // Remove one binary to confirm missing_binary error path
    fs.rmSync(path.join(scopeDir, 'linux-x64', 'bin', 'token-trace'));
    const missingBin = launcher.resolveBundledBinary({
      platform: 'linux',
      arch: 'x64',
      packageRoot: appDir,
      env: {},
    });
    assert.equal(missingBin.ok, false);
    assert.equal(missingBin.reason, 'missing_binary');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
