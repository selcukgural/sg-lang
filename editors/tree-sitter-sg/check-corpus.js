#!/usr/bin/env node
// Holds the grammar to the compiler: every tracked `.sg` file of the repository that the
// compiler's own parser accepts must parse here without an `ERROR` or a `MISSING` node, and
// every query of `queries/` must be one this grammar can run.
//
//   node check-corpus.js            the check; ends with 1 when a file or a query fails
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

const { execFileSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { here, repo, fail, findCompiler, findTreeSitter, treeSitter, splitByCompiler, parseFailures } = require('./check-lib.js');

const verbose = process.argv.includes('--verbose');

// The queries that this grammar cannot run: one that names a node the grammar no longer has.
function queryFailures(program, sample) {
  const folder = path.join(here, 'queries');
  const failures = [];
  for (const name of fs.readdirSync(folder).filter(entry => entry.endsWith('.scm')).sort()) {
    const run = treeSitter(program, ['query', '--quiet', path.join('queries', name), sample]);
    if (run.status !== 0) {
      const said = run.stderr.split('\n').filter(line => line.trim() && !/parser directories|init-config|configuration|language grammars/.test(line));
      failures.push(`queries/${name}: ${said.join(' ').replace(/\x1b\[[0-9;]*m/g, '').trim()}`);
    }
  }
  return failures;
}

async function main() {
  const sg = findCompiler();
  const program = findTreeSitter();

  const files = execFileSync('git', ['ls-files', '-z', '--', '*.sg'], { cwd: repo, encoding: 'utf8', maxBuffer: 64 << 20 })
    .split('\0')
    .filter(Boolean)
    .map(file => path.join(repo, file))
    // A file deleted in the working tree is still listed.
    .filter(file => fs.existsSync(file));
  if (files.length === 0) {
    fail('`git ls-files` names no .sg file');
  }

  const { mustParse, refused } = await splitByCompiler(sg, files);
  if (mustParse.length === 0) {
    fail(`the compiler parses none of the ${files.length} files: ${refused[0].said}`);
  }

  const failures = parseFailures(program, mustParse);
  const queries = queryFailures(program, mustParse[0]);

  if (verbose) {
    for (const answer of refused) {
      console.log(`not held to the grammar: ${path.relative(repo, answer.file)}: ${answer.said}`);
    }
  }
  for (const failure of failures) {
    console.log(`${path.relative(repo, failure.file)}: ${failure.node}`);
  }
  for (const line of queries) {
    console.log(line);
  }
  console.log(
    `${files.length} files, ${mustParse.length} the compiler parses, ` +
    `${mustParse.length - failures.length} parsed clean, ${failures.length} failed ` +
    `(${refused.length} the compiler refuses and the grammar is not held to); ` +
    `${queries.length === 0 ? 'the queries run' : `queries that fail: ${queries.length}`}`,
  );
  process.exit(failures.length === 0 && queries.length === 0 ? 0 : 1);
}

main();
