---
title: The network
description: TcpListener and TcpStream, UnixListener and UnixStream for sockets of the machine, UdpSocket for datagrams, and SocketAddress.
sidebar_position: 12
---

# The network

`TcpListener` takes connections at a port and `TcpStream` is one connection, which receives and sends bytes.
`UnixListener` and `UnixStream` are the same at a path of the machine, for a server that nothing reaches over
the network. `UdpSocket` sends and receives datagrams, each a message of its own, and `SocketAddress` is where a
socket is. The four types of a connection are built into the language; `UdpSocket`, `Received` and
`SocketAddress` are written in SG in the module `std`.

A socket has no `close`: it is closed where it ends, as a file is. Each call gives a `Result` with an `IoError`;
those of the network are `ConnectionRefused`, `ConnectionReset`, `AddressInUse`, `AddressNotAvailable`,
`HostNotFound`, `MessageTooLong` and `LineTooLong` (see [`IoError`](./files.md#ioerror)). Nothing is kept in a
buffer of the program's: a `send` gives all its bytes to the system before it returns.

## `TcpListener`

| Signature | What it does |
|---|---|
| `Result<TcpListener, IoError> TcpListener.bind(read string address)` | Listens at `host:port`: a number (`"127.0.0.1:8080"`, `"[::1]:8080"`), `localhost`, or no host (`":8080"`) for every address of the machine; port 0 lets the system choose |
| `Result<TcpStream, IoError> accept(read this)` | Waits for the next connection and gives it |
| `int port(read this)` | The port it listens at, the one the system chose for port 0 |
| `acceptAsync(read this)` | In an async function, awaited: what `accept` gives, with a token that may come last |

A listener is reached through `read`, so several tasks take connections from one `shared` listener. `bind` looks
no name up, so it never waits and has no async version; a name, or a text that is not `host:port`, is
`HostNotFound`. `[::]:8080` takes the connections of v4 too, on every system, and gives such a peer as
`127.0.0.1:port`.

## `TcpStream`

| Signature | What it does |
|---|---|
| `Result<TcpStream, IoError> TcpStream.connect(read string address)` | Connects to `host:port`; a name is looked up and each of its addresses tried in turn |
| `Result<nint, IoError> receive(ref this, ref byte[] buffer)` | What has come, at most what the buffer holds: how many bytes, 0 once the other side has closed its sending |
| `Result<void, IoError> send(read this, read byte[] bytes)` | Sends all the bytes |
| `Result<void, IoError> sendPieces(read this, read List<read byte[]> pieces)` | Sends the pieces one after another, in as few calls of the system as it can (`writev`) |
| `StreamReader reader(read this)`, `reader(read this, nint limit)` | A reader of what comes, with a block of its own: `readLine`, `lines()`, `readText` and the rest of a [`StreamReader`](./files.md#streamreader) |
| `Result<void, IoError> closeSending(read this)` | Closes the side that sends: the other side reads the end, and this one still receives |
| `Result<void, IoError> setNoDelay(read this, bool on)` | Whether a small send goes out at once (`TCP_NODELAY`), as on every connection when it is made; `false` asks for Nagle's wait |
| `Result<void, IoError> setKeepAlive(read this, Duration? idle)` | After `idle` with no byte either way, the system asks whether the other side is still there, and again as often; `null` turns it off |
| `SocketAddress localAddress(read this)` | The address of this side |
| `Result<SocketAddress, IoError> remoteAddress(read this)` | The address of the other side; `ConnectionReset` once it has broken the connection off |

In an async function, awaited, each with a token that may come last:

| Signature | What it does |
|---|---|
| `TcpStream.connectAsync(read string address)` | What `connect` gives |
| `receiveAsync(ref this, ref byte[] buffer)`, `sendAsync(read this, read byte[] bytes)`, `sendPiecesAsync(read this, read List<read byte[]> pieces)` | What `receive`, `send` and `sendPieces` give |

A stream receives through `ref`, since what comes is taken from it, and sends through `read`, so that it sends
while its reader borrows it. The reader holds that borrow, so a `receive` while the reader is still used is an
error of the compiler. A line or a text the reader reads that is longer than 64 KB, or than the `limit` given, is
`LineTooLong`, and so is every read after it. Neither `send` nor `reader()` goes through a `shared` stream,
which several tasks may own. A send after `closeSending()` is `ConnectionReset`, as is one after the other side
has gone; a second `closeSending()` does nothing. `setKeepAlive` rounds the time up to whole seconds, and a time
of none is `InvalidInput`. `closeSending`, `setNoDelay`, `setKeepAlive` and the two addresses wait for nothing,
so an async function calls them as they are.

```sg
Result<void, IoError> main() {
    var listener = try TcpListener.bind("127.0.0.1:0")
    var address = $"127.0.0.1:{listener.port()}".toString()
    var client = try TcpStream.connect(read address)
    var server = try listener.accept()
    print(try client.remoteAddress() == server.localAddress())
    try client.send("ping\n".asBytes())
    try client.send("pong\n".asBytes())
    try client.closeSending()
    var reader = server.reader()
    var line = ""
    while try reader.readLine(ref line) {
        try server.send($"got {line}\n".toString().asBytes())
    }
    try server.closeSending()
    var buffer = byte[64](0)
    nint got = 0
    while true {
        var n = try client.receive(ref buffer[got..])
        if n == 0 {
            break
        }
        got += n
    }
    print(string.fromUtf8(buffer[..got]) ?? "not text")
    return Ok()
}
```

It prints:

```text
true
got ping
got pong
```

The connection is made before the listener accepts it: the system keeps it until `accept` takes it. The
client closes its side after two lines, so the server's reader reads the end; the server answers each line and
closes its own side, which the client's `receive` reads as 0.

The same work the async way: each wait gives the thread to another task, and `echo` runs while `run` connects.

```sg
async Result<void, IoError> echo(TcpListener listener) {
    var conn = try await listener.acceptAsync()
    var buffer = byte[64](0)
    while true {
        var n = try await conn.receiveAsync(ref buffer)
        if n == 0 {
            return Ok()
        }
        try await conn.sendAsync(buffer[..n])
    }
}

async Result<void, IoError> run() {
    var listener = try TcpListener.bind("127.0.0.1:0")
    var address = $"127.0.0.1:{listener.port()}".toString()
    var server = echo(listener)
    var conn = try await TcpStream.connectAsync(read address)
    try await conn.sendAsync("echo".asBytes())
    try conn.closeSending()
    var reader = conn.reader()
    print(try await reader.readTextAsync())
    try await server
    return Ok()
}

void main() {
    if run().wait() is Error(e) {
        print($"run: {e}")
    }
}
```

It prints:

```text
echo
```

## `UnixListener`

| Signature | What it does |
|---|---|
| `Result<UnixListener, IoError> UnixListener.bind(read string path)` | Listens at a path of the machine, where it makes the file of the socket |
| `Result<UnixStream, IoError> accept(read this)` | Waits for the next connection and gives it |
| `acceptAsync(read this)` | In an async function, awaited: what `accept` gives, with a token that may come last |

The listener takes its file away where it ends, if it is still the one it made, so the path can be bound
again; a file there already is `AddressInUse`. A path longer than the system's address holds (103 bytes on
macOS, 107 on Linux and Windows) is `TooLong`. Windows has these sockets since Windows 10 1803.

## `UnixStream`

| Signature | What it does |
|---|---|
| `Result<UnixStream, IoError> UnixStream.connect(read string path)` | Connects to the path a `UnixListener` listens at |
| `Result<nint, IoError> receive(ref this, ref byte[] buffer)` | What has come, as for a `TcpStream` |
| `Result<void, IoError> send(read this, read byte[] bytes)` | Sends all the bytes |
| `Result<void, IoError> sendPieces(read this, read List<read byte[]> pieces)` | Sends the pieces one after another |
| `StreamReader reader(read this)`, `reader(read this, nint limit)` | A reader of what comes |
| `Result<void, IoError> closeSending(read this)` | Closes the side that sends |
| `UnixStream.connectAsync(read string path)` | In an async function, awaited: what `connect` gives |
| `receiveAsync(ref this, ref byte[] buffer)`, `sendAsync(read this, read byte[] bytes)`, `sendPiecesAsync(read this, read List<read byte[]> pieces)` | In an async function, awaited: what `receive`, `send` and `sendPieces` give |

A `UnixStream` is received from and sent on as a [`TcpStream`](#tcpstream) is, but has no address of the
network and no option of TCP. A connect never waits for room: a full listener, and a file that is not a socket,
refuse at once, and a path where nothing is is `NotFound`.

```sg
Result<void, IoError> talk(read string path) {
    var listener = try UnixListener.bind(path)
    var client = try UnixStream.connect(path)
    var server = try listener.accept()
    try client.send("hello".asBytes())
    try client.closeSending()
    var reader = server.reader()
    print(try reader.readText())
    print(File.info(path) is Ok(_))
    return Ok()
}

Result<void, IoError> main() {
    var folder = try Directory.createTemp()
    var path = Path.join(read folder, "app.sock")
    try talk(read path)
    print(File.info(read path) is Ok(_))
    try Directory.deleteAll(read folder)
    return Ok()
}
```

It prints:

```text
hello
true
false
```

## `UdpSocket`

A datagram is one message: each `sendTo` sends one, which comes whole or not at all, and each `receiveFrom`
takes one. Nothing is kept in order or sent again.

| Signature | What it does |
|---|---|
| `Result<UdpSocket, IoError> UdpSocket.bind(read string address)` | A socket at `host:port`, as `TcpListener.bind` takes it |
| `Result<void, IoError> sendTo(read this, read byte[] bytes, SocketAddress to)` | Sends the datagram whole; one too long to be one message is `MessageTooLong`, and nothing of it is sent |
| `Result<Received, IoError> receiveFrom(read this, ref byte[] buffer)` | The next datagram into the buffer, with who sent it; one longer than the buffer is `MessageTooLong`, and is gone |
| `Result<void, IoError> connect(read this, SocketAddress to)` | Sends to `to` and receives only from it from now on; it never waits |
| `Result<void, IoError> send(read this, read byte[] bytes)` | `sendTo` the address of `connect` |
| `Result<nint, IoError> receive(read this, ref byte[] buffer)` | `receiveFrom` the address of `connect`: how many bytes came |
| `Result<Received, IoError> peekFrom(read this, ref byte[] buffer)`, `Result<nint, IoError> peek(read this, ref byte[] buffer)` | As `receiveFrom` and `receive`, but the datagram stays in the socket for the next receive |
| `int port(read this)` | The port it is bound to |
| `SocketAddress localAddress(read this)` | The address it is bound to: `0.0.0.0:5353` when it was bound to every address |
| `SocketAddress? remoteAddress(read this)` | The address `connect` gave it, or `null` |
| `long handle(read this)` | The socket of the system, for a function of C; the `UdpSocket` still owns it |
| `Result<UdpSocket, IoError> UdpSocket.fromHandle(long handle)` | A datagram socket a function of C made, taken as this program's own, written inside `unsafe`; one that is not a datagram socket is `InvalidInput`, and stays open |
| `sendToAsync`, `receiveFromAsync`, `sendAsync`, `receiveAsync`, `peekFromAsync`, `peekAsync` | In an async function, awaited, with a token that may come last |

`Received` has `count`, how many bytes the datagram put into the buffer, and `from`, the `SocketAddress` of
who sent it. Every method goes through `read`, so a `shared` socket serves several tasks at once. Once a socket
is connected, a `send` or a `receive` may say `ConnectionRefused` when nobody listens at the other end. A buffer
as long as the longest message the program takes keeps `MessageTooLong` away; a buffer with no room at all takes
only a datagram of no bytes. Broadcast, the time to live, the sizes of the buffers, a shared port and multicast are
in the official package [`netoptions`](./packages/netoptions.md).

## `SocketAddress`

| Signature | What it does |
|---|---|
| `Result<SocketAddress, IoError> SocketAddress.parse(read string text)` | An address written as a number with its port, `1.2.3.4:53` or `[::1]:53`; anything else is `InvalidInput` |
| `Result<List<SocketAddress>, IoError> SocketAddress.lookup(read string address)` | The addresses of `host:port`, the host looked up by name, in the order the system gives them; `HostNotFound` when it has none |
| `SocketAddress.lookupAsync(read string address)` | In an async function, awaited: what `lookup` gives, with a token that may come last |
| `int port(read this)` | The port, 0 to 65535 |
| `string host(read this)` | The host alone, without the port or brackets: `1.2.3.4`, `::1`, `fe80::1%3` |
| `bool isV6(read this)` | Whether the host is a v6 address |
| `List<byte> hostBytes(read this)` | The bytes of the host, first byte first: 4 for v4, 16 for v6 |
| `uint scope(read this)` | The zone of a v6 host, the number of the interface it is reached through; 0 for none and for v4 |

A `SocketAddress` is `ICopyable`, `IEquatable` and `IHashable`, and prints as `parse` reads it, as RFC 5952 asks.
A v6 host may name its zone, by number or by the name of an interface of the machine (`[fe80::1%en0]:53`), and is
printed by its number; two zones are two addresses. `[::ffff:1.2.3.4]:53` is not `1.2.3.4:53`, though it reaches
the same host. `lookup` holds the thread while the name is looked up; `lookupAsync` looks it up on a thread of
its own.

```sg
Result<void, IoError> main() {
    var server = try UdpSocket.bind("127.0.0.1:0")
    var client = try UdpSocket.bind("127.0.0.1:0")
    try client.sendTo("hello".asBytes(), server.localAddress())
    var buffer = byte[1500](0)
    var got = try server.receiveFrom(ref buffer)
    print($"{got.count} bytes, from the client: {got.from == client.localAddress()}")
    try server.sendTo(buffer[..got.count], got.from)
    try client.connect(server.localAddress())
    var n = try client.receive(ref buffer)
    print(string.fromUtf8(buffer[..n]) ?? "not text")
    var parsed = try SocketAddress.parse("[::1]:53")
    print($"{parsed} {parsed.host()} {parsed.port()} {parsed.isV6()} {parsed.hostBytes().length()}")
    return Ok()
}
```

It prints:

```text
5 bytes, from the client: true
hello
[::1]:53 ::1 53 true 16
```

## How it waits

In the interpreter a socket that is not ready gives the turn to another task, and when none can run the
scheduler waits for the sockets with `poll`. Compiled, a call without `Async` waits in the system, and an async
one on the loop of the network (epoll on Linux, kqueue on macOS, the driver under the sockets on an I/O
completion port on Windows), which a thread of the pool with nothing to do waits on. A cancel ends a wait at once
and loses nothing that came.
