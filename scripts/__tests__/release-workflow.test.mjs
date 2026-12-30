'use strict';

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..', '..');
const WORKFLOWS_DIR = path.join(REPO_ROOT, '.github', 'workflows');
const RELEASE_YML_PATH = path.join(WORKFLOWS_DIR, 'release.yml');

function extractJobSection(yamlText, jobName) {
  const lines = yamlText.split(/\r?\n/);
  const startIdx = lines.findIndex((line) => line === `  ${jobName}:`);
  assert.notEqual(startIdx, -1, `Expected job "${jobName}" in release.yml`);
  let endIdx = lines.length;
  for (let i = startIdx + 1; i < lines.length; i += 1) {
    if (/^  [a-zA-Z0-9_-]+:\s*$/.test(lines[i])) {
      endIdx = i;
      break;
    }
  }
  return lines.slice(startIdx, endIdx).join('\n');
}

test('single release workflow file exists with LF line endings and zero external secrets', () => {
  const files = fs.readdirSync(WORKFLOWS_DIR).filter((f) => !f.startsWith('.'));
  assert.deepEqual(files, ['release.yml'], 'Only .github/workflows/release.yml may exist');

  const rawBytes = fs.readFileSync(RELEASE_YML_PATH);
  assert.equal(rawBytes.includes(0x0d), false, 'release.yml must use LF line endings');

  const yaml = rawBytes.toString('utf8');
  assert.equal(yaml.includes('secrets.'), false, 'release.yml must use zero external secrets');
  assert.match(yaml, /^permissions:\n  contents: read$/m);
  assert.equal(yaml.includes('::warning::Tag'), false, 'tag version mismatch must be hard fail, not warning');
});

test('build job checks manifest parity, sets up Windows ARM64 clang.exe, and separates npm-payload-* from release-*', () => {
  const yaml = fs.readFileSync(RELEASE_YML_PATH, 'utf8');
  const buildJob = extractJobSection(yaml, 'build');

  assert.match(buildJob, /permissions:\n      contents: read/);
  assert.match(buildJob, /verify-npm-packages\.mjs --manifests-only --expected-tag/);
  assert.match(buildJob, /Ensure LLVM clang\.exe is on PATH for ARM64 ring build/);
  assert.match(buildJob, /C:\\Program Files\\LLVM\\bin/);
  assert.match(buildJob, /VC\\Tools\\Llvm/);
  assert.match(buildJob, /npm-payload\/darwin-x64\/Token-Trace-app\.tar\.gz/);
  assert.match(buildJob, /npm-payload\/darwin-arm64\/Token-Trace-app\.tar\.gz/);
  assert.match(buildJob, /name: \$\{\{ matrix\.artifact_name \}\}\n          path: dist\/\*/);
  assert.match(buildJob, /name: npm-payload-\$\{\{ matrix\.label \}\}\n          path: npm-payload\n/);
});

test('bundle job preserves strict 6-file release-* contract without npm-payload pollution', () => {
  const yaml = fs.readFileSync(RELEASE_YML_PATH, 'utf8');
  const bundleJob = extractJobSection(yaml, 'bundle');

  assert.match(bundleJob, /needs: build/);
  assert.match(bundleJob, /permissions:\n      contents: read/);
  assert.match(bundleJob, /pattern: release-\*/);
  assert.equal(bundleJob.includes('npm-payload'), false);
});

test('pack-npm job runs read-only on both workflow_dispatch and v* tags with strict POSIX verification', () => {
  const yaml = fs.readFileSync(RELEASE_YML_PATH, 'utf8');
  const packJob = extractJobSection(yaml, 'pack-npm');

  assert.match(packJob, /needs: build/);
  assert.match(packJob, /runs-on: ubuntu-latest/);
  assert.match(packJob, /permissions:\n      contents: read/);
  assert.equal(
    /^\s+if:\s*startsWith\(github\.ref,\s*'refs\/tags\/v'\)/m.test(packJob),
    false,
    'pack-npm must run on workflow_dispatch as well as v* tags'
  );
  assert.match(packJob, /stage-npm-packages\.mjs/);
  assert.match(packJob, /verify-npm-packages\.mjs/);
  assert.match(packJob, /--require-posix-modes/);
  assert.match(packJob, /--require-macos-codesign/);
  assert.match(packJob, /name: token-trace-npm-tarballs/);
});

test('publish job isolates contents: write to v* tags and enforces hard version parity', () => {
  const yaml = fs.readFileSync(RELEASE_YML_PATH, 'utf8');
  const publishJob = extractJobSection(yaml, 'publish');

  assert.match(publishJob, /needs: \[bundle, pack-npm\]/);
  assert.match(publishJob, /if: startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(publishJob, /permissions:\n      contents: write/);
  assert.equal(publishJob.includes('id-token:'), false);
  assert.match(publishJob, /verify-npm-packages\.mjs --manifests-only --expected-tag/);
});

test('publish-npm job enforces OIDC permissions, Node >= 22.14, npm >= 11.5.1, no registry-url/tokens, next vs latest, and platform-first ordering', () => {
  const yaml = fs.readFileSync(RELEASE_YML_PATH, 'utf8');
  const pubNpmJob = extractJobSection(yaml, 'publish-npm');

  assert.match(pubNpmJob, /needs: \[build, bundle, pack-npm\]/);
  assert.match(pubNpmJob, /if: startsWith\(github\.ref, 'refs\/tags\/v'\)/);
  assert.match(pubNpmJob, /runs-on: ubuntu-latest/);
  assert.match(pubNpmJob, /permissions:\n      contents: read\n      id-token: write/);
  assert.equal(pubNpmJob.includes('contents: write'), false);
  assert.equal(
    pubNpmJob.includes('registry-url:'),
    false,
    'setup-node must NOT configure registry-url (avoids .npmrc _authToken OIDC collision)'
  );
  assert.match(pubNpmJob, /node-version: "22\.14\.0"/);
  assert.match(pubNpmJob, /unset NPM_TOKEN NODE_AUTH_TOKEN/);
  assert.match(pubNpmJob, /npm@>=11\.5\.1/);
  assert.match(pubNpmJob, /dist_tag="next"/);
  assert.match(pubNpmJob, /dist_tag="latest"/);
  assert.match(pubNpmJob, /--provenance/);
  assert.match(pubNpmJob, /--access public/);
  assert.equal(
    pubNpmJob.includes('npm view'),
    false,
    'publish-npm must query registry directly via cache-busted curl rather than cached npm view'
  );
  assert.match(pubNpmJob, /encoded_pkg="\$\{pkg\/\\\/\/%2f\}"/);
  assert.match(pubNpmJob, /Cache-Control: no-cache, no-store, max-age=0/);
  assert.match(pubNpmJob, /Pragma: no-cache/);
  assert.match(pubNpmJob, /EPUBLISHCONFLICT/);
  assert.match(pubNpmJob, /cannot publish over the previously published versions/);
  assert.match(pubNpmJob, /max_attempts=36/);

  // Verify platform-first -> poll -> @token-trace/app-last ordering
  const platformLoopIdx = pubNpmJob.indexOf('# 1. Publish all 6 platform binary packages first');
  const pollIdx = pubNpmJob.indexOf('# 2. Poll registry availability until all 6 platform packages resolve');
  const appLastIdx = pubNpmJob.indexOf('# 3. Publish @token-trace/app strictly last');
  assert.ok(platformLoopIdx > 0 && pollIdx > platformLoopIdx && appLastIdx > pollIdx);
});
