# netoptions

The official package `sg-lang.org/netoptions` (see [the official packages](../README.md)). What a datagram socket of
`std` does not set itself: sending to every host of a network (broadcast), the time to live of what it sends, the
sizes of the system's buffers, a port that several programs share, and multicast.

Types: `UdpOptions`, `Multicast`. Every function, with programs that run: [Socket options](https://sg-lang.org/library/packages/netoptions) on the site.

## Taking it

```text
require netoptions sg-lang.org/netoptions 0.1.0 unsafe
```

and `use netoptions` at the top of each file that names its types. Until the preview the package is taken from this
folder with a `local` line beside it, the path from the program's `sg.project`:

```text
local netoptions ../sg-lang/packages/netoptions
```

The package calls the system's functions of sockets (`setsockopt`, `getsockopt`, `socket`, `bind`) on the socket's
handle (`socket.handle()`, `unsafe UdpSocket.fromHandle`), inside `unsafe`, so the `require` line ends in `unsafe`:
it is the one official package that does.

## An example

```sg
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

`bindShared` lets the program listen on 5353 beside the system's own mDNS service, `join` asks the system for the
datagrams of the group, and `receiveFrom` takes the first.

## What the systems do differently

- **macOS** refuses broadcast, and the datagrams to a group or a link-local address through any interface but the
  loopback, to a program that was not given the permission of the local network (Privacy & Security, Local Network):
  the send fails with `EHOSTUNREACH`, shown as a system error, a C program too. It also sends to
  `255.255.255.255` only through a socket bound to one interface.
- **Windows** reads `IP_MULTICAST_LOOP` on the side that receives: `Multicast.setLoop(false)` on a socket that sends
  does not keep its datagrams from the sockets of this machine there.
- **Linux** hands back a datagram sent through its loopback (`lo`) whatever the loop says.
- **Windows** has nothing like `SO_REUSEPORT`, and its `SO_REUSEADDR`, which `bindShared` sets, also lets another
  program bind the same port and take the datagrams sent to one host. Use `bindShared` where several programs must
  share a port, as for multicast, and `UdpSocket.bind` elsewhere: it shares nothing, and a port it holds is refused to
  `bindShared`, with `PermissionDenied` there where Linux and macOS say `AddressInUse`.

## What is here

- `netoptions.sg`: the package, with its `sg.project` (`package sg-lang.org/netoptions`).
- `tests/`: programs of one file, each with the `.out` file of what it prints, beside an `sg.project` that takes
  the package from `..` with `unsafe`. `cargo test` in `interpreter/` runs each interpreted and compiled, under the
  sanitizers; `sg <name>.sg` here runs one, and `UPDATE_GOLDEN=1 cargo test --release --test golden` writes the
  `.out` files again. They hold what every machine answers alike.
- `tests/environment`: `check.sg`, what the network of the machine decides (broadcast, a group's datagrams reaching
  two sockets of one port, the loop, a link-local address answered), run by `datagrams_on_this_machine` in
  `interpreter/tests/cli.rs` with what the machine has; a check that cannot run there says why.

## How it was decided and built

Each row is a decision with its reason, in the order it was made; the choices are in
[the records by day](../../design/decisions/2026-11-29.md#datagrams-rest).

| Topic | Decision | Reason |
|---|---|---|
| <a id="a-package-not-std"></a>A package, not `std` | *Decided on 29 November 2026 (choices 2323, 2327, 2328).* Each option is one `setsockopt` on the socket's handle, which `std` gives (`handle()`, `unsafe UdpSocket.fromHandle`), so the options are a package that a program takes on purpose, as JSON and HTTP are. It brings no C: the functions of the system are declared in an `extern` block, a socket as a `long` (a `SOCKET` on Windows, an `int` read from the low half of its register elsewhere; `socket` itself gives an `int` and is called only where it does), and the numbers of the options are set apart with `OperatingSystem`. The name of an interface becomes its number through the zone of `SocketAddress.parse`. Not here: `sendmmsg`, `recvmmsg`, GSO, GRO, `IP_PKTINFO`, TOS | Rust keeps broadcast, the time to live and multicast in `std` and the buffers and a shared port in `socket2`; Go has them in `net` and `golang.org/x/net/ipv4`. `std` keeps what every program may need (2266) |
| <a id="udpoptions"></a>`UdpOptions` | *Decided on 29 November 2026 (choices 2324, 2326).* `setBroadcast(read socket, on)`; `setTimeToLive(read socket, hops)`, 1 to 255 or `InvalidInput`, v4 and v6 together on a socket of v6; `setReceiveBufferSize` and `setSendBufferSize(read socket, bytes)`, 0 or less or past 32 bits `InvalidInput`, and `receiveBufferSize` and `sendBufferSize(read socket)`, as the system gives them; `bindShared(address)`, which takes what `UdpSocket.bind` takes (`HostNotFound` for anything else) and sets `SO_REUSEADDR`, with `SO_REUSEPORT` on macOS | The buffers of datagrams are not sized by the system as it goes, unlike those of a TCP connection (1968): a burst larger than they are is lost |
| <a id="multicast"></a>`Multicast` | *Decided on 29 November 2026 (choice 2325).* `join` and `leave(read socket, group, read string? throughInterface)`: not a group is `InvalidInput`, an interface the machine has not `NotFound`, `null` the system's choice; a v4 group through a named interface with `MCAST_JOIN_GROUP`, through the system's choice with `IP_ADD_MEMBERSHIP` (macOS refuses `MCAST_JOIN_GROUP` without an interface), a v6 group with `IPV6_JOIN_GROUP`. `setHops` (0 to 255), `setLoop` and `setInterface` set v4 and v6 together on a socket of v6; the interface of v4 is a `struct ip_mreqn` on Linux, `IP_MULTICAST_IFINDEX` on macOS and an address in 0.0.0.0/8 on Windows | One call for v4 and v6 where Rust has `join_multicast_v4` and `join_multicast_v6` |

## Licence

MIT or Apache 2.0, as the repository.
