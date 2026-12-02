// The extension in a real VS Code: a copy of `workspace/` is opened in a VS Code of a version
// held still (downloaded once into `.vscode-test/`), the extension is loaded from this folder,
// and `suite/index.js` asks the editor, as a person would by hand, for what `sg lsp` gives:
// the errors as a file is typed and their fixes, layout, hover, the places of a name, renaming,
// completion, the hints, the colours, the lenses and what they run, the calls. Then a program
// is built and stopped on a line of a `.sg` file in CodeLLDB and in lldb-dap, by configurations of
// the type `sg` in `workspace/.vscode/launch.json` and by the lenses "Debug" and "Debug test", and
// its values read as SG writes them.
//   SG=/path/to/sg node test/editor/run.mjs        (`sg` on the PATH by default)
// The user settings and the workspace are made new in a temporary folder each time, and the only
// extensions are this one and the two debuggers, so what is on this machine plays no part.
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { downloadAndUnzipVSCode, resolveCliArgsFromVSCodeExecutablePath, runTests } = require('@vscode/test-electron');

// The version of VS Code the tests are run in, and of the debuggers the program is stopped in;
// a new one is taken by changing it here. The debuggers are fetched from the Marketplace once,
// into `.vscode-test/extensions`; `--no-debug` leaves them out, and their checks with them.
const VERSION = '1.148.0';
const DEBUGGERS = ['vadimcn.vscode-lldb@1.12.3', 'llvm-vs-code-extensions.lldb-dap@0.4.1'];
const debug = !process.argv.includes('--no-debug');

const here = dirname(fileURLToPath(import.meta.url));
const extension = resolve(here, '..', '..');
const sg = process.env.SG || 'sg';
const found = spawnSync(sg, ['--help'], { encoding: 'utf8', timeout: 30000 });
if (found.status !== 0) {
  console.error(`editor: \`${sg} --help\` did not run; SG names the sg program`);
  process.exit(2);
}

const work = realpathSync(mkdtempSync(join(tmpdir(), 'sg-editor-')));
const workspace = join(work, 'workspace');
cpSync(join(here, 'workspace'), workspace, { recursive: true });
const user = join(work, 'user');
mkdirSync(join(user, 'User'), { recursive: true });
const settings = {
  'sg.path': sg,
  'security.workspace.trust.enabled': false,
  'extensions.autoUpdate': false,
  'extensions.autoCheckUpdates': false,
  'update.mode': 'none',
  'telemetry.telemetryLevel': 'off',
  'workbench.startupEditor': 'none',
  'git.enabled': false,
};

// The extension finds the formatters beside an `sg` built in a repository (`target/release/sg`);
// an `sg` from elsewhere is given those of this repository by the setting.
const sgPath = sg.includes('/') || sg.includes('\\') ? resolve(sg) : undefined;
if (sgPath === undefined || !existsSync(join(dirname(realpathSync(sgPath)), '..', '..', 'src', 'debug', 'sg_lldb.py'))) {
  settings['sg.debugFormatters'] = resolve(extension, '..', '..', 'interpreter', 'src', 'debug');
}
writeFileSync(join(user, 'User', 'settings.json'), JSON.stringify(settings, null, 2));

let code = 1;
try {
  const vscode = await downloadAndUnzipVSCode({ version: VERSION, cachePath: join(extension, '.vscode-test') });
  const extensions = join(extension, '.vscode-test', 'extensions');
  if (debug) {
    const [cli, ...rest] = resolveCliArgsFromVSCodeExecutablePath(vscode);
    const args = rest.filter((each) => !each.startsWith('--extensions-dir') && !each.startsWith('--user-data-dir'));
    const listed = spawnSync(cli, [...args, '--extensions-dir', extensions, '--list-extensions', '--show-versions'], { encoding: 'utf8', timeout: 120000, shell: process.platform === 'win32' });
    const have = (listed.stdout || '').split(/\r?\n/);
    for (const each of DEBUGGERS.filter((one) => !have.includes(one))) {
      const installed = spawnSync(cli, [...args, '--extensions-dir', extensions, '--install-extension', each, '--force'], { encoding: 'utf8', timeout: 600000, shell: process.platform === 'win32' });
      if (installed.status !== 0) {
        throw new Error(`the debugger ${each} was not installed: ${installed.stderr || installed.stdout}`);
      }
    }
  }
  code = await runTests({
    vscodeExecutablePath: vscode,
    extensionDevelopmentPath: extension,
    extensionTestsPath: join(here, 'suite', 'index.js'),
    extensionTestsEnv: { SG_EDITOR_WORKSPACE: workspace, SG_EDITOR_SG: sg, SG_EDITOR_DEBUG: debug ? '1' : '' },
    launchArgs: [workspace, '--user-data-dir', user, '--extensions-dir', debug ? extensions : join(work, 'extensions'), '--disable-workspace-trust', '--skip-welcome', '--skip-release-notes', '--disable-gpu'],
  });
} catch (error) {
  console.error(`editor: ${error?.message ?? error}`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
process.exit(code);
