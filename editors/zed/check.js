#!/usr/bin/env node
// Holds the Zed extension to the rest of the repository, without Zed.
//
//   node check.js            the check; ends with 1 when something is out of step
//   node check.js --write    first copies the queries and the licences from where they are kept
//   node check.js --release  for the commit that is published: the grammar at `rev` must be
//                            the grammar of the tree, with no allowance
//
// What it holds:
//
// 1. The copies. Zed reads the queries of a language from the extension (`languages/sg/`),
//    and the licence of an extension from its own folder. Both are kept elsewhere in the
//    repository (`editors/tree-sitter-sg/queries`, the root), so the files here are copies,
//    and a copy must be its source byte for byte. A change is made in the source.
// 2. The manifest: `extension.toml`, the `config.toml` of each language and `Cargo.toml` are
//    TOML that parses, name each other rightly, and carry one version.
// 3. The queries: each compiles against the grammar of the tree, and uses only the capture
//    names Zed reads in a file of its kind.
// 4. `rev`: Zed builds the grammar from this repository at the commit `extension.toml` names,
//    not from the tree. So the grammar that commit holds must be the grammar of the tree. A
//    change that moves the grammar cannot name its own commit, so that one change is let
//    through with a note; the change after it must set `rev`, and fails here until it does.
//
// It needs Node, `python3` 3.11 or later (for its TOML reader), git, and the tree-sitter CLI
// of `editors/tree-sitter-sg` (`npm ci --ignore-scripts && node verify-cli.js --install`
// there).

'use strict';

const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { repo, fail, findTreeSitter, treeSitter } = require('../tree-sitter-sg/check-lib.js');

const here = __dirname;
const write = process.argv.includes('--write');
const release = process.argv.includes('--release');
const GRAMMAR = 'editors/tree-sitter-sg';

// The queries Zed reads, and the capture names it reads in each. In `highlights.scm` a name
// may go on after a dot (`function.method`): a theme that has no colour for the whole name
// takes the one of its start.
const HIGHLIGHTS = [
  'attribute', 'boolean', 'comment', 'comment.doc', 'constant', 'constant.builtin', 'constructor', 'embedded', 'emphasis',
  'emphasis.strong', 'enum', 'function', 'hint', 'keyword', 'label', 'link_text', 'link_uri', 'number', 'operator', 'predictive',
  'preproc', 'primary', 'property', 'punctuation', 'punctuation.bracket', 'punctuation.delimiter', 'punctuation.list_marker',
  'punctuation.special', 'string', 'string.escape', 'string.regex', 'string.special', 'string.special.symbol', 'tag',
  'tag.doctype', 'text.literal', 'title', 'type', 'type.builtin', 'variable', 'variable.special', 'variable.parameter', 'variant',
];
const QUERIES = {
  'highlights.scm': name => HIGHLIGHTS.some(known => name === known || name.startsWith(`${known}.`)),
  'brackets.scm': name => ['open', 'close'].includes(name),
  'indents.scm': name => ['indent', 'start', 'end', 'outdent'].includes(name) || name.startsWith('start.'),
  'outline.scm': name => ['name', 'item', 'context', 'context.extra', 'annotation', 'open', 'close'].includes(name),
  'overrides.scm': name => /^[a-z_]+(\.inclusive)?$/.test(name),
  'textobjects.scm': name => ['function.around', 'function.inside', 'class.around', 'class.inside', 'comment.around', 'comment.inside'].includes(name),
};

// Each copy and where it is kept.
const COPIES = [
  ...Object.keys(QUERIES).map(name => [`languages/sg/${name}`, `${GRAMMAR}/queries/${name}`]),
  ['LICENSE-APACHE', 'LICENSE-APACHE'],
  ['LICENSE-MIT', 'LICENSE-MIT'],
];

const wrong = [];
const notes = [];

function git(args) {
  return spawnSync('git', args, { cwd: repo, encoding: 'utf8', maxBuffer: 64 << 20, timeout: 120_000 });
}

// A file of TOML, read by Python's own reader: Node has none, and one written here would
// say less than "this parses".
function toml(file) {
  const run = spawnSync('python3', ['-c', 'import json, sys, tomllib\nprint(json.dumps(tomllib.load(open(sys.argv[1], "rb"))))', path.join(here, file)], { encoding: 'utf8', timeout: 30_000 });
  if (run.error || (run.status !== 0 && /No module named 'tomllib'|not found/.test(run.stderr))) {
    fail('python3 3.11 or later is needed, to read TOML');
  }
  if (run.status !== 0) {
    wrong.push(`${file} is not TOML that parses: ${run.stderr.trim().split('\n').pop()}`);
    return null;
  }
  return JSON.parse(run.stdout);
}

function checkCopies() {
  for (const [copy, source] of COPIES) {
    const from = path.join(repo, source);
    const to = path.join(here, copy);
    if (write) {
      fs.copyFileSync(from, to);
    }
    if (!fs.existsSync(to)) {
      wrong.push(`${copy} is missing: it is a copy of ${source}; \`node check.js --write\` makes it`);
    } else if (!fs.readFileSync(from).equals(fs.readFileSync(to))) {
      wrong.push(`${copy} is not ${source}: change the source, then \`node check.js --write\``);
    }
  }
  // A query here that has no source is one Zed would read and nothing keeps.
  for (const name of fs.readdirSync(path.join(here, 'languages', 'sg')).filter(entry => entry.endsWith('.scm'))) {
    if (!(name in QUERIES)) {
      wrong.push(`languages/sg/${name} is not one of the queries this check knows: keep it in ${GRAMMAR}/queries and add it to check.js`);
    }
  }
}

function checkManifest() {
  const manifest = toml('extension.toml');
  const cargo = toml('Cargo.toml');
  if (!manifest || !cargo) {
    return null;
  }
  for (const key of ['id', 'name', 'description', 'version', 'schema_version', 'authors', 'repository']) {
    if (manifest[key] === undefined || manifest[key] === '' || (Array.isArray(manifest[key]) && manifest[key].length === 0)) {
      wrong.push(`extension.toml has no \`${key}\``);
    }
  }
  // The rules of Zed's registry for an id.
  if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(manifest.id || '') || /zed|extension/.test(manifest.id || '')) {
    wrong.push(`the id \`${manifest.id}\` is not in kebab-case, or holds the word \`zed\` or \`extension\``);
  }
  if (!/^\d+\.\d+\.\d+$/.test(manifest.version || '')) {
    wrong.push(`the version \`${manifest.version}\` is not three numbers`);
  }
  if (cargo.package.version !== manifest.version) {
    wrong.push(`Cargo.toml is version ${cargo.package.version} and extension.toml ${manifest.version}`);
  }
  if (!fs.existsSync(path.join(here, 'Cargo.lock'))) {
    wrong.push('Cargo.lock is missing: the versions of what the crate is built from are pinned in it');
  }

  const grammars = manifest.grammars || {};
  const languages = new Map();
  for (const folder of fs.readdirSync(path.join(here, 'languages'))) {
    const config = toml(`languages/${folder}/config.toml`);
    if (!config) {
      continue;
    }
    languages.set(config.name, folder);
    if (config.grammar !== undefined && !(config.grammar in grammars)) {
      wrong.push(`languages/${folder}/config.toml names the grammar \`${config.grammar}\`, which extension.toml does not have`);
    }
    if (!Array.isArray(config.path_suffixes) || config.path_suffixes.length === 0) {
      wrong.push(`languages/${folder}/config.toml names no file it is the language of`);
    }
  }
  for (const [id, server] of Object.entries(manifest.language_servers || {})) {
    for (const language of server.languages || []) {
      if (!languages.has(language)) {
        wrong.push(`the language server \`${id}\` is for \`${language}\`, and no folder of languages/ has that name`);
      }
      if (!(server.language_ids || {})[language]) {
        wrong.push(`the language server \`${id}\` has no language id for \`${language}\``);
      }
    }
  }

  const grammar = grammars.sg;
  if (!grammar || grammar.repository !== manifest.repository || grammar.path !== GRAMMAR || !/^[0-9a-f]{40}$/.test(grammar.rev || '')) {
    wrong.push(`[grammars.sg] of extension.toml is to name this repository, the path ${GRAMMAR} and a commit by its 40 hex digits`);
    return null;
  }
  return grammar;
}

// The capture names of a query, without those of its comments and its texts, and without
// the ones that start with `_`, which are the query's own.
function captures(text) {
  const code = text.replace(/"(?:[^"\\]|\\.)*"/g, '""').replace(/;.*$/gm, '');
  return [...new Set([...code.matchAll(/@([A-Za-z_][\w.-]*)/g)].map(match => match[1]))].filter(name => !name.startsWith('_'));
}

function checkQueries() {
  const program = findTreeSitter();
  const sample = path.join(repo, GRAMMAR, 'test', 'highlight', 'highlights.sg');
  for (const [name, known] of Object.entries(QUERIES)) {
    const file = path.join(here, 'languages', 'sg', name);
    if (!fs.existsSync(file)) {
      continue;
    }
    for (const capture of captures(fs.readFileSync(file, 'utf8'))) {
      if (!known(capture)) {
        wrong.push(`languages/sg/${name} captures \`@${capture}\`, which Zed does not read in ${name}`);
      }
    }
    const run = treeSitter(program, ['query', '--quiet', file, sample]);
    if (run.status !== 0) {
      const said = run.stderr.split('\n').filter(line => line.trim() && !/parser directories|init-config|configuration|language grammars/.test(line));
      wrong.push(`languages/sg/${name} does not compile against the grammar: ${said.join(' ').replace(/\x1b\[[0-9;]*m/g, '').trim()}`);
    }
  }
}

// What Zed compiles: the files of `src/` in the grammar's folder, by the name git has for
// what each holds. `at` is a commit, or null for the files as they stand in the tree.
function grammarSources(at) {
  const sources = new Map();
  if (at) {
    const listed = git(['ls-tree', '-r', at, '--', `${GRAMMAR}/src`]);
    if (listed.status !== 0) {
      return null;
    }
    for (const line of listed.stdout.split('\n').filter(Boolean)) {
      const [meta, file] = line.split('\t');
      sources.set(file, meta.split(' ')[2]);
    }
    return sources;
  }
  const tracked = git(['ls-files', '-z', '--', `${GRAMMAR}/src`]).stdout.split('\0').filter(Boolean).filter(file => fs.existsSync(path.join(repo, file)));
  const hashed = git(['hash-object', '--', ...tracked]).stdout.split('\n').filter(Boolean);
  tracked.forEach((file, at) => sources.set(file, hashed[at]));
  return sources;
}

function same(left, right) {
  return left.size === right.size && [...left].every(([file, hash]) => right.get(file) === hash);
}

function has(commit) {
  return git(['cat-file', '-e', `${commit}^{commit}`]).status === 0;
}

function checkRev(grammar) {
  const rev = grammar.rev;
  // A clone that holds one commit, as CI makes it, is given the one `rev` names.
  if (!has(rev) && git(['fetch', '--quiet', '--depth', '1', grammar.repository, rev]).status !== 0) {
    wrong.push(`the commit ${rev} that extension.toml names could not be fetched from ${grammar.repository}: Zed could not fetch it either`);
    return;
  }
  const atRev = grammarSources(rev);
  if (!atRev || atRev.size === 0) {
    wrong.push(`the commit ${rev} holds no ${GRAMMAR}/src: Zed would find no grammar there`);
    return;
  }
  const inTree = grammarSources(null);
  if (same(atRev, inTree)) {
    return;
  }
  const moved = [...new Set([...atRev.keys(), ...inTree.keys()])].filter(file => atRev.get(file) !== inTree.get(file)).map(file => path.basename(file));
  const behind = `the grammar of the tree is not the one at \`rev\` (${rev.slice(0, 8)}): ${moved.join(', ')} differ`;
  if (release) {
    wrong.push(`${behind}. A commit that is published names the commit of main that holds its grammar`);
    return;
  }
  // Where this change starts from: the commit a branch left main at, or the commit before
  // this one on main itself (fetched, where the clone holds only the last one).
  let base = null;
  const head = git(['rev-parse', 'HEAD']).stdout.trim();
  for (const main of ['main', 'origin/main']) {
    const found = git(['merge-base', 'HEAD', main]);
    if (found.status === 0) {
      // On main itself, where the two meet at this commit, the change is the last commit.
      base = found.stdout.trim() === head ? null : found.stdout.trim();
      break;
    }
  }
  if (!base) {
    if (!has('HEAD~1')) {
      git(['fetch', '--quiet', '--deepen', '1']);
    }
    base = has('HEAD~1') ? git(['rev-parse', 'HEAD~1']).stdout.trim() : null;
  }
  const atBase = base && grammarSources(base);
  if (atBase && !same(atBase, inTree)) {
    notes.push(`${behind}. This change moves the grammar, and cannot name its own commit: once it is on main, the next change sets \`rev\` in extension.toml to its commit there`);
    return;
  }
  const last = git(['log', '-1', '--format=%H', '--', `${GRAMMAR}/src`]).stdout.trim();
  wrong.push(`${behind}, and this change does not move the grammar: set \`rev\` in extension.toml to the commit of main that last changed ${GRAMMAR}/src${last ? ` (${last})` : ''}`);
}

checkCopies();
const grammar = checkManifest();
checkQueries();
if (grammar) {
  checkRev(grammar);
}

for (const line of notes) {
  console.log(`note: ${line}`);
}
for (const line of wrong) {
  console.log(line);
}
console.log(wrong.length === 0
  ? `the Zed extension is in step: ${COPIES.length} copies, the manifest, ${Object.keys(QUERIES).length} queries, and the grammar at rev`
  : `the Zed extension is out of step in ${wrong.length} ${wrong.length === 1 ? 'place' : 'places'}`);
process.exit(wrong.length === 0 ? 0 : 1);
