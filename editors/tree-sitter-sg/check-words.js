#!/usr/bin/env node
// Holds the grammar to the compiler for the words of SG that are also names.
//
// Many words of the language are words only where they stand: `var from = 1`, `long as = 2`,
// `int double(int x)`, a field named `with`, a loop named `select`. The files of the
// repository use few of them so, and a grammar reads a word as a keyword more easily than the
// compiler does. So this check writes every word in every place a name can stand, one small
// file for each, asks the compiler which of them parse (`sg fmt -`, as check-corpus.js does),
// and the grammar must parse those without an `ERROR` or a `MISSING` node.
//
//   node check-words.js            the check; ends with 1 when a file fails
//   node check-words.js --verbose  also says in how many places the compiler takes each word
//
// The words are read from the compiler and the reference, so that a new word is part of the
// check the day it is added: the words with a token of their own (`interpreter/src/lexer.rs`),
// the words read where they stand (`WORDS` in `interpreter/src/parser.rs`), the words with a
// page (`website/words/`), and those listed below, which have none of the three.

'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { repo, fail, findCompiler, findTreeSitter, splitByCompiler, parseFailures } = require('./check-lib.js');

const verbose = process.argv.includes('--verbose');

// Words of the grammar that the three sources do not name, words of other languages that the
// compiler answers in its own way, and a plain name, which every place must take.
const OTHER_WORDS = [
  'from', 'select', 'ended', 'cancelled', 'std', 'reversed', 'this', '_',
  'private', 'interface', 'and', 'using', 'self', 'let', 'fn', 'x',
];

// Every place a name can stand; `W` is the word.
const PLACES = {
  var: 'void main() {\n    var W = 1\n}\n',
  typed: 'void main() {\n    int W = 1\n}\n',
  typed_user: 'void main() {\n    Foo W = make()\n}\n',
  typed_generic: 'void main() {\n    List<int> W = make()\n}\n',
  typed_nullable: 'void main() {\n    Foo? W = null\n}\n',
  typed_array: 'void main() {\n    int[3] W = make()\n}\n',
  typed_scoped: 'void main() {\n    a.Foo W = make()\n}\n',
  typed_shared: 'void main() {\n    shared Foo W = make()\n}\n',
  const: 'const int W = 1\n',
  static: 'static int W = make()\n',
  use_value: 'void main() {\n    var y = W + 1\n}\n',
  use_first: 'void main() {\n    W.go()\n}\n',
  use_field: 'void main() {\n    var y = W.count\n}\n',
  use_index: 'void main() {\n    var y = W[0]\n}\n',
  use_arg: 'void main() {\n    f(W, 1)\n}\n',
  use_paren: 'void main() {\n    var y = (W)\n}\n',
  use_cond: 'void main() {\n    if W {\n    }\n}\n',
  use_cond2: 'void main() {\n    if a == W {\n    }\n}\n',
  use_while: 'void main() {\n    while W < 3 {\n    }\n}\n',
  use_for: 'void main() {\n    for x in W {\n    }\n}\n',
  use_match: 'void main() {\n    match W {\n        1 => f()\n    }\n}\n',
  use_interp: 'void main() {\n    print($"{W}")\n}\n',
  use_return: 'int f() {\n    return W\n}\n',
  use_arm: 'int f() {\n    return match x {\n        1 => W\n        _ => W + 1\n    }\n}\n',
  assign: 'void main() {\n    W = 1\n}\n',
  assign_add: 'void main() {\n    W += 1\n}\n',
  assign_field: 'void main() {\n    W.x = 1\n}\n',
  assign_index: 'void main() {\n    W[0] = 1\n}\n',
  call: 'void main() {\n    W(1)\n}\n',
  call_value: 'void main() {\n    var y = W(1)\n}\n',
  param: 'void f(int W) {\n}\n',
  param_read: 'void f(read string W, int other) {\n}\n',
  function: 'void W() {\n}\n',
  function_typed: 'Foo W(int a) {\n}\n',
  method: 'struct A {\n    int W(read this) {\n        return 1\n    }\n}\n',
  field: 'struct A {\n    int W\n}\n',
  field_public: 'struct A {\n    public readonly Foo W = 1\n    int other\n}\n',
  field_init: 'void main() {\n    var a = A { W = 1 }\n}\n',
  with_field: 'void main() {\n    var a = b with { W = 1 }\n}\n',
  variant_field: 'union E {\n    V(int W)\n}\n',
  property: 'void main() {\n    var y = a.W\n}\n',
  property_call: 'void main() {\n    a.W(1)\n}\n',
  property_assign: 'void main() {\n    a.W = 1\n}\n',
  for_var: 'void main() {\n    for W in xs {\n    }\n}\n',
  as_name: 'void main() {\n    read folder as W {\n    }\n}\n',
  as_value: 'void main() {\n    read W as f {\n    }\n}\n',
  lock_name: 'void main() {\n    lock total as W {\n    }\n}\n',
  lock_value: 'void main() {\n    lock W as c {\n    }\n}\n',
  bind: 'void main() {\n    match x {\n        var W => f()\n    }\n}\n',
  bind_inside: 'void main() {\n    match x {\n        Some(W) => f(W)\n    }\n}\n',
  is_inside: 'void main() {\n    if x is Some(W) {\n    }\n}\n',
  select_name: 'async void main() {\n    select {\n        ch.receive() as W => f()\n    }\n}\n',
  select_first: 'async void main() {\n    select {\n        W.receive() as x => f()\n    }\n}\n',
  label: 'void main() {\n    W: for i in 0..3 {\n        break W\n    }\n}\n',
  module: 'use W\n\nvoid main() {\n}\n',
  module_path: 'use a.W\n\nvoid main() {\n}\n',
  scoped: 'void main() {\n    var y = W.Kind.A\n}\n',
  from_item: 'read string f(read string W) from W {\n    return W\n}\n',
  source: 'struct T<from W> {\n    read string text\n}\n',
  extern_function: 'extern {\n    int W(int a)\n}\n',
  extern_variable: 'extern {\n    int W\n}\n',
  with_base: 'void main() {\n    var y = W with { x = 1 }\n}\n',
  unary: 'void main() {\n    var y = -W\n    var z = !W\n}\n',
  ternary: 'void main() {\n    var y = W ? 1 : 2\n    var z = a ? W : W\n}\n',
  coalesce: 'void main() {\n    var y = W ?? 1\n}\n',
  default: 'void f(int a = W) {\n}\n',
  array_length: 'void main() {\n    var y = byte[W](0)\n}\n',
  cast_value: 'void main() {\n    var y = (int)W\n}\n',
  borrow: 'void main() {\n    f(read W, ref W)\n}\n',
  statement: 'void main() {\n    W\n}\n',
};

// The words of a source, read with `pattern`; a source that names none has changed its form,
// and the check says so instead of going on with fewer words.
function wordsOf(file, pattern, pick) {
  const text = fs.readFileSync(path.join(repo, file), 'utf8');
  const found = pick(text, pattern);
  if (found.length === 0) {
    fail(`no word could be read from ${file}; its form has changed, and check-words.js reads it`);
  }
  return found;
}

function words() {
  const all = (text, pattern) => [...text.matchAll(pattern)].map(match => match[1]);
  const tokens = wordsOf('interpreter/src/lexer.rs', /^\s*"([a-z_]+)" => Tok::/gm, all);
  const placed = wordsOf('interpreter/src/parser.rs', /const WORDS: &\[&str\] = &\[([^\]]*)\]/, (text, pattern) =>
    [...(pattern.exec(text) || ['', ''])[1].matchAll(/"([a-z_]+)"/g)].map(match => match[1]));
  const pages = fs.readdirSync(path.join(repo, 'website', 'words'))
    .map(name => /^([a-z_]+)\.md$/.exec(name))
    .filter(Boolean)
    .map(match => match[1]);
  if (pages.length === 0) {
    fail('website/words holds no page of a word');
  }
  return [...new Set([...tokens, ...placed, ...pages, ...OTHER_WORDS])].sort();
}

async function main() {
  const sg = findCompiler();
  const program = findTreeSitter();
  const list = words();
  const places = Object.keys(PLACES);

  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'sg-words-'));
  const cases = new Map();
  for (const word of list) {
    for (const place of places) {
      const file = path.join(folder, `${word === '_' ? 'underscore' : word}-${place}.sg`);
      fs.writeFileSync(file, PLACES[place].replaceAll('W', word));
      cases.set(file, { word, place });
    }
  }

  let failures;
  let mustParse;
  try {
    ({ mustParse } = await splitByCompiler(sg, [...cases.keys()]));
    // The plain name is taken in nearly every place; fewer says the compiler was not asked.
    if (mustParse.length < places.length) {
      fail(`the compiler parses only ${mustParse.length} of the ${cases.size} files`);
    }
    failures = parseFailures(program, mustParse);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }

  if (verbose) {
    for (const word of list) {
      const taken = mustParse.filter(file => cases.get(file).word === word).length;
      console.log(`the compiler takes \`${word}\` in ${taken} of ${places.length} places`);
    }
  }
  for (const failure of failures) {
    const { word, place } = cases.get(failure.file);
    console.log(`\`${word}\` as ${place}: ${failure.node}\n${PLACES[place].replaceAll('W', word).replace(/^/gm, '    ')}`);
  }
  console.log(
    `${list.length} words in ${places.length} places: ${cases.size} files, ${mustParse.length} the compiler parses, ` +
    `${mustParse.length - failures.length} parsed clean, ${failures.length} failed`,
  );
  process.exit(failures.length === 0 ? 0 : 1);
}

main();
