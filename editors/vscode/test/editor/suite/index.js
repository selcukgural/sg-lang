// What `run.mjs` runs inside VS Code. Each check asks the editor through its own commands (the
// ones a person's clicks and keys reach), so what is tested is the whole way: VS Code, the
// extension, the client, `sg lsp`. Each prints `ok` or `FAILED` with what it found; the first
// failure ends the run with code 1. Nothing here waits for ever: each check has its time.
"use strict";

const assert = require("node:assert/strict");
const path = require("node:path");
const vscode = require("vscode");

const workspace = process.env.SG_EDITOR_WORKSPACE;
const sums = path.join(workspace, "sums", "main.sg");
const area = path.join(workspace, "sums", "geometry", "area.sg");
const broken = path.join(workspace, "broken", "main.sg");
const layout = path.join(workspace, "broken", "sg.format");

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

// Asks `ask` again until `holds` says yes of what it gives, for at most `ms`: the server answers
// a request from the newest check, and the first check of a program takes a moment.
async function until(what, ask, holds, ms = 20000) {
    const end = Date.now() + ms;
    let last;
    for (;;) {
        try {
            last = await ask();
            if (holds(last)) {
                return last;
            }
        } catch (error) {
            last = error;
        }
        if (Date.now() > end) {
            throw new Error(`${what}: not so after ${ms} ms; last: ${show(last)}`);
        }
        await sleep(200);
    }
}

function show(value) {
    try {
        return JSON.stringify(value, (key, each) => (each instanceof vscode.Uri ? each.fsPath : each)).slice(0, 2000);
    } catch {
        return String(value);
    }
}

// The place of the `nth` `needle` in a document (0 first), `offset` characters into it.
function at(document, needle, offset = 0, nth = 0) {
    const text = document.getText();
    let index = -1;
    for (let count = 0; count <= nth; count++) {
        index = text.indexOf(needle, index + 1);
        assert.notEqual(index, -1, `\`${needle}\` (${nth}) is not in ${document.uri.fsPath}`);
    }
    return document.positionAt(index + offset);
}

const line = (location) => (location.range ?? location.targetRange ?? location.targetSelectionRange).start.line;
const uriOf = (location) => (location.uri ?? location.targetUri).fsPath;

async function open(file) {
    const document = await vscode.workspace.openTextDocument(file);
    await vscode.window.showTextDocument(document, { preview: false });
    return document;
}

// Runs the command of a lens and waits for the task it starts to end; its exit code.
async function ranBy(lens, ms = 120000) {
    let ended;
    const done = new Promise((resolve) => {
        ended = vscode.tasks.onDidEndTaskProcess((event) => resolve(event.exitCode));
    });
    try {
        await vscode.commands.executeCommand(lens.command.command, ...(lens.command.arguments ?? []));
        return await Promise.race([done, sleep(ms).then(() => { throw new Error(`${lens.command.title}: its task did not end in ${ms} ms`); })]);
    } finally {
        ended.dispose();
    }
}

const checks = [];
const check = (name, body) => checks.push({ name, body });

check("the server starts and reports the error of a file", async () => {
    const document = await open(broken);
    const found = await until("an error on line 2 of broken/main.sg", () => vscode.languages.getDiagnostics(document.uri), (all) => all.some((each) => each.severity === vscode.DiagnosticSeverity.Error && each.range.start.line === 1 && each.message.includes("toUpperCase")), 60000);
    return `${found.length} diagnostic(s): ${found[0].message}`;
});

check("the fix of the error is offered and mends the file", async () => {
    const document = await open(broken);
    const range = new vscode.Range(at(document, "toUpperCase"), at(document, "toUpperCase", 11));
    const actions = await until("a quick fix", () => vscode.commands.executeCommand("vscode.executeCodeActionProvider", document.uri, range, vscode.CodeActionKind.QuickFix.value, 10), (all) => all?.some((each) => each.edit));
    const fix = actions.find((each) => each.edit);
    assert.ok(await vscode.workspace.applyEdit(fix.edit));
    assert.match(document.getText(), /"abc"\.toUpper\(\)/);
    await until("no error once mended", () => vscode.languages.getDiagnostics(document.uri), (all) => !all.some((each) => each.severity === vscode.DiagnosticSeverity.Error));
    return `"${fix.title}"`;
});

check("a file is laid out as sg fmt lays it out", async () => {
    const document = await open(broken);
    const edit = new vscode.WorkspaceEdit();
    edit.insert(document.uri, at(document, "print"), "     ");
    assert.ok(await vscode.workspace.applyEdit(edit));
    const edits = await until("edits of layout", () => vscode.commands.executeCommand("vscode.executeFormatDocumentProvider", document.uri, { tabSize: 4, insertSpaces: true }), (all) => all?.length > 0);
    const apply = new vscode.WorkspaceEdit();
    apply.set(document.uri, edits);
    assert.ok(await vscode.workspace.applyEdit(apply));
    assert.equal(document.getText(), 'void main() {\n    print("abc".toUpper())\n}\n');
    await document.save();
    return `${edits.length} edit(s)`;
});

check("a setting of sg.format it does not know is said", async () => {
    const document = await open(layout);
    assert.equal(document.languageId, "sg-format");
    const found = await until("a warning on sg.format", () => vscode.languages.getDiagnostics(document.uri), (all) => all.some((each) => each.message.includes("no-such-setting")));
    return found[0].message.slice(0, 60);
});

check("hover names a function", async () => {
    const document = await open(sums);
    const hovers = await until("a hover", () => vscode.commands.executeCommand("vscode.executeHoverProvider", document.uri, at(document, "sum(read xs) +", 1)), (all) => all?.length > 0);
    const text = hovers.flatMap((each) => each.contents).map((each) => each.value ?? String(each)).join("\n");
    assert.match(text, /int sum\(read List<int> xs\)/);
    return text.split("\n").find((each) => each.includes("sum("));
});

check("definition, declaration and type definition", async () => {
    const document = await open(sums);
    const call = at(document, "sum(read xs) +", 1);
    const definition = await until("a definition", () => vscode.commands.executeCommand("vscode.executeDefinitionProvider", document.uri, call), (all) => all?.length > 0);
    assert.equal(line(definition[0]), 5);
    const declaration = await vscode.commands.executeCommand("vscode.executeDeclarationProvider", document.uri, call);
    assert.equal(line(declaration[0]), 5);
    const type = await vscode.commands.executeCommand("vscode.executeTypeDefinitionProvider", document.uri, at(document, "corner.x", 1));
    assert.equal(line(type[0]), 0);
    const across = await vscode.commands.executeCommand("vscode.executeDefinitionProvider", document.uri, at(document, "area(2, 3)", 1));
    assert.equal(uriOf(across[0]), area);
    return "sum -> line 6, corner -> Point, geometry.area -> geometry/area.sg";
});

check("implementation of a built-in interface", async () => {
    const document = await open(sums);
    const found = await until("an implementation", () => vscode.commands.executeCommand("vscode.executeImplementationProvider", document.uri, at(document, "ICopyable", 1)), (all) => all?.length > 0);
    assert.equal(line(found[0]), 0);
    return `${found.length} place(s)`;
});

check("references, highlights and rename", async () => {
    const document = await open(sums);
    const name = at(document, "sum(read List", 1);
    const references = await until("references", () => vscode.commands.executeCommand("vscode.executeReferenceProvider", document.uri, name), (all) => all?.length >= 3);
    const highlights = await vscode.commands.executeCommand("vscode.executeDocumentHighlights", document.uri, at(document, "total", 1));
    assert.equal(highlights.length, 3);
    const prepared = await vscode.commands.executeCommand("vscode.prepareRename", document.uri, name);
    assert.ok(prepared);
    const rename = await vscode.commands.executeCommand("vscode.executeDocumentRenameProvider", document.uri, name, "addUp");
    const edits = rename.get(document.uri);
    assert.equal(edits.length, references.length);
    assert.ok(edits.every((each) => each.newText === "addUp"));
    return `${references.length} references, ${highlights.length} highlights of total, rename edits ${edits.length}`;
});

check("completion after a dot and help with a call", async () => {
    const document = await open(sums);
    const list = await until("completion", () => vscode.commands.executeCommand("vscode.executeCompletionItemProvider", document.uri, at(document, "corner.x", 7)), (all) => all?.items?.length > 0);
    const labels = list.items.map((each) => (typeof each.label === "string" ? each.label : each.label.label));
    assert.ok(labels.includes("x") && labels.includes("y"), labels.join(" "));
    const help = await until("signature help", () => vscode.commands.executeCommand("vscode.executeSignatureHelpProvider", document.uri, at(document, "area(2, 3)", 5)), (each) => each?.signatures?.length > 0);
    assert.match(help.signatures[0].label, /area\(int width, int height\)/);
    return `${labels.length} items; ${help.signatures[0].label}`;
});

check("hints, colours, folding and symbols", async () => {
    const document = await open(sums);
    const whole = new vscode.Range(0, 0, document.lineCount, 0);
    const hints = await until("inlay hints", () => vscode.commands.executeCommand("vscode.executeInlayHintProvider", document.uri, whole), (all) => all?.length > 0);
    const labels = hints.map((each) => (typeof each.label === "string" ? each.label : each.label.map((part) => part.value).join("")));
    const tokens = await until("semantic tokens", () => vscode.commands.executeCommand("vscode.provideDocumentSemanticTokens", document.uri), (each) => each?.data?.length > 0);
    const folds = await vscode.commands.executeCommand("vscode.executeFoldingRangeProvider", document.uri);
    assert.ok(folds.length >= 4);
    const symbols = await vscode.commands.executeCommand("vscode.executeDocumentSymbolProvider", document.uri);
    const names = symbols.map((each) => each.name);
    for (const name of ["Point", "sum", "main"]) {
        assert.ok(names.includes(name), names.join(" "));
    }
    const everywhere = await until("workspace symbols", () => vscode.commands.executeCommand("vscode.executeWorkspaceSymbolProvider", "area"), (all) => all?.some((each) => each.location.uri.fsPath === area));
    return `hints ${labels.join(" ")}; ${tokens.data.length / 5} tokens; ${folds.length} folds; ${names.length} symbols; area found among ${everywhere.length}`;
});

check("the lenses, and what Run and Run test run", async () => {
    const document = await open(sums);
    const lenses = await until("lenses", () => vscode.commands.executeCommand("vscode.executeCodeLensProvider", document.uri, 100), (all) => all?.some((each) => each.command?.title === "▶ Run"));
    const titles = lenses.map((each) => each.command?.title);
    for (const title of ["▶ Run", "▶ Run all tests", "▶ Run test", "Debug", "Debug test"]) {
        assert.ok(titles.includes(title), titles.join(" | "));
    }
    // "Debug" beside each "▶ Run", "Debug test" beside each "▶ Run test", none beside "▶ Run all
    // tests" (choices 2578, 2581); each given what the lens beside it runs.
    const count = (title) => titles.filter((each) => each === title).length;
    assert.equal(count("Debug"), count("▶ Run"));
    assert.equal(count("Debug test"), count("▶ Run test"));
    for (const [index, lens] of lenses.entries()) {
        if (lens.command?.command === "sg.debug") {
            assert.deepEqual(lens.command.arguments, lenses[index - 1].command.arguments, show(lens));
            assert.ok(lens.range.isEqual(lenses[index - 1].range), show(lens));
        }
    }
    assert.ok(titles.some((each) => /^\d+ references?$/.test(each)), titles.join(" | "));
    const run = await ranBy(lenses.find((each) => each.command.title === "▶ Run"));
    assert.equal(run, 0);
    const one = await ranBy(lenses.find((each) => each.command.title === "▶ Run test"));
    assert.equal(one, 0);
    const all = await ranBy(lenses.find((each) => each.command.title === "▶ Run all tests"));
    assert.equal(all, 0);
    const references = lenses.find((each) => /references?$/.test(each.command.title));
    await vscode.commands.executeCommand(references.command.command, ...references.command.arguments);
    return titles.join(" | ");
});

check("calls in and out", async () => {
    const document = await open(sums);
    const items = await until("a call hierarchy item", () => vscode.commands.executeCommand("vscode.prepareCallHierarchy", document.uri, at(document, "sum(read List", 1)), (all) => all?.length > 0);
    const incoming = await vscode.commands.executeCommand("vscode.provideIncomingCalls", items[0]);
    const callers = incoming.map((each) => each.from.name);
    assert.ok(callers.includes("main"), callers.join(" "));
    const main = await vscode.commands.executeCommand("vscode.prepareCallHierarchy", document.uri, at(document, "main()", 1));
    const outgoing = await vscode.commands.executeCommand("vscode.provideOutgoingCalls", main[0]);
    const called = outgoing.map((each) => each.to.name);
    assert.ok(called.includes("sum"), called.join(" "));
    return `sum is called by ${callers.join(", ")}; main calls ${called.join(", ")}`;
});

// What a debugger says: every message of every session, kept so a check can wait for one.
const said = [];
vscode.debug.registerDebugAdapterTrackerFactory("*", {
    createDebugAdapterTracker(session) {
        return { onDidSendMessage: (message) => said.push({ session, message }) };
    },
});

function event(name, after, ms = 120000) {
    return until(`the debugger's event "${name}"`, () => said.slice(after).find((each) => each.message.type === "event" && each.message.event === name), Boolean, ms);
}

// The lens of that title above the `nth` (0 first) of its kind in a file.
async function lensOf(file, title, nth = 0) {
    const document = await open(file);
    const lenses = await until(`the lens "${title}"`, () => vscode.commands.executeCommand("vscode.executeCodeLensProvider", document.uri, 100), (all) => all?.filter((each) => each.command?.title === title).length > nth);
    return lenses.filter((each) => each.command?.title === title)[nth];
}

// Starts the configuration of `.vscode/launch.json` of that name (the extension builds the program
// first), or what `start` starts, and waits until the program stops; the session and the frames
// of the stopped thread.
async function stopped(name, start) {
    const from = said.length;
    const folder = vscode.workspace.workspaceFolders[0];
    assert.ok(await (start ? start() : vscode.debug.startDebugging(folder, name)), `${name} did not start`);
    const stop = await event("stopped", from);
    const session = stop.session;
    const threadId = stop.message.body.threadId ?? (await session.customRequest("threads")).threads[0].id;
    const trace = await session.customRequest("stackTrace", { threadId, startFrame: 0, levels: 20 });
    return { session, threadId, frames: trace.stackFrames, reason: stop.message.body.reason };
}

// The variables of a frame, each with its children one level down, as the Variables view shows
// them when it is opened.
async function variables(session, frameId) {
    const { scopes } = await session.customRequest("scopes", { frameId });
    const all = [];
    for (const scope of scopes.slice(0, 2)) {
        const { variables: found } = await session.customRequest("variables", { variablesReference: scope.variablesReference });
        for (const each of found) {
            const children = each.variablesReference > 0 ? (await session.customRequest("variables", { variablesReference: each.variablesReference })).variables : [];
            all.push({ name: each.name, value: each.value, children: children.map((child) => `${child.name}=${child.value}`) });
        }
    }
    return all;
}

async function ended(session, ms = 60000) {
    let done;
    const over = new Promise((resolve) => {
        done = vscode.debug.onDidTerminateDebugSession((each) => each.id === session.id && resolve());
    });
    try {
        await Promise.race([over, sleep(ms).then(() => { throw new Error(`the session did not end in ${ms} ms`); })]);
    } finally {
        done.dispose();
    }
}

const DEBUGGERS = [
    { extension: "vadimcn.vscode-lldb", name: "CodeLLDB" },
    { extension: "llvm-vs-code-extensions.lldb-dap", name: "lldb-dap" },
];

if (process.env.SG_EDITOR_DEBUG) {
    check("a breakpoint is set on a line of a .sg file", async () => {
        vscode.debug.removeBreakpoints(vscode.debug.breakpoints);
        const document = await open(sums);
        const editor = vscode.window.activeTextEditor;
        const where = at(document, "print(sum");
        editor.selection = new vscode.Selection(where, where);
        await vscode.commands.executeCommand("editor.debug.action.toggleBreakpoint");
        const set = await until("a breakpoint in main.sg", () => vscode.debug.breakpoints, (all) => all.some((each) => each.location?.uri.fsPath === sums && each.location.range.start.line === where.line), 5000);
        return `line ${where.line + 1}, ${set.length} breakpoint(s)`;
    });
    for (const debugger_ of DEBUGGERS) {
        check(`${debugger_.name}: stops on the line and shows the values as SG writes them`, async () => {
            assert.ok(vscode.extensions.getExtension(debugger_.extension), `${debugger_.extension} is not installed`);
            const { session, threadId, frames, reason } = await stopped(`sums (${debugger_.name})`);
            try {
                const top = frames[0];
                assert.equal(path.basename(top.source?.path ?? ""), "main.sg", show(top));
                assert.equal(top.line, 18, show(top));
                const values = await variables(session, top.id);
                // The temporaries of the line's C are not among them (choice 2575).
                assert.ok(!values.some((each) => /^sg_t\d/.test(each.name)), show(values));
                const list = values.find((each) => /^v_xs/.test(each.name));
                const point = values.find((each) => /^v_corner/.test(each.name));
                assert.ok(list && point, show(values));
                assert.match(`${list.value} ${list.children.join(" ")}`, /len=2/, show(list));
                assert.ok(list.children.some((each) => /=3$/.test(each)) && list.children.some((each) => /=4$/.test(each)), show(list));
                assert.ok(point.children.includes("x=1") && point.children.includes("y=2"), show(point));
                // The line is stopped on once: the program runs on to its end (2575).
                await session.customRequest("continue", { threadId });
                await ended(session);
                return `${reason} at ${top.name} main.sg:${top.line}; ${list.name} = ${list.value} [${list.children.join(", ")}]; ${point.name} = [${point.children.join(", ")}]`;
            } finally {
                await vscode.debug.stopDebugging(session).catch(() => {});
            }
        });
        check(`${debugger_.name}: stops where a program panics`, async () => {
            const { session, frames } = await stopped(`panics (${debugger_.name})`);
            try {
                const ours = frames.find((each) => path.basename(each.source?.path ?? "") === "main.sg");
                assert.ok(ours, show(frames.map((each) => each.name)));
                assert.equal(ours.line, 2, show(ours));
                return `${frames[0].name}; first frame of SG: ${ours.name} main.sg:${ours.line}`;
            } finally {
                await vscode.debug.stopDebugging(session).catch(() => {});
            }
        });
    }
    check("the lens Debug builds the program and stops on the line, in the first debugger installed", async () => {
        const lens = await lensOf(sums, "Debug");
        const { session, threadId, frames } = await stopped("Debug", () => vscode.commands.executeCommand(lens.command.command, ...lens.command.arguments));
        try {
            assert.equal(session.type, "lldb", "CodeLLDB comes first");
            assert.equal(path.basename(frames[0].source?.path ?? ""), "main.sg", show(frames[0]));
            assert.equal(frames[0].line, 18, show(frames[0]));
            // Built in a folder of the extension, not beside the files of the program.
            assert.ok(!require("node:fs").existsSync(path.join(workspace, "sums", "sums")), "a program was written beside the files");
            await session.customRequest("continue", { threadId });
            await ended(session);
            return `${session.name}: ${session.configuration.program}`;
        } finally {
            await vscode.debug.stopDebugging(session).catch(() => {});
        }
    });
    check("the lens Debug test stops in the test, which runs alone and passes", async () => {
        const document = await open(sums);
        const where = at(document, "assert(sum(read xs) == 3)");
        vscode.debug.addBreakpoints([new vscode.SourceBreakpoint(new vscode.Location(document.uri, where))]);
        const lens = (await vscode.commands.executeCommand("vscode.executeCodeLensProvider", document.uri, 100)).find((each) => each.command?.title === "Debug test" && each.command.arguments[0].test === "sums two");
        assert.ok(lens, "no lens Debug test above `sums two`");
        const from = said.length;
        const { session, threadId, frames } = await stopped("Debug test", () => vscode.commands.executeCommand(lens.command.command, ...lens.command.arguments));
        try {
            assert.equal(path.basename(frames[0].source?.path ?? ""), "main.sg", show(frames[0]));
            assert.equal(frames[0].line, where.line + 1, show(frames[0]));
            assert.deepEqual(session.configuration.args, ["--only", "0"]);
            await session.customRequest("continue", { threadId });
            await ended(session);
            const exit = said.slice(from).find((each) => each.session.id === session.id && each.message.event === "exited")?.message.body.exitCode;
            assert.equal(exit, 0, "the test did not pass");
            return `${session.name}: stopped on line ${frames[0].line}, ended with ${exit}`;
        } finally {
            vscode.debug.removeBreakpoints(vscode.debug.breakpoints.filter((each) => each.location?.range.start.line === where.line));
            await vscode.debug.stopDebugging(session).catch(() => {});
        }
    });
    check("a test no program has is not debugged", async () => {
        const before = said.length;
        const folder = vscode.workspace.workspaceFolders[0];
        assert.equal(await vscode.debug.startDebugging(folder, "a test no program has"), false);
        await sleep(1000);
        assert.ok(!said.slice(before).some((each) => each.message.event === "initialized"), "a debugger was started");
        return "sg build said so, and no debugger started";
    });
}

async function run() {
    const failed = [];
    for (const { name, body } of checks) {
        const started = Date.now();
        try {
            const said = await Promise.race([body(), sleep(150000).then(() => { throw new Error("did not end in 150 s"); })]);
            console.log(`ok      ${name} (${Date.now() - started} ms)${said ? `: ${said}` : ""}`);
        } catch (error) {
            console.log(`FAILED  ${name} (${Date.now() - started} ms): ${error?.stack ?? error}`);
            failed.push(name);
        }
    }
    console.log(`${checks.length - failed.length} passed, ${failed.length} failed`);
    if (failed.length > 0) {
        throw new Error(`${failed.length} check(s) failed`);
    }
}

module.exports = { run };
