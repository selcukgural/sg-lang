#!/usr/bin/env node
// Checks that the `tree-sitter` program `npm ci` left in node_modules is the one this
// repository pinned.
//
// package-lock.json pins the npm package `tree-sitter-cli` by its hash, but the package is
// only a small script: when it is installed it downloads the program itself from the
// release of tree-sitter on GitHub, by its version, and checks nothing. So the hash of the
// program is kept here, in cli-checksums.json, and compared before the program is trusted
// with anything.
//
//   node verify-cli.js           ends with 1 when the program is not the pinned one
//   node verify-cli.js --update  after the version changed in package.json: downloads the
//                                release for each system, checks each file against the
//                                digest GitHub lists for it, and writes cli-checksums.json

'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const https = require('node:https');
const path = require('node:path');
const zlib = require('node:zlib');

const here = __dirname;
const checksumsPath = path.join(here, 'cli-checksums.json');
const REQUEST_TIMEOUT_MS = 120_000;

function fail(message) {
  console.error(`verify-cli: ${message}`);
  process.exit(1);
}

function sha256(bytes) {
  return crypto.createHash('sha256').update(bytes).digest('hex');
}

// The name tree-sitter gives the release for this system, as its own install script does.
function systemName() {
  const system = { darwin: 'macos', linux: 'linux', win32: 'windows' }[process.platform];
  const machine = { arm64: 'arm64', x64: 'x64' }[process.arch];
  if (!system || !machine) {
    fail(`no checksum is kept for ${process.platform} ${process.arch}`);
  }
  return `${system}-${machine}`;
}

function installedVersion() {
  const lock = JSON.parse(fs.readFileSync(path.join(here, 'package-lock.json'), 'utf8'));
  return lock.packages['node_modules/tree-sitter-cli'].version;
}

function verify() {
  const checksums = JSON.parse(fs.readFileSync(checksumsPath, 'utf8'));
  const version = installedVersion();
  if (checksums.version !== version) {
    fail(`package-lock.json pins tree-sitter-cli ${version}, and cli-checksums.json is for ${checksums.version}.\n` +
      '  Run `node verify-cli.js --update` and commit cli-checksums.json with the new version.');
  }
  const name = systemName();
  const program = path.join(here, 'node_modules', 'tree-sitter-cli', process.platform === 'win32' ? 'tree-sitter.exe' : 'tree-sitter');
  if (!fs.existsSync(program)) {
    fail(`${program} is not there; run \`npm ci\` first.`);
  }
  const found = sha256(fs.readFileSync(program));
  if (found !== checksums.sha256[name]) {
    fail(`the tree-sitter program for ${name} is not the pinned one.\n` +
      `  expected ${checksums.sha256[name]}\n  found    ${found}\n` +
      '  Do not run it. Remove node_modules and install again; if the hash is still another, the release was changed.');
  }
  console.log(`tree-sitter ${version} for ${name} is the pinned program`);
}

// The bytes at `url`, following the redirects GitHub answers a download with, to its own hosts.
function download(url, redirects = 0) {
  return new Promise((resolve, reject) => {
    const host = new URL(url).hostname;
    if (!/^(api\.github\.com|github\.com|[a-z0-9-]+\.githubusercontent\.com)$/.test(host)) {
      reject(new Error(`a download was sent to ${host}`));
      return;
    }
    const request = https.get(url, { headers: { 'User-Agent': 'tree-sitter-cli-checksums', Accept: 'application/octet-stream, application/json' }, timeout: REQUEST_TIMEOUT_MS }, response => {
      if ([301, 302, 303, 307, 308].includes(response.statusCode) && response.headers.location && redirects < 5) {
        response.resume();
        resolve(download(new URL(response.headers.location, url).href, redirects + 1));
        return;
      }
      if (response.statusCode !== 200) {
        response.resume();
        reject(new Error(`${url} answered ${response.statusCode}`));
        return;
      }
      const chunks = [];
      response.on('data', chunk => chunks.push(chunk));
      response.on('end', () => resolve(Buffer.concat(chunks)));
    });
    request.on('timeout', () => request.destroy(new Error(`${url} did not answer in ${REQUEST_TIMEOUT_MS / 1000} s`)));
    request.on('error', reject);
  });
}

async function update() {
  const version = installedVersion();
  const release = JSON.parse((await download(`https://api.github.com/repos/tree-sitter/tree-sitter/releases/tags/v${version}`)).toString('utf8'));
  const names = Object.keys(JSON.parse(fs.readFileSync(checksumsPath, 'utf8')).sha256);
  const hashes = {};
  for (const name of names) {
    const asset = release.assets.find(candidate => candidate.name === `tree-sitter-${name}.gz`);
    if (!asset || !asset.digest) {
      fail(`the release v${version} lists no digest for tree-sitter-${name}.gz`);
    }
    const packed = await download(asset.browser_download_url);
    if (`sha256:${sha256(packed)}` !== asset.digest) {
      fail(`tree-sitter-${name}.gz is not the file the release lists: ${asset.digest}`);
    }
    hashes[name] = sha256(zlib.gunzipSync(packed));
    console.log(`${name} ${hashes[name]}`);
  }
  fs.writeFileSync(checksumsPath, JSON.stringify({ version, sha256: hashes }, null, 2) + '\n');
  console.log(`cli-checksums.json is written for ${version}`);
}

if (process.argv.includes('--update')) {
  update().catch(error => fail(error.message));
} else {
  verify();
}
