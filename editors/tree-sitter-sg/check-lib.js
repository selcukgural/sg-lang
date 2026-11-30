// What check-corpus.js and check-words.js share: finding the compiler and tree-sitter, asking
// the compiler whether a file parses, and parsing files with the grammar.

'use strict';

const { spawn, spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const here = __dirname;
const repo = path.resolve(here, '..', '..');

// One file may take this long in the compiler, and all the files this long in tree-sitter (it
// takes a fraction of a second; the first run also builds the parser with the C compiler).
const SG_TIMEOUT_MS = 20_000;
const TREE_SITTER_TIMEOUT_MS = 300_000;

// Something is wrong with the check itself, not with the grammar.
function fail(message) {
  console.error(`${path.basename(process.argv[1])}: ${message}`);
  process.exit(2);
}

// The compiler: `$SG`, or the one built in this repository.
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

// Runs tree-sitter from this folder, where it finds the grammar and builds its parser once
// (`--grammar-path` would build it again for every file).
function treeSitter(program, args) {
  const run = spawnSync(program, args, { cwd: here, encoding: 'utf8', maxBuffer: 256 << 20, timeout: TREE_SITTER_TIMEOUT_MS });
  if (run.error) {
    fail(`cannot run tree-sitter ${args[0]}: ${run.error.message}`);
  }
  return run;
}

// Whether the compiler parses the file at `file`, and the first line of what it says when it
// does not. `sg fmt -` lays out what comes on its standard input, and to do that it lexes and
// parses that one file, without checking it: it ends with 0 when the file parses and with 1
// when it does not.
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
    fs.createReadStream(file).pipe(child.stdin);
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

// Asks the compiler of each of `files`: those it parses, and what it said of the others.
async function splitByCompiler(sg, files) {
  const asked = await inParallel(files, file => compilerParses(sg, file));
  return {
    mustParse: asked.filter(answer => answer.parses).map(answer => answer.file),
    refused: asked.filter(answer => !answer.parses),
  };
}

// The files of `mustParse` that the grammar does not parse clean, each with the first node
// that is wrong: `{ file, node }`.
function parseFailures(program, mustParse) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'sg-grammar-'));
  const list = path.join(folder, 'paths.txt');
  fs.writeFileSync(list, mustParse.join('\n') + '\n');
  // `--quiet` prints a line only for a file with an error, naming its first `ERROR` or
  // `MISSING` node; the summary after those lines says how each file went.
  const run = treeSitter(program, ['parse', '--quiet', '--json-summary', '--paths', list]);
  fs.rmSync(folder, { recursive: true, force: true });

  const start = run.stdout.startsWith('{') ? 0 : run.stdout.indexOf('\n{') + 1;
  let summary;
  try {
    summary = JSON.parse(run.stdout.slice(start));
  } catch {
    fail(`tree-sitter parse gave no summary (it ended with ${run.status}):\n${run.stderr}${run.stdout.slice(0, 2000)}`);
  }
  // A check that parsed nothing would pass: every file asked for must be in the summary.
  if (summary.parse_summaries.length !== mustParse.length) {
    fail(`tree-sitter parsed ${summary.parse_summaries.length} files of the ${mustParse.length} it was given`);
  }
  const nodes = new Map();
  for (const line of run.stdout.slice(0, start).split('\n')) {
    const found = /^(.*?)\s+Parse:.*?(\((?:ERROR|MISSING)\b.*\))\s*$/.exec(line);
    if (found) {
      nodes.set(found[1], found[2]);
    }
  }
  return summary.parse_summaries
    .filter(parse => !parse.successful)
    .map(parse => ({ file: parse.file, node: nodes.get(parse.file) || 'an ERROR or MISSING node' }));
}

module.exports = { here, repo, fail, findCompiler, findTreeSitter, treeSitter, splitByCompiler, parseFailures };
