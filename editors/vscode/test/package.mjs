// What `npm run package` made holds what the extension needs and nothing else. The newest
// `dist/*.vsix` is opened (with `unzip`, which Linux and macOS have) and then:
//   every file `package.json` names is there (the program, the grammars, the snippets, the
//   icon of the files, the icon of the extension, ...);
//   every `require("...")` reached from the program finds its file inside the package, the
//   packages of `node_modules` among them (`vscode` and Node's own modules are the editor's);
//   a JavaScript file nothing loads lies beside one that is loaded (a package's other functions
//   come with the ones used); a folder of JavaScript nothing loads, such as a build for a
//   browser, belongs in `.vscodeignore`;
//   beside the JavaScript there are only the files listed in `kept` below.
// So a line too many in `.vscodeignore`, or a new version of the client that moves its files,
// fails here and not in the editor of the person who installs it.
//   npm run package && node test/package.mjs        (--list writes every file of the package)
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync } from 'node:fs';
import { builtinModules, createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, '..', 'dist');
const packages = existsSync(dist) ? readdirSync(dist).filter((name) => name.endsWith('.vsix')) : [];
if (packages.length === 0) {
  console.error('package: there is no dist/*.vsix; `npm run package` makes it');
  process.exit(2);
}
const vsix = packages.map((name) => join(dist, name)).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
const work = realpathSync(mkdtempSync(join(tmpdir(), 'sg-vsix-')));
const opened = spawnSync('unzip', ['-q', vsix, '-d', work], { encoding: 'utf8', timeout: 60000 });
if (opened.error || opened.status !== 0) {
  console.error(`package: unzip could not open ${vsix}: ${opened.error?.message ?? opened.stderr}`);
  process.exit(2);
}
const root = join(work, 'extension');

const problems = [];
const all = [];
(function walk(folder) {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    if (entry.isDirectory()) walk(join(folder, entry.name));
    else all.push(relative(root, join(folder, entry.name)).split(sep).join('/'));
  }
})(root);
all.sort();

// The files the manifest names.
const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const contributes = manifest.contributes ?? {};
const named = [
  manifest.main,
  manifest.icon,
  ...(contributes.languages ?? []).flatMap((language) => [language.configuration, language.icon?.light, language.icon?.dark]),
  ...(contributes.grammars ?? []).map((grammar) => grammar.path),
  ...(contributes.snippets ?? []).map((snippet) => snippet.path),
].filter((path) => path !== undefined).map((path) => path.replace(/^\.\//, ''));
for (const path of named) {
  if (!all.includes(path)) problems.push(`package.json names ${path}, which is not in the package`);
}

// Every file a `require` reaches, from the program on. A `require` whose word is not a text
// cannot be followed and is told of.
const own = new Set([...builtinModules, ...builtinModules.map((name) => `node:${name}`), 'vscode']);
const loaded = new Set();
const queue = [join(root, manifest.main)];
while (queue.length > 0) {
  const file = queue.pop();
  if (loaded.has(file) || !existsSync(file)) continue;
  loaded.add(file);
  if (!/\.[cm]?js$/.test(file)) continue;
  const text = readFileSync(file, 'utf8');
  const from = createRequire(file);
  for (const found of text.matchAll(/\brequire\(\s*(?:"([^"]+)"|'([^']+)')\s*\)/g)) {
    const word = found[1] ?? found[2];
    if (own.has(word)) continue;
    let target;
    try {
      target = from.resolve(word);
    } catch {
      problems.push(`${relative(root, file)} needs \`${word}\`, which is not in the package`);
      continue;
    }
    if (!target.startsWith(root + sep)) problems.push(`${relative(root, file)} finds \`${word}\` outside the package, at ${target}`);
    else queue.push(target);
  }
  for (const found of text.matchAll(/\brequire\(\s*(?!["'\s)])([^)]{0,40})/g)) {
    problems.push(`${relative(root, file)} loads what this test cannot follow: require(${found[1]}`);
  }
}

// Beside the JavaScript that is loaded: what the manifest names, each package's own
// `package.json` (Node reads it to find the file to load), the licences and notices of the
// packages, which go wherever their code goes, and the extension's own manifest, README and
// licence.
const kept = (path) => named.includes(path)
  || ['package.json', 'readme.md', 'LICENSE.txt'].includes(path)
  || /^node_modules\/.*\/package\.json$/.test(path)
  || /^node_modules\/(?:@[^/]+\/)?[^/]+\/(?:licen[sc]e|thirdpartynotices)(?:\.(?:md|txt))?$/i.test(path);
const reached = new Set([...loaded].map((file) => relative(root, file).split(sep).join('/')));
const folders = new Set([...reached].map((path) => dirname(path)));
const spare = [];
for (const path of all) {
  if (reached.has(path) || kept(path)) continue;
  if (!/\.[cm]?js$/.test(path)) problems.push(`${path} is in the package, and the extension does not need it: a line of .vscodeignore leaves it out`);
  else if (!folders.has(dirname(path))) problems.push(`${path} is in the package, but nothing loads it or a file beside it: a line of .vscodeignore leaves it out`);
  else spare.push(path);
}
for (const folder of new Set(all.filter((path) => path.startsWith('node_modules/')).map((path) => /^node_modules\/((?:@[^/]+\/)?[^/]+)/.exec(path)[1]))) {
  if (!all.some((path) => new RegExp(`^node_modules/${folder}/licen[sc]e`, 'i').test(path))) problems.push(`node_modules/${folder} is in the package without its licence`);
}
if (!all.includes('LICENSE.txt')) problems.push('the package has no LICENSE.txt');

if (process.argv.includes('--list')) console.log(all.map((path) => (spare.includes(path) ? `${path}  (not loaded)` : path)).join('\n'));
rmSync(work, { recursive: true, force: true });
const size = statSync(vsix).size;
if (problems.length > 0) {
  for (const problem of problems) console.error(`FAIL  ${problem}`);
  console.error(`${problems.length} thing(s) wrong in ${relative(join(here, '..'), vsix)}`);
  process.exit(1);
}
console.log(`${relative(join(here, '..'), vsix)}: ${all.length} files, ${(size / 1024).toFixed(0)} KB; nothing the extension loads is missing, and ${reached.size} of its ${reached.size + spare.length} JavaScript files are loaded`);
