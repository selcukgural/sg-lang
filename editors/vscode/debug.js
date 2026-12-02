// Debugging a program of SG in VS Code (choices 2578-2582). The extension brings no debugger of
// its own: a configuration of the type `sg` names the program, and is turned here into one of a
// debugger for C that is installed, after `sg build` has made a debug build of the program in a
// folder of the extension's own. `sg` knows nothing of the editor: every step here is a command
// any person can type (`sg build`, `sg build --test --only "name"`), so another editor does the
// same in its own extension, with the same `sg`.
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

// The debuggers a configuration is turned into, in the order one is taken when the configuration
// names none: the first that is installed. gdb reads the debug information of Linux; on macOS and
// Windows it is not offered (a build of Clang on Windows keeps it in a `.pdb`, which gdb does not
// read). The debugger of Visual Studio (`cppvsdbg`) waits until `sg.natvis` has been tried in it.
const DEBUGGERS = [
    { name: "codelldb", extension: "vadimcn.vscode-lldb", title: "CodeLLDB" },
    { name: "lldb-dap", extension: "llvm-vs-code-extensions.lldb-dap", title: "LLDB DAP" },
    { name: "gdb", extension: "ms-vscode.cpptools", title: "C/C++ (gdb)", only: "linux" },
];

// The files of formatters that show a text, a list or an enum as SG writes them, and stop the
// program where it panics, by the debugger they are for.
const FORMATTERS = { codelldb: "sg_lldb.py", "lldb-dap": "sg_lldb.py", gdb: "sg_gdb.py" };

let said = false;

function register(context, command) {
    const provider = new Provider(context, command);
    context.subscriptions.push(
        vscode.debug.registerDebugConfigurationProvider("sg", provider),
        // The lenses "Debug" and "Debug test" (choice 2578): the program and the test the lens of
        // "Run" beside them was given.
        vscode.commands.registerCommand("sg.debug", (program) => {
            if (typeof program?.program !== "string" || typeof program?.folder !== "string") {
                return;
            }
            const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(program.folder));
            const test = typeof program.test === "string" ? program.test : undefined;
            const name = test === undefined ? `Debug ${path.basename(program.program)}` : `Debug test "${test}"`;
            const configuration = { type: "sg", request: "launch", name, program: program.program, cwd: program.folder };
            if (test !== undefined) {
                configuration.test = test;
            }
            return vscode.debug.startDebugging(folder, configuration);
        }),
    );
}

// The lenses of the server, with "Debug" beside each "▶ Run" and "Debug test" beside each
// "▶ Run test": the server is not asked for them, and gives every editor the same lenses.
function withDebugLenses(lenses) {
    if (!Array.isArray(lenses)) {
        return lenses;
    }
    const all = [];
    for (const lens of lenses) {
        all.push(lens);
        const command = lens.command;
        const program = command?.arguments?.[0];
        const one = command?.command === "sg.test" && typeof program?.test === "string";
        if (command?.command === "sg.run" || one) {
            all.push(new vscode.CodeLens(lens.range, { title: one ? "Debug test" : "Debug", command: "sg.debug", arguments: [program] }));
        }
    }
    return all;
}

class Provider {
    constructor(context, command) {
        this.context = context;
        this.command = command;
    }

    // What `launch.json` is given when it is made from the list of debuggers.
    provideDebugConfigurations(folder) {
        return [{ type: "sg", request: "launch", name: "Debug", program: folder ? "${workspaceFolder}" : "${file}" }];
    }

    // F5 with no `launch.json`: the program of the file in the editor, as its lens "▶ Run" names it.
    async resolveDebugConfiguration(folder, configuration) {
        if (!configuration.type && !configuration.request && !configuration.name) {
            const program = await programOfEditor();
            if (program === undefined) {
                vscode.window.showErrorMessage("SG: the file in the editor is of no program with a `main`; open the file of `main`, or name the program in launch.json.");
                return undefined;
            }
            return { type: "sg", request: "launch", name: `Debug ${path.basename(program.program)}`, program: program.program, cwd: program.folder };
        }
        return configuration;
    }

    // Builds the program and gives the configuration of the debugger that runs it.
    async resolveDebugConfigurationWithSubstitutedVariables(folder, configuration) {
        if (!vscode.workspace.isTrusted) {
            vscode.window.showWarningMessage("SG: a workspace that is not trusted runs no program; trust it to debug this one.");
            return undefined;
        }
        if (typeof configuration.program !== "string" || configuration.program.trim() === "") {
            vscode.window.showErrorMessage('SG: the configuration names no program: "program" is a file of SG or a folder.');
            return undefined;
        }
        const base = folder?.uri.fsPath ?? process.cwd();
        const program = path.resolve(base, configuration.program);
        const test = typeof configuration.test === "string" ? configuration.test : undefined;
        const debuggerName = chosen(configuration.debugger);
        if (typeof debuggerName !== "string") {
            vscode.window.showErrorMessage(debuggerName.error);
            return undefined;
        }
        const out = await this.output(program, test !== undefined);
        const built = await build(this.command, folder, program, out, test);
        if (built !== 0) {
            if (built !== undefined) {
                vscode.window.showErrorMessage(`SG: \`sg build\` ended with ${built}; its messages are in the terminal of the task.`);
            }
            return undefined;
        }
        const cwd = typeof configuration.cwd === "string" ? path.resolve(base, configuration.cwd) : fs.statSync(program, { throwIfNoEntry: false })?.isDirectory() ? program : path.dirname(program);
        // The program of tests runs each test in a process of its own, which a debugger does not
        // follow; built with `--only`, it holds the tests of the name, and runs the first alone.
        const args = test !== undefined ? ["--only", "0"] : Array.isArray(configuration.args) ? configuration.args.map(String) : [];
        const env = configuration.env && typeof configuration.env === "object" ? configuration.env : undefined;
        const formatters = await formattersFile(this.command, debuggerName);
        return launch(debuggerName, { name: configuration.name, program: executable(out), args, cwd, env, formatters });
    }

    // Where the program is built: a folder of the extension for this workspace, never beside the
    // files of the program.
    async output(program, tests) {
        const storage = this.context.storageUri ?? this.context.globalStorageUri;
        const folder = path.join(storage.fsPath, "debug");
        await fs.promises.mkdir(folder, { recursive: true });
        const name = path.basename(program).replace(/\.sg$/, "") || "program";
        return path.join(folder, tests ? `${name}-tests` : name);
    }
}

// The program of the file in the editor: the one the lens "▶ Run" of that file names.
async function programOfEditor() {
    const document = vscode.window.activeTextEditor?.document;
    if (document?.languageId !== "sg") {
        return undefined;
    }
    const lenses = (await vscode.commands.executeCommand("vscode.executeCodeLensProvider", document.uri, 100)) ?? [];
    return lenses.map((lens) => lens.command).find((command) => command?.command === "sg.run")?.arguments?.[0];
}

// The debugger named, or the first of the list that is installed.
function chosen(named) {
    const here = DEBUGGERS.filter((each) => each.only === undefined || each.only === process.platform);
    if (named !== undefined) {
        const one = here.find((each) => each.name === named);
        if (one === undefined) {
            return { error: `SG: "debugger" is one of ${here.map((each) => `"${each.name}"`).join(", ")} on this system, not ${JSON.stringify(named)}.` };
        }
        if (!vscode.extensions.getExtension(one.extension)) {
            return { error: `SG: the debugger ${one.title} (${one.extension}) is not installed.` };
        }
        return one.name;
    }
    const first = here.find((each) => vscode.extensions.getExtension(each.extension));
    return first?.name ?? { error: `SG: no debugger for C is installed; install one of ${here.map((each) => `${each.title} (${each.extension})`).join(", ")}.` };
}

// `sg build` in a task of the editor, whose terminal shows what it says; its exit code, or
// undefined when the task was not run.
async function build(command, folder, program, out, test) {
    const words = ["build", program, "-o", out];
    if (test !== undefined) {
        words.push("--test", "--only", test);
    }
    const cwd = fs.statSync(program, { throwIfNoEntry: false })?.isDirectory() ? program : path.dirname(program);
    const task = new vscode.Task({ type: "sg" }, folder ?? vscode.TaskScope.Workspace, `build ${path.basename(program)}`, "sg", new vscode.ProcessExecution(command, words, { cwd }));
    task.presentationOptions = { reveal: vscode.TaskRevealKind.Silent, panel: vscode.TaskPanelKind.Dedicated, clear: true };
    let started;
    try {
        started = await vscode.tasks.executeTask(task);
    } catch (error) {
        vscode.window.showErrorMessage(`SG: \`${command} build\` did not start (${error.message}).`);
        return undefined;
    }
    return new Promise((resolve) => {
        const ended = vscode.tasks.onDidEndTaskProcess((event) => {
            if (event.execution === started) {
                ended.dispose();
                resolve(event.exitCode ?? 1);
            }
        });
    });
}

// The file of the program `sg build -o out` writes: on Windows `.exe` is added to a name with
// no extension.
function executable(out) {
    return process.platform === "win32" && path.extname(out) === "" ? `${out}.exe` : out;
}

// The file of formatters for that debugger: in the folder `sg.debugFormatters` names, else in
// `interpreter/src/debug` of the repository `sg` was built in (`target/release/sg`). Not found, the
// program is debugged with the values as the C has them, and that is said once.
async function formattersFile(command, debuggerName) {
    const file = FORMATTERS[debuggerName];
    const configured = vscode.workspace.getConfiguration("sg").get("debugFormatters");
    const folders = [];
    if (typeof configured === "string" && configured.trim() !== "") {
        folders.push(configured.trim());
    } else {
        const sg = found(command);
        if (sg !== undefined) {
            folders.push(path.join(path.dirname(sg), "..", "..", "src", "debug"));
        }
    }
    const there = folders.map((folder) => path.join(folder, file)).find((each) => fs.existsSync(each));
    if (there === undefined && !said) {
        said = true;
        vscode.window.showInformationMessage(`SG: ${file} was not found, so the debugger shows the values as the C has them; "sg.debugFormatters" names the folder that holds it (interpreter/src/debug of the repository).`);
    }
    return there;
}

// The path of the program `command` names, its links followed: itself when it has a folder in
// it, else the first of that name on the PATH.
function found(command) {
    const candidates = [];
    if (command.includes("/") || command.includes("\\")) {
        candidates.push(command);
    } else {
        const endings = process.platform === "win32" ? (process.env.PATHEXT ?? ".EXE").split(";").filter(Boolean) : [""];
        for (const folder of (process.env.PATH ?? "").split(path.delimiter).filter(Boolean)) {
            for (const ending of endings) {
                candidates.push(path.join(folder, command + ending));
            }
        }
    }
    for (const each of candidates) {
        try {
            if (fs.statSync(each).isFile()) {
                return fs.realpathSync(each);
            }
        } catch {
            // Not there; the next one.
        }
    }
    return undefined;
}

// The configuration of the debugger itself.
function launch(debuggerName, { name, program, args, cwd, env, formatters }) {
    const common = { name, request: "launch", program, args, cwd };
    if (debuggerName === "gdb") {
        const setupCommands = [{ text: "-enable-pretty-printing", ignoreFailures: true }];
        if (formatters !== undefined) {
            setupCommands.push({ text: `source ${formatters}` });
        }
        const environment = Object.entries(env ?? {}).map(([key, value]) => ({ name: key, value: String(value) }));
        return { ...common, type: "cppdbg", MIMode: "gdb", setupCommands, environment };
    }
    const initCommands = formatters !== undefined ? [`command script import ${JSON.stringify(formatters)}`] : [];
    const type = debuggerName === "codelldb" ? "lldb" : "lldb-dap";
    const configuration = { ...common, type, initCommands };
    if (env !== undefined) {
        configuration.env = debuggerName === "codelldb" ? env : Object.entries(env).map(([key, value]) => `${key}=${value}`);
    }
    return configuration;
}

module.exports = { register, withDebugLenses };
