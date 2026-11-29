---
title: Socket options
description: UdpOptions and Multicast, broadcast, the time to live, the buffers, a shared port and multicast of a datagram socket.
sidebar_position: 22
---

# Socket options

A `UdpSocket` sends and receives datagrams as it is made. What it does not set itself is in the official package
`netoptions`: sending to every host of a network, how far what it sends may go, how much the system keeps for it, a
port that several programs share, and multicast. Each is one call of the system on the socket's handle
(`socket.handle()`), which the package makes inside `unsafe`, so a program allows it at the end of the `require`
line:

```text
// sg.project
require netoptions sg-lang.org/netoptions 0.1.0 unsafe
```

and writes `use netoptions` in the file that names its types (see [Official packages](./index.md)).

## `UdpOptions`

| Signature | What it does |
|---|---|
| `Result<void, IoError> UdpOptions.setBroadcast(read UdpSocket socket, bool on)` | Lets the socket send to an address of every host of a network (`255.255.255.255`); off when a socket is made, and a send to one is `PermissionDenied` then |
| `Result<void, IoError> UdpOptions.setTimeToLive(read UdpSocket socket, int hops)` | How many routers a datagram to one host may pass, 1 to 255; anything else is `InvalidInput`. A socket of v6 sets it for the v4 hosts it sends to as well |
| `Result<void, IoError> UdpOptions.setReceiveBufferSize(read UdpSocket socket, nint bytes)` | How many bytes the system keeps for datagrams that came and were not received yet; what does not fit is lost. 0 or less is `InvalidInput` |
| `Result<void, IoError> UdpOptions.setSendBufferSize(read UdpSocket socket, nint bytes)` | The same for datagrams sent and not gone out yet |
| `Result<nint, IoError> UdpOptions.receiveBufferSize(read UdpSocket socket)`, `sendBufferSize` | The size the system took, which may differ from the one asked: Linux keeps twice, up to what the machine allows |
| `Result<UdpSocket, IoError> UdpOptions.bindShared(read string address)` | A socket at `host:port`, as `UdpSocket.bind` takes it, that other sockets made by `bindShared` may share, of this program or of others |

```sg
use netoptions

Result<void, IoError> main() {
    var socket = try UdpSocket.bind("127.0.0.1:0")
    try UdpOptions.setTimeToLive(read socket, 16)
    try UdpOptions.setReceiveBufferSize(read socket, 1048576)
    print(try UdpOptions.receiveBufferSize(read socket) >= 1048576)
    match UdpOptions.setTimeToLive(read socket, 0) {
        Ok => print("set")
        Error(cause) => print(cause)
    }
    return Ok()
}
```

```text
true
invalid input
```

A port is shared only by the sockets `bindShared` made: `UdpSocket.bind` shares nothing, so it is refused a port
they hold, and they are refused one it holds (`AddressInUse`, and `PermissionDenied` on Windows).

```sg
use netoptions

Result<void, IoError> main() {
    var first = try UdpOptions.bindShared("127.0.0.1:0")
    var port = first.port()
    var second = try UdpOptions.bindShared(read $"127.0.0.1:{port}".toString())
    print(second.port() == port)
    match UdpSocket.bind(read $"127.0.0.1:{port}".toString()) {
        Ok(_) => print("bound")
        Error(cause) => print(cause)
    }
    return Ok()
}
```

```text
true
address in use
```

## `Multicast`

A group is an address that one datagram sent to reaches on every host that joined it: `224.0.0.0` to
`239.255.255.255`, and the v6 addresses that start with `ff`.

| Signature | What it does |
|---|---|
| `Result<void, IoError> Multicast.join(read UdpSocket socket, SocketAddress group, read string? throughInterface)` | The socket gets what is sent to the group at its own port, through the interface named (`"en0"`, or its number) or through the one the system chooses (`null`). An address that is not of a group is `InvalidInput`, an interface the machine has not `NotFound` |
| `Result<void, IoError> Multicast.leave(read UdpSocket socket, SocketAddress group, read string? throughInterface)` | Stops what `join` started |
| `Result<void, IoError> Multicast.setHops(read UdpSocket socket, int hops)` | How many routers a datagram to a group may pass, 0 to 255: 1 when a socket is made (its own network), 0 for this machine alone |
| `Result<void, IoError> Multicast.setLoop(read UdpSocket socket, bool on)` | Whether a datagram the socket sends to a group comes back to the sockets of this machine that joined it; on when a socket is made |
| `Result<void, IoError> Multicast.setInterface(read UdpSocket socket, read string name)` | The interface a datagram to a group goes out through |

Several programs listen for mDNS on port 5353 at once, each with a shared port that joined the group:

```sg nocheck
use netoptions

Result<void, IoError> main() {
    var socket = try UdpOptions.bindShared(":5353")
    var group = try SocketAddress.parse("224.0.0.251:5353")
    try Multicast.join(read socket, group, null)
    var buffer = byte[9000]
    var got = try socket.receiveFrom(ref buffer)
    print($"{got.count} bytes from {got.from}")
    return Ok()
}
```

## Where the systems differ

- **macOS** refuses broadcast, and datagrams to a group or to a link-local address through any interface but the
  loopback, to a program that was not given the permission of the local network (Privacy & Security, Local
  Network): the send fails with a system error (`EHOSTUNREACH`). It sends to `255.255.255.255` only through a
  socket bound to one interface.
- **Windows** reads the loop on the side that receives: `setLoop(false)` on the socket that sends does not keep
  its datagrams from the other sockets of the machine.
- **Linux** hands back what is sent through its loopback (`lo`) whatever the loop says.
- **Windows** has no `SO_REUSEPORT`, and the `SO_REUSEADDR` that `bindShared` sets there also lets another program
  bind the same port and take the datagrams sent to one host. Share a port only where several programs must, as for
  multicast.

## The handle

A socket's handle reaches the system for whatever this package does not set. `socket.handle()` gives the socket of
the system as a `long` (a descriptor on Linux and macOS, a `SOCKET` on Windows); the `UdpSocket` still owns it and
closes it. `unsafe UdpSocket.fromHandle(handle)` takes a datagram socket that a function of C made as the program's
own, and gives `InvalidInput` for a handle that is not one, which it leaves open.
