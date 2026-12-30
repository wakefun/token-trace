'use strict';

const path = require('path');
const launcher = require('../bin/token-trace.js');

const CI_ENV_KEYS = Object.freeze([
  'CI',
  'GITHUB_ACTIONS',
  'CONTINUOUS_INTEGRATION',
  'GITLAB_CI',
  'CIRCLECI',
  'BUILDKITE',
  'TF_BUILD',
  'JENKINS_URL',
  'BUILD_NUMBER',
]);

const NON_BLOCKING_HINT =
  'token-trace: desktop shortcut setup was skipped. Run "token-trace --install" manually to create desktop shortcuts.';

function isTruthyEnvFlag(value) {
  if (value === undefined || value === null) {
    return false;
  }
  const normalized = String(value).trim().toLowerCase();
  return normalized !== '' && normalized !== '0' && normalized !== 'false';
}

function isCiEnv(env = process.env) {
  if (!env) {
    return false;
  }
  return CI_ENV_KEYS.some((key) => isTruthyEnvFlag(env[key]));
}

function shouldRunPostinstall(env = process.env, packageRoot = path.resolve(__dirname, '..')) {
  if (!env) {
    return { run: false, reason: 'missing_env' };
  }
  if (env.npm_config_global !== 'true') {
    return { run: false, reason: 'not_global' };
  }
  if (isCiEnv(env)) {
    return { run: false, reason: 'ci_env' };
  }
  if (env.TOKEN_TRACE_NO_DESKTOP === '1') {
    return { run: false, reason: 'opt_out' };
  }
  if (launcher.detectNpxInvocation('', env, packageRoot)) {
    return { run: false, reason: 'npx_cache' };
  }
  return { run: true, reason: 'eligible' };
}

function runPostinstall(options = {}) {
  const env = options.env || process.env;
  const packageRoot = options.packageRoot || path.resolve(__dirname, '..');
  const warn = options.warn || ((msg) => console.warn(msg));

  try {
    const decision = shouldRunPostinstall(env, packageRoot);
    if (!decision.run) {
      return { exitCode: 0, invoked: false, reason: decision.reason };
    }

    const resolved = launcher.resolveBundledBinary({ env, packageRoot });
    if (!resolved.ok) {
      warn(NON_BLOCKING_HINT);
      return { exitCode: 0, invoked: false, reason: resolved.reason || 'missing_binary' };
    }

    if (
      !Object.prototype.hasOwnProperty.call(env, 'TOKEN_TRACE_TEST_LAUNCHER_PATH') &&
      launcher.isNpxPath(resolved.binaryPath)
    ) {
      return { exitCode: 0, invoked: false, reason: 'npx_binary_path' };
    }

    const result = launcher.spawnBinary(
      resolved.binaryPath,
      ['--install', '--quiet'],
      {
        stdio: 'ignore',
        timeout: 20000,
        windowsHide: true,
        env,
      },
      env
    );

    if (result.error || result.status !== 0) {
      warn(NON_BLOCKING_HINT);
      return { exitCode: 0, invoked: true, succeeded: false, reason: 'install_failed' };
    }

    return { exitCode: 0, invoked: true, succeeded: true, reason: 'installed' };
  } catch {
    try {
      warn(NON_BLOCKING_HINT);
    } catch {
      // Never allow postinstall logging to fail npm install
    }
    return { exitCode: 0, invoked: false, succeeded: false, reason: 'exception' };
  }
}

module.exports = {
  CI_ENV_KEYS,
  NON_BLOCKING_HINT,
  isCiEnv,
  shouldRunPostinstall,
  runPostinstall,
};

if (require.main === module) {
  runPostinstall();
  process.exit(0);
}
