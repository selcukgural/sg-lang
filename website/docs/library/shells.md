---
title: Shells and terminals
description: Groups and sessions, a job put in front at the terminal, what became of a program with waitChange, and a program started at a pseudo terminal of its own.
sidebar_position: 9
---

# Shells and terminals

What a shell, a job runner or a terminal emulator needs, beside what [Programs and the system](./process.md) gives
every program: a program started in a group or a session of its own, a job put in front at the `Terminal`, what
became of a program that runs (`ProcessChange`), and a program started at a terminal made for it. Most programs
need none of it. All of it is written in SG in the module `std`.

## On `Command`, `Process` and `Pipeline`

| Signature | What it does |
|---|---|
| **`Command`** | |
| `void newGroup(ref this)` | It starts in a group of its own, which the programs it starts join |
| `void newSession(ref this)` | It starts in a session of its own, with no terminal, as a daemon; in a group of its own too |
| `void foreground(ref this)` | A group of its own, put in front at the terminal of this program before it runs |
| `void terminal(ref this, int rows, int columns)` | It starts at a terminal made for it, of that size; only `start` starts it |
| **`Process`** | |
| `StreamReader? takeTerminalReader(ref this)`, `StreamWriter? takeTerminalWriter(ref this)` | What it shows at the terminal made for it, and its keys, once |
| `Result<void, IoError> resizeTerminal(read this, int rows, int columns)` | Another size for that terminal; nothing once it has ended |
| `int? groupId(read this)` | The number of its group when it was started in one of its own; `null` in the group of this program |
| `void signalGroup(read this, Signal signal)`, `void killGroup(read this)` | A signal, or the signal 9, to every program of its group |
| `Result<ProcessChange, IoError> waitChange(ref this)` | Waits until it is paused, goes on or ends |
| `Result<ProcessChange?, IoError> tryWaitChange(ref this)` | The same without waiting: `null` when nothing changed |
| `Result<ProcessChange, IoError> waitChangeAsync(ref this, read CancellationToken token)` | The same, async; a cancel ends only the wait |
| **`Pipeline`** | |
| `void newGroup(ref this)` | Every program in one new group, made by the first: the job of a shell |
| `void foreground(ref this)` | That group, put in front at the terminal before the first program runs |

## Jobs and the terminal

A shell starts each job in a group of programs of its own: Ctrl-C and Ctrl-Z at the terminal reach only the group
in front there, and a job is stopped as one. `newGroup` starts a program at the head of a new group, which the
programs it starts join, and `Pipeline.newGroup` puts every program of a pipeline in one. `signalGroup` and
`killGroup` reach the whole group, and a `Process` of a group that is not waited for stops the whole group, not
only its first program. `signalGroup`, `killGroup` and `Terminal.giveTo` of a program not started in a group of
its own are a panic: its group is that of this program. `newSession` starts a program in a session of its own,
with no terminal, so that a terminal that closes sends it nothing; with `detach`, it outlives its terminal.

`waitChange` gives what became of a program, as a shell sees its jobs: a `ProcessChange`, which is
`Stopped(int number)` (`was paused by signal 20`; Ctrl-Z is 20 on Linux and 18 on macOS), `Continued`
(`went on`) or `Ended(ExitStatus status)`. Once the end was seen, the program has been waited for, as after
`tryWait`. `waitChangeAsync` listens for `Signal.Child` while it waits. A paused program gets `terminate` only
once it goes on: send `Signal.Continue` after it, as `kill` does at a shell for a job.

| Signature | What it does |
|---|---|
| `Result<void, IoError> Terminal.giveTo(read Process process)` | Puts the group of the program in front at the terminal of this one, as `fg` does |
| `Result<void, IoError> Terminal.takeBack()` | Puts this program in front again |

`foreground` puts the group of a program in front before it runs a single step, so it never reads the terminal
from behind and is paused for it; on Linux and macOS that one way starts the program with `fork` and `exec`.
`run`, `output` and `status` of one put in front put this program in front again once it has ended; after `start`
that is the work of the caller. Both calls of `Terminal` may be made while this program is not in front. No
terminal is `IoError.NotATerminal`, and a group with no program left is `NotFound`.

```sg
Result<void, IoError> main() {
    var command = Command("sh")
    command.args(read List<string> { "-c", "sleep 30 & sleep 30" })
    command.newGroup()
    var job = try command.start()
    print((job.groupId() ?? 0) == job.id())
    job.signalGroup(Signal.TerminalStop)
    var paused = try job.waitChange()
    print(paused is Stopped(_))
    job.signalGroup(Signal.Continue)
    print(try job.waitChange())
    job.killGroup()
    print(try job.waitChange())
    print(try job.wait())
    return Ok()
}
```

On Linux and macOS it prints, the `sleep` the shell started in the background stopped with it:

```text
true
true
went on
was stopped by signal 9
was stopped by signal 9
```

A shell runs a job in front, and when Ctrl-Z pauses it, takes the terminal back; `fg` gives it to the job again
and lets it go on. This one needs a terminal, so it is not run here:

```sg nocheck
Result<void, IoError> main() {
    var editor = Command("vi")
    editor.foreground()
    var job = try editor.start()
    while true {
        match try job.waitChange() {
            Stopped(_) => {
                try Terminal.takeBack()
                print("paused; going on")      // a shell would read `fg` here
                try Terminal.giveTo(read job)
                job.signalGroup(Signal.Continue)
            }
            Continued => {}
            Ended(status) => {
                try Terminal.takeBack()
                print(status)
                break
            }
        }
    }
    _ = try job.wait()
    return Ok()
}
```

A console of Windows has no group in front: there `foreground` only makes the group, and both calls of
`Terminal` do nothing. Windows pauses no program, so `waitChange` sees only the end; a group is made with
`CREATE_NEW_PROCESS_GROUP`, to which only `Interrupt` can be sent (as Ctrl-Break), so another signal and
`killGroup` reach the first program only, and each program of a pipeline gets a group of its own; `newSession`
starts a program without a console (`DETACHED_PROCESS`).

## A terminal of its own

`terminal(rows, columns)` starts a program at a terminal made for it, a pseudo terminal, as if it ran in a terminal
window: it sees a terminal (`isTerminal`, `Terminal.size`), colours its output, asks questions and may make the
terminal raw, as an editor does. Its input, output and standard error go there, but for those sent elsewhere
(`pipeError`, `outputTo` and the others). `takeTerminalReader` reads what it shows, as the terminal turns it: a
`"\n"` comes as `"\r\n"`, and what was typed comes back unless the program turned that off. `takeTerminalWriter`
types into it: `"\r"` is Enter, the byte 3 is Ctrl-C (`Signal.Interrupt` to it, since it is in a session of its
own whose terminal this is), the byte 4 Ctrl-D (the end of its input, at the start of a line). The reader ends once
the program, and the programs it started that still hold the terminal, have ended. What it showed is kept until it
is read, even once it has ended, so the reader may be read after `wait`. A terminal holds little: read what the
program shows while it runs, or it waits for the reader. Only `start` starts such a program: `run`,
`output` and `status` are a panic, since no one would read its terminal, and so are `foreground` and a `Pipeline`
with it. Rows or columns outside 1 to 65535 are `InvalidInput`.

```sg
Command shell(read string script) {
    if OperatingSystem.isWindows() {
        var cmd = Command("cmd")
        cmd.arg("/c")
        cmd.arg(script)
        return cmd
    }
    var sh = Command("sh")
    sh.arg("-c")
    sh.arg(script)
    return sh
}

Result<void, IoError> main() {
    var command = shell("read name; echo hello $name")
    command.terminal(24, 80)
    var program = try command.start()
    var screen = program.takeTerminalReader() ?? panic("asked for with terminal")
    var keys = program.takeTerminalWriter() ?? panic("asked for with terminal")
    try keys.write("Ada\r")
    try keys.flush()
    var shown = try screen.readText()
    print(shown.replaceAll("\r", ""))
    print(try program.wait())
    _ = keys.close()
    return Ok()
}
```

On Linux and macOS it prints what the terminal showed, the name typed and the answer:

```text
Ada
hello Ada

exited with code 0
```

On Windows the terminal is a pseudo console (ConPTY, Windows 10 1809 and later), which writes sequences of its own
among what the program wrote and draws its whole screen again at another size. It takes all three streams or none: a
stream sent elsewhere as well is `InvalidInput`. It is closed when the program ends; closing its writer ends the
program. A console tells a program of a new size among the events of its input, not as a signal, so there
`Signal.WindowChange` does not come, though `Terminal.size` says the new size; Ctrl-D is no end of input.

