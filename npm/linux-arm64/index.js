'use strict';

const path = require('path');

const binaryPath = path.join(__dirname, 'bin', 'token-trace');
const iconPath = path.join(__dirname, 'assets', 'icon.png');

module.exports = {
  binaryPath,
  iconPath,
  platform: 'linux',
  arch: 'arm64',
};
