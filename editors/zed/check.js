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
//    names Zed reads in a file of its kind. `runnables.scm`, Zed's alone, puts its run buttons
//    where they belong in a sample, and the tasks of `tasks.json` are of its tags.
// 4. `rev`: Zed builds the grammar from this repository at the commit `extension.toml` names,
//    not from the tree. So the grammar that commit holds must be the grammar of the tree when
//    the extension is published: `--release` refuses a `rev` that is behind. Without it a
//    `rev` that is behind is a note, with the commit to set: a change that moves the grammar
//    cannot name its own commit, and the change after it is not held up.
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
  // `@run`, and the name of a test, which a task reads as `$ZED_CUSTOM_sg_test`.
  'runnables.scm': name => ['run', 'sg_test'].includes(name),
};
// The queries of Zed alone, which the grammar has no copy of.
const ZED_ONLY = ['runnables.scm'];

// Each copy and where it is kept.
const COPIES = [
  ...Object.keys(QUERIES).filter(name => !ZED_ONLY.includes(name)).map(name => [`languages/sg/${name}`, `${GRAMMAR}/queries/${name}`]),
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
  // Between two releases the tree may run ahead of `rev`: a change that moves the grammar cannot
  // name its own commit, and main must not turn red for the change that follows it. It is said,
  // with the commit to set, and `--release` is what refuses it.
  const last = git(['log', '-1', '--format=%H', '--', `${GRAMMAR}/src`]).stdout.trim();
  notes.push(`${behind}. Before the extension is published, set \`rev\` in extension.toml to the commit of main that last changed ${GRAMMAR}/src${last ? ` (${last})` : ''}; \`node check.js --release\` refuses it until then`);
}

// The run buttons (choices 2557, 2563, 2574 and 2805): in a sample, beside `main` at the top, the
// name of a test written as plain text with no `'`, and the name of an example, and nowhere else; and the tasks of
// `tasks.json`, each of a tag the buttons have, give every tag the file and the folder to run,
// each value Zed fills in written in single quotes.
function checkRunnables() {
  const sample = [
    'struct Shelf {',
    '    void main(read this) {',
    '    }',
    '}',
    '',
    'void main() {',
    '}',
    '',
    'test "a plain name" {',
    '}',
    '',
    'test "a \\"quoted\\" name" {',
    '}',
    '',
    'test "it\'s a name" {',
    '}',
    '',
    'test Shelf.main {',
    '}',
    '',
  ].join('\n');
  const work = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'sg-runnables-'));
  const file = path.join(work, 'sample.sg');
  fs.writeFileSync(file, sample);
  const run = treeSitter(findTreeSitter(), ['query', path.join(here, 'languages', 'sg', 'runnables.scm'), file]);
  fs.rmSync(work, { recursive: true, force: true });
  const found = [...run.stdout.matchAll(/capture: \d+ - (\w+), start: \((\d+), \d+\), end: \(\d+, \d+\), text: `([^`]*)`/g)]
    .filter(match => !match[1].startsWith('_')).map(match => `${match[2]} ${match[1]} ${match[3]}`);
  const expected = ['5 run main', '8 run a plain name', '8 sg_test a plain name', '17 run Shelf.main', '17 sg_test Shelf.main'];
  if (run.status !== 0 || found.join('|') !== expected.join('|')) {
    wrong.push(`languages/sg/runnables.scm finds ${JSON.stringify(found)} in its sample, where ${JSON.stringify(expected)} are`);
  }
  const query = fs.readFileSync(path.join(here, 'languages', 'sg', 'runnables.scm'), 'utf8');
  const tags = [...query.matchAll(/#set! tag ([\w-]+)/g)].map(match => match[1]);
  let tasks;
  try {
    tasks = JSON.parse(fs.readFileSync(path.join(here, 'languages', 'sg', 'tasks.json'), 'utf8').replace(/^\s*\/\/.*$/gm, ''));
  } catch (error) {
    wrong.push(`languages/sg/tasks.json is not JSON with \`//\` lines: ${error.message}`);
    return;
  }
  for (const task of tasks) {
    const own = (task.tags ?? []).filter(tag => !tags.includes(tag));
    if (task.command !== 'sg' || !Array.isArray(task.args) || own.length > 0 || (task.tags ?? []).length === 0) {
      wrong.push(`languages/sg/tasks.json: the task \`${task.label}\` is to run \`sg\` with its args, for tags runnables.scm sets`);
      continue;
    }
    // Zed puts the args on a line of the shell as they are (choice 2574): a value it fills in is
    // one word only inside single quotes.
    const bare = task.args.filter(arg => arg.includes('$ZED_') && !/^'\$ZED_\w+'$/.test(arg));
    if (bare.length > 0) {
      wrong.push(`languages/sg/tasks.json: the task \`${task.label}\` is to write ${bare.map(arg => `\`${arg}\``).join(', ')} in single quotes, as one variable each`);
    }
  }
  for (const tag of tags) {
    const of = tasks.filter(task => (task.tags ?? []).includes(tag));
    if (!of.some(task => task.args.includes("'$ZED_FILE'")) || !of.some(task => task.args.includes("'$ZED_DIRNAME'"))) {
      wrong.push(`languages/sg/tasks.json: the button of \`${tag}\` is to offer the file and the folder`);
    }
  }
}

checkCopies();
const grammar = checkManifest();
checkQueries();
checkRunnables();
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
  ? `the Zed extension is in step: ${COPIES.length} copies, the manifest, ${Object.keys(QUERIES).length} queries${notes.length === 0 ? ', and the grammar at rev' : '; see the note on rev'}`
  : `the Zed extension is out of step in ${wrong.length} ${wrong.length === 1 ? 'place' : 'places'}`);
process.exit(wrong.length === 0 ? 0 : 1);
