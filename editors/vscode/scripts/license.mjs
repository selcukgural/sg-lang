// Writes `LICENSE.txt`, the licence a package of the extension carries, from the two licences at
// the root of the repository, so there is one text of each and the package cannot fall behind
// it. `vsce` runs this before it packages (`vscode:prepublish` in package.json); the file is not
// kept in the repository.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const extension = join(dirname(fileURLToPath(import.meta.url)), '..');
const repository = join(extension, '..', '..');
const rule = '-'.repeat(78);
const text = [
  'SG for Visual Studio Code is licensed under either of the MIT license or the',
  'Apache License, Version 2.0, at your option. Both follow. The packages in',
  'node_modules are the work of others, each under the licence in its folder.',
  '',
  rule,
  'MIT license',
  rule,
  '',
  readFileSync(join(repository, 'LICENSE-MIT'), 'utf8').trimEnd(),
  '',
  rule,
  'Apache License, Version 2.0',
  rule,
  '',
  readFileSync(join(repository, 'LICENSE-APACHE'), 'utf8').trimEnd(),
  '',
].join('\n');
writeFileSync(join(extension, 'LICENSE.txt'), text);
