// The client of `sg lsp` for VS Code (choice 1376): it starts the language server of `sg` for
// files of SG and shows what it finds, and lays a file out when asked (choices 2462, 2467). The
// lenses of the server run the program and its tests in a terminal, and show the places of a
// name (choices 2552-2555); `debug.js` debugs it (choices 2578-2582). Plain JavaScript, so there
// is nothing to build.
"use strict";

const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");
const debug = require("./debug");

let client;

function activate(context) {
    // `sg.path` names the program; without it, `sg` is looked for on the PATH. A workspace that
    // is not trusted cannot set it (`restrictedConfigurations` in package.json).
    const configured = vscode.workspace.getConfiguration("sg").get("path");
    const command = typeof configured === "string" && configured.trim() !== "" ? configured.trim() : "sg";
    const server = { command, args: ["lsp"] };
    client = new LanguageClient("sg", "SG", { run: server, debug: server }, {
        // `sg.format` too: the server shows a line of it that it cannot take (choice 2466).
        documentSelector: [{ scheme: "file", language: "sg" }, { scheme: "file", language: "sg-format" }],
        // "Debug" beside each lens that runs (choice 2578), added here: the server gives every
        // editor the same lenses.
        middleware: {
            provideCodeLenses: async (document, token, next) => debug.withDebugLenses(await next(document, token)),
        },
    });
    client.start().catch((error) => {
        vscode.window.showErrorMessage(`SG: \`${command} lsp\` did not start (${error.message}). Set "sg.path" to the sg program.`);
    });
    context.subscriptions.push({ dispose: () => client && client.stop() });
    // The commands of the lenses, which only the lenses give; none is in the command palette.
    context.subscriptions.push(
        vscode.commands.registerCommand("sg.run", (program) => run(command, program, [program?.program], "run")),
        vscode.commands.registerCommand("sg.test", (program) => {
            const only = typeof program?.test === "string" ? ["--only", program.test] : [];
            return run(command, program, ["test", program?.program, ...only], typeof program?.test === "string" ? `test "${program.test}"` : "tests");
        }),
        vscode.commands.registerCommand("sg.showReferences", showReferences),
    );
    debug.register(context, command);
}

// Runs `sg` with these words in a terminal of the editor, from the folder of the program. The
// words go to the program as they are, with no shell between to read them. A workspace that is
// not trusted runs nothing: its code would run.
function run(command, program, words, what) {
    if (typeof program?.program !== "string" || typeof program?.folder !== "string") {
        return;
    }
    if (!vscode.workspace.isTrusted) {
        vscode.window.showWarningMessage("SG: a workspace that is not trusted runs no program; trust it to run this one.");
        return;
    }
    const scope = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(program.folder)) ?? vscode.TaskScope.Workspace;
    const name = `${what} ${program.program}`;
    const task = new vscode.Task({ type: "sg" }, scope, name, "sg", new vscode.ProcessExecution(command, words, { cwd: program.folder }));
    task.presentationOptions = { reveal: vscode.TaskRevealKind.Always, panel: vscode.TaskPanelKind.Dedicated, clear: true };
    return vscode.tasks.executeTask(task);
}

// Shows the places of the name at a place of a file, its declaration left out, as the lens
// counted them: the server finds them as it does for "Find All References".
async function showReferences(uri, position) {
    if (typeof uri !== "string" || typeof position?.line !== "number" || typeof position?.character !== "number") {
        return;
    }
    const file = vscode.Uri.parse(uri);
    const at = new vscode.Position(position.line, position.character);
    const found = (await vscode.commands.executeCommand("vscode.executeReferenceProvider", file, at)) ?? [];
    const places = found.filter((place) => !(place.uri.toString() === file.toString() && place.range.contains(at)));
    await vscode.commands.executeCommand("editor.action.showReferences", file, at, places);
}

function deactivate() {
    return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };
