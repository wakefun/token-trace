'use strict';

const path = require('path');

const binaryPath = path.join(__dirname, 'bin', 'token-trace.exe');

module.exports = {
  binaryPath,
  platform: 'win32',
  arch: 'arm64',
};
