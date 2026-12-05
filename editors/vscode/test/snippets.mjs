// Every snippet of `../snippets/sg.json` is SG that `sg` takes: each one is written out as VS Code
// writes it, with its placeholders at their defaults, into a small program around it, and then
//   sg fmt --check   finds nothing to lay out and no name against the naming rule,
//   sg test          checks the program (and runs the test, for the snippet of one),
//   sg file.sg       runs it, where the snippet is a whole program.
// A tab stop without a default is where the writer types; what is typed there in this test is
// in `typed` of the snippet's case below. A snippet without a case fails, so a new one is tried too.
// `SG` names the sg program (`sg` on the PATH by default). Plain Node, nothing to install:
//   node test/snippets.mjs          SG=../../interpreter/target/release/sg node test/snippets.mjs
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const sg = process.env.SG || 'sg';
const snippets = JSON.parse(readFileSync(join(here, '..', 'snippets', 'sg.json'), 'utf8'));

// What stands around each snippet: `head` up to where it is written (the last line of `head` is
// the start of the snippet's first line, so its spaces are the depth the snippet is written at),
// `tail` after it, `typed` at its tab stops that have no default, `files` beside the program, and
// `prints` what the program writes when the snippet is a whole program, which is then run.
const inMain = (before, tail = '') => ({ head: `void main() {\n${before.map((line) => `    ${line}\n`).join('')}    `, tail: `\n${tail}}\n` });
const inStruct = { head: 'struct Name : IFormattable, IComparable {\n    int value\n\n    ', tail: '\n}\n' };
const cases = {
  'Main program': { typed: { 0: 'print("Hello, world")' }, prints: 'Hello, world\n' },
  'Main program with its words': { typed: { 0: 'print(args.length())' }, prints: '0\n' },
  'Main program that can fail': { typed: { 0: 'print("Hello, world")' }, prints: 'Hello, world\n' },
  'Function': { typed: { 0: 'value * 2' } },
  'Function that can fail': { typed: { 0: 'value' } },
  'Method': { head: 'struct Name {\n    int value\n\n    ', tail: '\n}\n', typed: { 0: 'this.value' } },
  'Constructor': { head: 'struct Name {\n    int value\n\n    ', tail: '\n}\n\nvoid main() {\n    print(Name(3).value)\n}\n', prints: '3\n' },
  'format method': { head: 'struct Name : IFormattable {\n    int value\n\n    ', tail: '\n}\n\nvoid main() {\n    print(Name { value = 3 })\n}\n', typed: { 0: 'Name of {this.value}' }, prints: 'Name of 3\n' },
  'compare method': { ...inStruct, tail: '\n}\n\nvoid main() {\n    print(Name { value = 1 } < Name { value = 2 })\n}\n', prints: 'true\n' },
  'Struct': { tail: '\n\nvoid main() {\n    print(Name { value = 3 }.value)\n}\n', prints: '3\n' },
  'Enum': { tail: '\n\nvoid main() {\n    if Name.First is not Second {\n        print("first")\n    }\n}\n', prints: 'first\n' },
  'Union': { tail: '\n\nvoid main() {\n    print(Name.NotFound("a.txt"))\n    print(Name.Empty)\n}\n', prints: 'NotFound("a.txt")\nEmpty\n' },
  'Interface': { tail: '\n\nstruct Name : IName {\n    int held\n\n    int value(read this) {\n        return this.held\n    }\n}\n\nint twice<T>(read T named) where T : IName {\n    return named.value() * 2\n}\n\nvoid main() {\n    print(twice(read Name { held = 3 }))\n}\n', prints: '6\n' },
  'Enum with numbers': { tail: '\n\nvoid main() {\n    print((byte)Name.Second)\n}\n', prints: '2\n' },
  'match': { ...inMain(['var value = 0']), typed: { 3: 'print("none")', 0: 'print("some")' }, prints: 'none\n' },
  'match on a Result': { ...inMain(['var result = int.parse("12")']), typed: { 3: 'print(value)', 0: 'print(error)' }, prints: '12\n' },
  'if': { ...inMain(['var condition = true']), typed: { 0: 'print("yes")' }, prints: 'yes\n' },
  'if else': { ...inMain(['var condition = false']), typed: { 2: 'print("yes")', 0: 'print("no")' }, prints: 'no\n' },
  'if is not null': { ...inMain(['int? value = 3']), typed: { 0: 'print(value + 1)' }, prints: '4\n' },
  'if is': { ...inMain(['var result = int.parse("12")']), typed: { 0: 'print(value)' }, prints: '12\n' },
  'for over a range': { ...inMain(['var count = 3']), typed: { 0: 'print(i)' }, prints: '0\n1\n2\n' },
  'for over a range, the last first': { ...inMain(['var count = 3']), typed: { 0: 'print(i)' }, prints: '2\n1\n0\n' },
  'for read': { ...inMain(['var items = List<int> { 1, 2 }']), typed: { 0: 'print(item)' }, prints: '1\n2\n' },
  'for ref': { ...inMain(['var items = List<int> { 1, 2 }'], '    print(items)\n'), typed: { 0: 'item = item * 2' }, prints: '[2, 4]\n' },
  'for over a HashMap': { ...inMain(['var map = HashMap<string, int> { {"one", 1} }']), prints: 'one: 1\n' },
  'while': { ...inMain(['var condition = true']), typed: { 0: 'condition = false' }, prints: '' },
  'while true': { ...inMain([]), typed: { 0: 'break' }, prints: '' },
  'test': { typed: { 0: '1 + 1 == 2' }, tested: '1 test(s) passed' },
  'use': { tail: '\n\nvoid main() {\n    print(answer())\n}\n', files: { 'module/answer.sg': 'public int answer() {\n    return 42\n}\n' }, prints: '42\n' },
  'try': { head: 'Result<int, NumberError> twice(read string text) {\n    ', tail: '\n    return Ok(value * 2)\n}\n', typed: { 0: 'int.parse(text)' } },
  'or return': { head: 'int twice(int? found) {\n    ', tail: '\n    return value * 2\n}\n', typed: { 0: '0' } },
  'print': { ...inMain([]), typed: { 1: 'Hello, world' }, prints: 'Hello, world\n' },
  'print with values': { ...inMain(['var value = 3']), prints: 'value: 3\n' },
  'printError': { ...inMain([]), typed: { 1: 'no such file' }, prints: '' },
  'const': { tail: '\n\nvoid main() {\n    print(Name)\n}\n', prints: '0\n' },
  'List': { ...inMain([], '    print(items)\n'), prints: '[1, 2, 3]\n' },
  'HashMap': { ...inMain([], '    print(map["one"])\n'), prints: '1\n' },
};

// The text VS Code writes for a snippet body: `$1`, `${1}`, `${1:default}` (a default may hold
// tab stops), `${1|one,two|}` (the first choice), and `\$`, `\}`, `\\` for the characters
// themselves. A tab stop written twice shows what its first default is; one with no default
// anywhere is where the writer types. Variables and transforms are not used by these snippets
// and are refused.
function expand(body, typed, name) {
  const source = body.join('\n');
  const defaults = new Map();
  let at = 0;
  const fail = (what) => { throw new Error(`${name}: ${what} at character ${at} of the body`); };
  // First the tree, then the text, since a mirror may stand before the default it shows.
  function parse(inDefault) {
    const parts = [];
    let text = '';
    const flush = () => { if (text !== '') { parts.push(text); text = ''; } };
    while (at < source.length) {
      const c = source[at];
      if (c === '\\' && at + 1 < source.length && '$}\\'.includes(source[at + 1])) {
        text += source[at + 1];
        at += 2;
      } else if (c === '}' && inDefault) {
        break;
      } else if (c === '$') {
        const stop = /^\$(\d+)/.exec(source.slice(at));
        const open = /^\$\{(\d+)/.exec(source.slice(at));
        if (stop) {
          flush();
          at += stop[0].length;
          parts.push({ stop: stop[1] });
        } else if (open) {
          flush();
          at += open[0].length;
          const node = { stop: open[1] };
          if (source[at] === ':') {
            at += 1;
            node.inner = parse(true);
          } else if (source[at] === '|') {
            const end = source.indexOf('|}', at);
            if (end < 0) fail('a choice that does not end');
            node.inner = [source.slice(at + 1, end).split(',')[0]];
            at = end + 1;
          }
          if (source[at] !== '}') fail('a tab stop that does not end');
          at += 1;
          if (node.inner !== undefined && !defaults.has(node.stop)) defaults.set(node.stop, node.inner);
          parts.push(node);
        } else if (/^\$(\{?[A-Za-z_])/.test(source.slice(at))) {
          fail('a variable, which this test does not expand');
        } else {
          text += c;
          at += 1;
        }
      } else {
        text += c;
        at += 1;
      }
    }
    flush();
    return parts;
  }
  const tree = parse(false);
  const used = new Set();
  const write = (parts) => parts.map((part) => {
    if (typeof part === 'string') return part;
    if (defaults.has(part.stop)) return write(defaults.get(part.stop));
    used.add(part.stop);
    return typed[part.stop] ?? '';
  }).join('');
  const text = write(tree);
  for (const stop of Object.keys(typed)) {
    if (!used.has(stop)) throw new Error(`${name}: the case types at $${stop}, which the snippet does not have or gives a default`);
  }
  return text;
}

function run(args, cwd) {
  // A program that does not end is stopped and told of, not waited for.
  const result = spawnSync(sg, args, { cwd, encoding: 'utf8', timeout: 30000 });
  if (result.error && result.error.code === 'ENOENT') {
    console.error(`snippets: there is no program \`${sg}\`; name the sg program with SG=...`);
    process.exit(2);
  }
  const hung = result.error && result.error.code === 'ETIMEDOUT';
  return { code: hung ? -1 : result.status, out: result.stdout ?? '', all: `${result.stdout ?? ''}${result.stderr ?? ''}${hung ? `\n\`${sg} ${args.join(' ')}\` did not end in 30 seconds and was stopped\n` : ''}` };
}

const work = mkdtempSync(join(tmpdir(), 'sg-snippets-'));
// Every setting at its default, whatever `sg.format` lies above the temporary folder.
const settings = join(work, 'defaults.format');
writeFileSync(settings, '');

const failures = [];
const prefixes = new Map();
let count = 0;
for (const [name, snippet] of Object.entries(snippets)) {
  count += 1;
  const problems = [];
  const wrong = (what, shown = '') => problems.push(`${what}${shown === '' ? '' : `\n${shown.trimEnd().replace(/^/gm, '    ')}`}`);
  const body = Array.isArray(snippet.body) ? snippet.body : [snippet.body];
  if (typeof snippet.description !== 'string' || snippet.description === '') wrong('it has no description');
  const words = [snippet.prefix].flat();
  if (words.length === 0 || words.some((word) => typeof word !== 'string' || word === '')) wrong('it has no prefix');
  const first = words[words.length - 1];
  if (prefixes.has(first)) wrong(`its last prefix \`${first}\`, the one that picks it alone, is that of "${prefixes.get(first)}" too`);
  prefixes.set(first, name);
  // A step in is a tab at the start of a line, which VS Code writes as the editor's own step.
  for (const line of body) {
    if (/^\t* /.test(line) || /\t/.test(line.replace(/^\t+/, ''))) wrong(`a line steps in with spaces, or has a tab inside it: ${JSON.stringify(line)}`);
  }
  const at = cases[name];
  if (at === undefined) {
    failures.push({ name, problems: ['there is no case for it in test/snippets.mjs'] });
    continue;
  }
  let text;
  try {
    text = expand(body, at.typed ?? {}, name);
  } catch (error) {
    failures.push({ name, problems: [...problems, error.message] });
    continue;
  }
  const head = at.head ?? '';
  const depth = /[^\n]*$/.exec(head)[0];
  if (depth.trim() !== '') throw new Error(`${name}: the last line of its head is not only spaces`);
  const program = `${head}${text.split('\n').map((line, i) => (i === 0 ? line : `${depth}${line}`).replace(/^(\s*?)(\t+)/, (_, spaces, tabs) => `${spaces}${'    '.repeat(tabs.length)}`)).join('\n')}${at.tail ?? '\n'}`;
  const folder = join(work, String(count).padStart(2, '0'));
  mkdirSync(folder);
  const file = join(folder, 'snippet.sg');
  writeFileSync(file, program);
  for (const [path, content] of Object.entries(at.files ?? {})) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    writeFileSync(join(folder, path), content);
  }
  const laid = run(['fmt', '--settings', settings, '--check', 'snippet.sg'], folder);
  if (laid.code !== 0) wrong('`sg fmt --check` would change it, or a name is against the naming rule', laid.all);
  const checked = run(['test', 'snippet.sg'], folder);
  if (checked.code !== 0) wrong('`sg test` refuses it', checked.all);
  else if (at.tested !== undefined && !checked.out.includes(at.tested)) wrong(`\`sg test\` does not say \`${at.tested}\``, checked.all);
  if (at.prints !== undefined) {
    const ran = run(['snippet.sg'], folder);
    if (ran.code !== 0) wrong('`sg` does not run it', ran.all);
    else if (ran.out !== at.prints) wrong(`it prints ${JSON.stringify(ran.out)}, not ${JSON.stringify(at.prints)}`);
  }
  if (problems.length > 0) failures.push({ name, problems, program });
}
for (const name of Object.keys(cases)) {
  if (!(name in snippets)) failures.push({ name, problems: ['test/snippets.mjs has a case for it, but snippets/sg.json has no such snippet'] });
}

if (failures.length > 0) {
  for (const { name, problems, program } of failures) {
    console.error(`FAIL  ${name}`);
    for (const problem of problems) console.error(`  ${problem}`);
    if (program !== undefined) console.error(`  the program:\n${program.trimEnd().replace(/^/gm, '    ')}`);
  }
  console.error(`${failures.length} of ${count} snippet(s) failed; the programs are in ${work}`);
  process.exit(1);
}
rmSync(work, { recursive: true, force: true });
console.log(`${count} snippet(s) are SG as \`sg fmt\` lays it out`);
