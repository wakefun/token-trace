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
const POSTINSTALL_PATH = path.join(REPO_ROOT, 'npm', 'app', 'scripts', 'postinstall.js');

const require = createRequire(import.meta.url);
const postinstall = require(POSTINSTALL_PATH);

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function writeMockBinary(filePath, { logFile, exitCode = 0 }) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const script = `'use strict';
const fs = require('fs');
const args = process.argv.slice(2);
fs.appendFileSync(${JSON.stringify(logFile)}, JSON.stringify({ args }) + '\\n', 'utf8');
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

function runPostinstallProcess(envOverrides = {}) {
  const env = { ...process.env };
  // Strip all CI and npm global env vars so tests run deterministically even inside CI runners
  for (const key of postinstall.CI_ENV_KEYS) {
    delete env[key];
  }
  delete env.npm_config_global;
  delete env.TOKEN_TRACE_NO_DESKTOP;
  delete env.TOKEN_TRACE_TEST_BUNDLED_BIN;
  delete env.TOKEN_TRACE_TEST_LAUNCHER_PATH;
  delete env.TOKEN_TRACE_TEST_PLATFORM;
  delete env.TOKEN_TRACE_TEST_ARCH;
  Object.assign(env, { TOKEN_TRACE_TEST_NODE_SHIM: '1' }, envOverrides);

  return spawnSync(process.execPath, [POSTINSTALL_PATH], {
    encoding: 'utf8',
    env,
  });
}

test('scripts/postinstall.js has LF-only line endings', () => {
  const bytes = fs.readFileSync(POSTINSTALL_PATH);
  assert.equal(bytes.includes(0x0d), false, 'postinstall.js must not contain CR bytes');
});

test('isCiEnv recognizes standard CI indicators and ignores false/0/empty', () => {
  assert.equal(postinstall.isCiEnv({}), false);
  assert.equal(postinstall.isCiEnv({ CI: 'false' }), false);
  assert.equal(postinstall.isCiEnv({ CI: '0' }), false);
  assert.equal(postinstall.isCiEnv({ CI: '' }), false);
  assert.equal(postinstall.isCiEnv({ CI: 'true' }), true);
  assert.equal(postinstall.isCiEnv({ CI: '1' }), true);
  assert.equal(postinstall.isCiEnv({ GITHUB_ACTIONS: 'true' }), true);
  assert.equal(postinstall.isCiEnv({ GITLAB_CI: 'true' }), true);
  assert.equal(postinstall.isCiEnv({ CIRCLECI: 'true' }), true);
  assert.equal(postinstall.isCiEnv({ BUILDKITE: 'true' }), true);
  assert.equal(postinstall.isCiEnv({ TF_BUILD: 'True' }), true);
  assert.equal(postinstall.isCiEnv({ JENKINS_URL: 'https://ci.example.com' }), true);
});

test('interactive global install invokes <bundled_bin> --install --quiet and exits 0', () => {
  const tmp = makeTempDir('tt-postinstall-global-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const mockBin = path.join(tmp, 'mock-bin.js');
    writeMockBinary(mockBin, { logFile, exitCode: 0 });

    const res = runPostinstallProcess({
      npm_config_global: 'true',
      TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
    });

    assert.equal(res.status, 0);
    assert.equal(res.stderr.trim(), '');
    assert.deepEqual(readLog(logFile), [{ args: ['--install', '--quiet'] }]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('local install, CI env, _npx cache, and TOKEN_TRACE_NO_DESKTOP=1 spawn zero processes and exit 0', () => {
  const tmp = makeTempDir('tt-postinstall-guards-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const mockBin = path.join(tmp, 'mock-bin.js');
    writeMockBinary(mockBin, { logFile, exitCode: 0 });

    const scenarios = [
      // Local install (npm_config_global unset)
      {
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/project/node_modules/@token-trace/app',
      },
      // Explicit npm_config_global=false
      {
        npm_config_global: 'false',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/project/node_modules/@token-trace/app',
      },
      // CI=true
      {
        npm_config_global: 'true',
        CI: 'true',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
      },
      // GITHUB_ACTIONS=true
      {
        npm_config_global: 'true',
        GITHUB_ACTIONS: 'true',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
      },
      // TOKEN_TRACE_NO_DESKTOP=1
      {
        npm_config_global: 'true',
        TOKEN_TRACE_NO_DESKTOP: '1',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
      },
      // _npx cache path (Unix)
      {
        npm_config_global: 'true',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: '/home/dev/.npm/_npx/9876/node_modules/@token-trace/app',
      },
      // _npx cache path (Windows)
      {
        npm_config_global: 'true',
        TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
        TOKEN_TRACE_TEST_LAUNCHER_PATH: 'C:\\Users\\dev\\AppData\\Local\\npm-cache\\_npx\\9876\\node_modules\\@token-trace\\app',
      },
    ];

    for (const envOverrides of scenarios) {
      const res = runPostinstallProcess(envOverrides);
      assert.equal(res.status, 0);
      assert.equal(res.stderr.trim(), '');
    }

    assert.deepEqual(readLog(logFile), []);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('missing binary during eligible global postinstall emits non-blocking hint and exits 0', () => {
  const res = runPostinstallProcess({
    npm_config_global: 'true',
    TOKEN_TRACE_TEST_BUNDLED_BIN: '__MISSING__',
    TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
  });

  assert.equal(res.status, 0);
  assert.match(res.stderr, /token-trace --install/);
});

test('failing --install --quiet during eligible global postinstall emits non-blocking hint and exits 0', () => {
  const tmp = makeTempDir('tt-postinstall-fail-');
  try {
    const logFile = path.join(tmp, 'calls.jsonl');
    const mockBin = path.join(tmp, 'failing-bin.js');
    writeMockBinary(mockBin, { logFile, exitCode: 1 });

    const res = runPostinstallProcess({
      npm_config_global: 'true',
      TOKEN_TRACE_TEST_BUNDLED_BIN: mockBin,
      TOKEN_TRACE_TEST_LAUNCHER_PATH: '/usr/local/lib/node_modules/@token-trace/app',
    });

    assert.equal(res.status, 0);
    assert.match(res.stderr, /token-trace --install/);
    assert.deepEqual(readLog(logFile), [{ args: ['--install', '--quiet'] }]);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
