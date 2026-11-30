// The colours of the grammars, held still: each sample in `grammar/` is read by the grammar
// `package.json` names for its language, with the engine VS Code reads grammars with
// (vscode-textmate and vscode-oniguruma), and what each token is called is compared with the
// `.snap` file beside the sample. A change to a grammar that moves a colour shows as a difference
// here; when the change is meant, `node test/grammar.mjs --update` writes the `.snap` files again
// and the difference is read in the commit.
// A `.snap` shows each line after `>` and, under it, a line for each token that has a name:
// `^` under its characters, then its scopes without the first (`source.sg`).
// The samples of SG are SG: `sg fmt --check` and `sg test` must take each one. `SG` names the sg
// program (`sg` on the PATH by default).
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const textmate = require('vscode-textmate');
const oniguruma = require('vscode-oniguruma');

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');
const samples = join(here, 'grammar');
const sg = process.env.SG || 'sg';
const update = process.argv.includes('--update');

// The sample of a language is told by its ending: `sample.sg` is SG, `layout.format` an `sg.format`
// (not named so here, or `sg fmt` would lay out the sample beside it as it says).
const languages = { '.sg': 'sg', '.format': 'sg-format' };
const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const grammars = new Map(manifest.contributes.grammars.map((grammar) => [grammar.scopeName, join(root, grammar.path)]));
const scopeOf = new Map(manifest.contributes.grammars.map((grammar) => [grammar.language, grammar.scopeName]));

const wasm = readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm'));
const onigLib = oniguruma.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength)).then(() => ({
  createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns),
  createOnigString: (text) => new oniguruma.OnigString(text),
}));
const registry = new textmate.Registry({
  onigLib,
  loadGrammar: async (scope) => (grammars.has(scope) ? textmate.parseRawGrammar(readFileSync(grammars.get(scope), 'utf8'), grammars.get(scope)) : null),
});

async function colours(path, scope) {
  const grammar = await registry.loadGrammar(scope);
  if (grammar === null) throw new Error(`package.json names no grammar for ${scope}`);
  const out = [];
  let stack = textmate.INITIAL;
  for (const line of readFileSync(path, 'utf8').replace(/\n$/, '').split('\n')) {
    out.push(`>${line}`);
    const read = grammar.tokenizeLine(line, stack);
    stack = read.ruleStack;
    for (const token of read.tokens) {
      const names = token.scopes.slice(1);
      if (names.length === 0 || token.endIndex === token.startIndex) continue;
      out.push(`#${' '.repeat(token.startIndex)}${'^'.repeat(token.endIndex - token.startIndex)} ${names.join(' ')}`);
    }
  }
  return `${out.join('\n')}\n`;
}

let failed = 0;
let count = 0;
const fail = (what) => { failed += 1; console.error(what); };
for (const name of readdirSync(samples).sort()) {
  if (name.endsWith('.snap')) continue;
  const language = languages[extname(name)];
  if (language === undefined) {
    fail(`FAIL  ${name}: a sample ends with ${Object.keys(languages).join(' or ')}`);
    continue;
  }
  count += 1;
  const path = join(samples, name);
  if (language === 'sg') {
    for (const args of [['fmt', '--check', name], ['test', name]]) {
      // A program that does not end is stopped and told of, not waited for.
      const result = spawnSync(sg, args, { cwd: samples, encoding: 'utf8', timeout: 30000 });
      if (result.error && result.error.code === 'ENOENT') {
        console.error(`grammar: there is no program \`${sg}\`; name the sg program with SG=...`);
        process.exit(2);
      }
      if (result.error && result.error.code === 'ETIMEDOUT') fail(`FAIL  ${name}: \`${sg} ${args.join(' ')}\` did not end in 30 seconds and was stopped`);
      else if (result.status !== 0) fail(`FAIL  ${name}: \`sg ${args.join(' ')}\` does not take it\n${`${result.stdout}${result.stderr}`.trimEnd().replace(/^/gm, '    ')}`);
    }
  }
  const got = await colours(path, scopeOf.get(language));
  const snap = `${path}.snap`;
  if (update) {
    if (!existsSync(snap) || readFileSync(snap, 'utf8') !== got) {
      writeFileSync(snap, got);
      console.log(`wrote ${name}.snap`);
    }
    continue;
  }
  if (!existsSync(snap)) {
    fail(`FAIL  ${name}: there is no ${name}.snap; \`node test/grammar.mjs --update\` writes it`);
    continue;
  }
  const want = readFileSync(snap, 'utf8');
  if (want === got) continue;
  // The first line that differs, with the line of the sample it belongs to.
  const [wanted, given] = [want.split('\n'), got.split('\n')];
  let at = 0;
  while (at < wanted.length && at < given.length && wanted[at] === given[at]) at += 1;
  let source = at;
  while (source > 0 && !(given[source] ?? wanted[source] ?? '').startsWith('>')) source -= 1;
  const line = given.slice(0, source + 1).filter((text) => text.startsWith('>')).length;
  fail(`FAIL  ${name}: the colours of line ${line} are not those of ${name}.snap\n    ${given[source] ?? wanted[source]}\n    in the .snap: ${wanted[at] ?? '(nothing more)'}\n    now:          ${given[at] ?? '(nothing more)'}\n  when the change is meant, \`node test/grammar.mjs --update\` writes the .snap again`);
}
for (const name of readdirSync(samples)) {
  if (name.endsWith('.snap') && !existsSync(join(samples, name.slice(0, -'.snap'.length)))) fail(`FAIL  ${name}: there is no sample of that name`);
}

if (failed > 0) {
  console.error(`${failed} thing(s) wrong in the colours of ${count} sample(s)`);
  process.exit(1);
}
if (!update) console.log(`${count} sample(s) are coloured as their .snap files say`);
