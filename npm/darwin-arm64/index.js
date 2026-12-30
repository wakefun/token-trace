'use strict';

const path = require('path');

const appBundlePath = path.join(__dirname, 'Token Trace.app');
const binaryPath = path.join(appBundlePath, 'Contents', 'MacOS', 'token-trace');

module.exports = {
  appBundlePath,
  binaryPath,
  platform: 'darwin',
  arch: 'arm64',
};
