#!/usr/bin/env node
// Holds the grammar to the compiler: every tracked `.sg` file of the repository that the
// compiler's own parser accepts must parse here without an `ERROR` or a `MISSING` node.
//
//   node check-corpus.js            the check; ends with 1 when a file fails
//   node check-corpus.js --verbose  also names the files the compiler refuses, and why
//
// Which files must parse is asked of the compiler, not written in a list: `sg fmt -` lays out
// what comes on its standard input, and to do that it lexes and parses that one file, without
// checking it. It ends with 0 when the file parses and with 1 when it does not. So a test of
// a type error (which parses) is held to the grammar, and a test of a syntax error is not.
//
// The compiler is `$SG`, or `interpreter/target/release/sg` of this repository, or
// `interpreter/target/debug/sg`. The check needs it built: `cargo build --release` in
// `interpreter/`.

'use strict';

const { execFileSync, spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const here = __dirname;
const repo = path.resolve(here, '..', '..');
const verbose = process.argv.includes('--verbose');

// One file may take this long in the compiler, and the whole corpus this long in tree-sitter.
const SG_TIMEOUT_MS = 20_000;
const PARSE_TIMEOUT_MS = 300_000;

function fail(message) {
  console.error(`check-corpus: ${message}`);
  process.exit(2);
}

function findCompiler() {
  const exe = process.platform === 'win32' ? 'sg.exe' : 'sg';
  const candidates = [
    process.env.SG,
    path.join(repo, 'interpreter', 'target', 'release', exe),
    path.join(repo, 'interpreter', 'target', 'debug', exe),
  ].filter(Boolean);
  const found = candidates.find(candidate => fs.existsSync(candidate));
  if (!found) {
    fail(`the compiler is not built; looked for ${candidates.join(', ')}.\n` +
      '  Build it with `cargo build --release` in interpreter/, or set SG to its path.');
  }
  return found;
}

function findTreeSitter() {
  const exe = process.platform === 'win32' ? 'tree-sitter.exe' : 'tree-sitter';
  const found = path.join(here, 'node_modules', 'tree-sitter-cli', exe);
  if (!fs.existsSync(found)) {
    fail('tree-sitter is not installed; run `npm ci` in editors/tree-sitter-sg.');
  }
  return found;
}

// Whether the compiler parses the file, and the first line of what it says when it does not.
function compilerParses(sg, file) {
  return new Promise(resolve => {
    const child = spawn(sg, ['fmt', '-'], { cwd: os.tmpdir(), stdio: ['pipe', 'ignore', 'pipe'] });
    let said = '';
    const timer = setTimeout(() => {
      child.kill('SIGKILL');
      fail(`the compiler took more than ${SG_TIMEOUT_MS / 1000} s on ${file}`);
    }, SG_TIMEOUT_MS);
    child.stderr.on('data', chunk => { said += chunk; });
    child.on('error', error => fail(`cannot run ${sg}: ${error.message}`));
    child.on('close', code => {
      clearTimeout(timer);
      if (code !== 0 && code !== 1) {
        fail(`the compiler ended with ${code} on ${file}: ${said.trim()}`);
      }
      resolve({ file, parses: code === 0, said: said.split('\n')[0] });
    });
    child.stdin.on('error', () => {});
    fs.createReadStream(path.join(repo, file)).pipe(child.stdin);
  });
}

// Runs `task` over `items`, a few at a time.
async function inParallel(items, task) {
  const results = new Array(items.length);
  let next = 0;
  const workers = Array.from({ length: Math.max(2, os.availableParallelism() - 1) }, async () => {
    while (next < items.length) {
      const at = next++;
      results[at] = await task(items[at]);
    }
  });
  await Promise.all(workers);
  return results;
}

async function main() {
  const sg = findCompiler();
  const treeSitter = findTreeSitter();

  const files = execFileSync('git', ['ls-files', '-z', '--', '*.sg'], { cwd: repo, encoding: 'utf8', maxBuffer: 64 << 20 })
    .split('\0')
    .filter(Boolean)
    // A file deleted in the working tree is still listed.
    .filter(file => fs.existsSync(path.join(repo, file)));
  if (files.length === 0) {
    fail('`git ls-files` names no .sg file');
  }

  const asked = await inParallel(files, file => compilerParses(sg, file));
  const mustParse = asked.filter(answer => answer.parses).map(answer => answer.file);
  const refused = asked.filter(answer => !answer.parses);

  // `tree-sitter parse --quiet` prints a line only for a file with an error, and names the
  // first `ERROR` or `MISSING` node in it. Run from this folder it builds the parser of this
  // folder once (`--grammar-path` would build it again for every file).
  const list = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'sg-corpus-')), 'paths.txt');
  fs.writeFileSync(list, mustParse.map(file => path.join(repo, file)).join('\n') + '\n');
  const parsed = spawnSync(treeSitter, ['parse', '--quiet', '--paths', list], {
    cwd: here,
    encoding: 'utf8',
    maxBuffer: 256 << 20,
    timeout: PARSE_TIMEOUT_MS,
  });
  fs.rmSync(path.dirname(list), { recursive: true, force: true });
  if (parsed.error) {
    fail(`cannot run tree-sitter: ${parsed.error.message}`);
  }
  const failures = parsed.stdout.split('\n').filter(line => /\((ERROR|MISSING)\b/.test(line));
  if (parsed.status !== 0 && failures.length === 0) {
    fail(`tree-sitter ended with ${parsed.status}:\n${parsed.stderr}${parsed.stdout}`);
  }

  if (verbose) {
    for (const answer of refused) {
      console.log(`not held to the grammar: ${answer.file}: ${answer.said}`);
    }
  }
  for (const line of failures) {
    console.log(line.replace(repo + path.sep, '').replace(/\s+/g, ' ').trim());
  }
  console.log(
    `${files.length} files, ${mustParse.length} the compiler parses, ` +
    `${mustParse.length - failures.length} parsed clean, ${failures.length} failed ` +
    `(${refused.length} the compiler refuses and the grammar is not held to)`,
  );
  process.exit(failures.length === 0 ? 0 : 1);
}

main();
