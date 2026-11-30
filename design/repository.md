# The repository

Everything about SG is kept in the open in [one repository](https://github.com/sg-language/sg-lang): the design, the code, the measurements
and the background reading behind them.

## The folders

| Folder | What it holds |
|---|---|
| [design](README.md) | The language itself, on paper, and [every choice made while building it](decisions/README.md), slice by slice |
| [interpreter](../interpreter/README.md) | The code, in Rust: checker, interpreter, C back end, tests, and the programs measured against C; [its documents](../interpreter/docs/README.md) |
| [benchmarks](../benchmarks/README.md) | The measurements: SG against C, Rust and Zig, where it is still slower, and how it is measured |
| [trials](../trials/README.md) | Programs people write (`grep`, `wc`, `jq`, ...) and the modules of the library in SG, Rust and Zig, measured against each other |
| [topics](../topics) | Background: essays on C, Rust, Zig and Go, and on the problem SG sets out to solve |
| [sources](../sources/reading-list.md) | Reading list: books, Hylo, Vale, Rust writings, tools |
| [website](../website/README.md) | This site: plain pages made from Markdown by one script |
| [editors](../editors) | The extension for VS Code, which runs `sg lsp`; the [tree-sitter grammar](../editors/tree-sitter-sg/README.md) of SG, for the editors that read one; and the [extension for Zed](../editors/zed/README.md), which uses both |
| [brand](../brand) | The logo, its icons and how they are made; Pasha, the mascot, and Pasha's badge |

## The design documents

If you read one, read [decisions and open questions](04-decisions-and-open-questions.md):
the idea of the language, the principle every decision follows, and the way to the rest, every decision by
topic with its reason and its cost, what is still open, and what comes next. The others:

| Document | What it holds |
|---|---|
| [Decisions by topic](rules/README.md) | The rules of the language, each with its reason, one page for each part |
| [Example programs](05-examples.md) | Twelve programs written before there was a compiler, and the questions they raised |
| [From Rust to SG](06-rust-to-sg.md) | What a Rust programmer writes and what SG writes for it, with how far each line is built |
| [Syntax draft](02-syntax-draft.md) | The ownership notation, and the earlier drafts that were dropped |
| [Memory model](01-memory-model.md) | The first model (generation-checked pointers), kept for the record; it was dropped |
| [Roadmap](03-roadmap.md) | Where to start when designing a language, the steps and the traps |

## The background essays

Best read in order:

| Essay | What it holds |
|---|---|
| [C and manual memory](../topics/01-c-and-manual-memory.md) | Why memory management was left to the developer |
| [History of Rust ownership](../topics/02-rust-ownership-history.md) | The roots of the idea, why it took 40 years, why C++ could not do it |
| [Zig](../topics/03-zig.md) | Where it stands on safety, how long the move from C takes |
| [Rust syntax and C#](../topics/04-rust-syntax-and-csharp.md) | Where the noise comes from, the "second C++?" question |
| [Go](../topics/05-go.md) | Its philosophy, its weak sides |
| [Safe C attempts](../topics/06-safe-c-attempts.md) | From Cyclone to C3, the layers of pointer safety |
| [Use-after-free](../topics/07-use-after-free.md) | The explicit error idea, why a simple table is not enough |
