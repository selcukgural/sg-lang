#if defined(_WIN32)
/* Windows: the sockets of Winsock. A socket is a handle, kept where a descriptor is on Linux and
   macOS: Windows gives handles of 32 bits (see `sg_handle`), and -1 is `INVALID_SOCKET` cut to
   that size. The codes are Winsock's (`WSAGetLastError`), which `sg_io_kind` tells apart. A name is
   looked up with `GetAddrInfoW`, its UTF-8 turned into UTF-16, so a name that is not ASCII is
   not turned through the code page of the machine. */
#include <winsock2.h>
#include <ws2tcpip.h>
#include <mstcpip.h>
#include <iphlpapi.h>
#pragma comment(lib, "ws2_32.lib")
#pragma comment(lib, "iphlpapi.lib")
#define SG_SOCK(fd) ((SOCKET)(intptr_t)(fd))
typedef ADDRINFOW sg_addrinfo;
#define sg_freeaddrinfo FreeAddrInfoW
#define SG_E_AGAIN WSAEWOULDBLOCK
#define SG_E_INTR WSAEINTR
#define SG_E_ABORTED WSAECONNABORTED
#define SG_E_PROGRESS WSAEINPROGRESS
#define SG_E_REFUSED WSAECONNREFUSED
#define SG_E_MFILE WSAEMFILE
#define SG_E_MSGSIZE WSAEMSGSIZE
static inline int sg_net_error(void) { int code = WSAGetLastError(); return code ? code : ERROR_GEN_FAILURE; }
/* Winsock is started once, by the first call that needs it, as Rust starts it; it is never
   stopped (the end of the process lets go of it). Starting it twice only counts it twice. */
static int sg_wsa_started = 0;
static void sg_wsa_start(void) {
    if (__atomic_load_n(&sg_wsa_started, __ATOMIC_ACQUIRE)) return;
    WSADATA data;
    if (WSAStartup(MAKEWORD(2, 2), &data) != 0) {
        SG_PANIC_START();
        fprintf(stderr, "panic: the system refused to start its sockets (os error %d)\n", WSAGetLastError());
        exit(1);
    }
    __atomic_store_n(&sg_wsa_started, 1, __ATOMIC_RELEASE);
}
#else
#include <stddef.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <net/if.h>
#include <arpa/inet.h>
#include <netdb.h>
#include <poll.h>
#define SG_SOCK(fd) (fd)
typedef struct addrinfo sg_addrinfo;
#define sg_freeaddrinfo freeaddrinfo
#define SG_E_AGAIN EAGAIN
#define SG_E_INTR EINTR
#define SG_E_ABORTED ECONNABORTED
#define SG_E_PROGRESS EINPROGRESS
#define SG_E_REFUSED ECONNREFUSED
#define SG_E_MFILE EMFILE
#define SG_E_MSGSIZE EMSGSIZE
static inline int sg_net_error(void) { return sg_os_error(); }
#endif
/* The address of a socket: v4 or v6, the only kinds SG opens, in 28 bytes where the system's
   `sockaddr_storage` takes 128, since the room of each call of the network in a frame keeps one. */
typedef union { struct sockaddr sa; struct sockaddr_in v4; struct sockaddr_in6 v6; } sg_sockaddr;
/* A listener and a connection are a socket of the system, -1 once moved or closed. A socket
   blocks until an async call first uses it (`nb`), so a call of code that is not async is one
   call of the system; every call still waits with `poll` when the socket is not ready, so the
   two kinds of call can share a socket. Several tasks may hold one listener (`shared`), so its
   `nb` is atomic. `unix`: a listener at a path, whose connections have no option of TCP. */
typedef struct { int fd; int nb; int unix; } sg_listener;
typedef struct sg_socket_s { int fd; bool nb; } sg_socket;
/* A socket that may be on the loop of the network is closed: the loop lets go of it first (see
   `sg_slot_forget`), once a task has opened the loop. */
static void (*sg_net_forget)(int) = NULL;
static inline void sg_net_close(int fd) {
    void (*forget)(int) = __atomic_load_n(&sg_net_forget, __ATOMIC_ACQUIRE);
    if (forget) forget(fd);
#if defined(_WIN32)
    closesocket(SG_SOCK(fd));
#else
    close(fd);
#endif
}
static inline void sg_drop_listener(sg_listener* l) { if (l->fd >= 0) sg_net_close(l->fd); l->fd = -1; }
static inline sg_listener sg_move_listener(sg_listener* l) { sg_listener out = *l; l->fd = -1; return out; }
static inline void sg_drop_socket(sg_socket* s) { if (s->fd >= 0) sg_net_close(s->fd); s->fd = -1; }
static inline sg_socket sg_move_socket(sg_socket* s) { sg_socket out = *s; s->fd = -1; return out; }
/* A socket that is not handed to programs this one starts, gives an error instead of a signal
   when the other side has gone, and does not block if `nb`. */
#if defined(_WIN32)
static inline void sg_net_nonblock(int fd) { u_long one = 1; ioctlsocket(SG_SOCK(fd), FIONBIO, &one); }
/* A socket that `accept` gave has the properties of its listener: whether it blocks is set, and
   it is not handed to programs this one starts, as one of `sg_net_socket` is not. */
static void sg_net_setup(int fd, bool nb) {
    u_long on = nb ? 1 : 0;
    ioctlsocket(SG_SOCK(fd), FIONBIO, &on);
    SetHandleInformation((HANDLE)SG_SOCK(fd), HANDLE_FLAG_INHERIT, 0);
}
static int sg_net_socket(int family, bool nb) {
    sg_wsa_start();
    SOCKET s = WSASocketW(family, SOCK_STREAM, family == AF_UNIX ? 0 : IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
    if (s == INVALID_SOCKET) return -1;
    if (nb) sg_net_nonblock((int)(intptr_t)s);
    return (int)(intptr_t)s;
}
#else
static void sg_net_setup(int fd, bool nb) {
#if !defined(__linux__)
    if (nb) fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
    fcntl(fd, F_SETFD, FD_CLOEXEC);
#else
    (void)fd;
    (void)nb;
#endif
#ifdef SO_NOSIGPIPE
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
#endif
}
static int sg_net_socket(int family, bool nb) {
#if defined(__linux__)
    int fd = socket(family, SOCK_STREAM | SOCK_CLOEXEC | (nb ? SOCK_NONBLOCK : 0), 0);
#else
    int fd = socket(family, SOCK_STREAM, 0);
#endif
    if (fd >= 0) sg_net_setup(fd, nb);
    return fd;
}
static inline void sg_net_nonblock(int fd) { fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK); }
#endif
/* A connection of TCP sends a small piece at once, without waiting for the answer to the one before
   it (`TCP_NODELAY`, 1966): every one a listener takes or a connect makes, as Go has it. Linux waits
   40 ms otherwise for a question sent in two pieces; `setNoDelay(false)` asks for Nagle's wait. */
static inline void sg_net_no_delay(int fd) {
    int one = 1;
    setsockopt(SG_SOCK(fd), IPPROTO_TCP, TCP_NODELAY, (const char*)&one, sizeof one);
}
/* `host:port`: the host, without the brackets of a v6 address and ended by a zero byte, and the
   port as digits. False when the address is not `host:port`. */
static bool sg_net_split(sg_str a, char host[256], char port[6]) {
    int64_t colon = -1;
    for (int64_t i = a.len - 1; i >= 0; i--) if (a.ptr[i] == ':') { colon = i; break; }
    if (colon < 0) return false;
    int64_t digits = a.len - colon - 1;
    if (digits < 1 || digits > 5) return false;
    long value = 0;
    for (int64_t i = colon + 1; i < a.len; i++) {
        if (a.ptr[i] < '0' || a.ptr[i] > '9') return false;
        value = value * 10 + (a.ptr[i] - '0');
    }
    if (value > 65535) return false;
    snprintf(port, 6, "%u", (unsigned)(uint16_t)value);
    const uint8_t* h = a.ptr;
    int64_t n = colon;
    if (n > 0 && h[0] == '[') {
        if (n < 2 || h[n - 1] != ']') return false;
        h++;
        n -= 2;
    } else if (n > 0 && memchr(h, ':', (size_t)n)) {
        return false;
    }
    if (n > 255 || (n > 0 && memchr(h, 0, (size_t)n))) return false;
    if (n > 0) memcpy(host, h, (size_t)n);
    host[n] = 0;
    return true;
}
/* A socket of every v6 address takes v4 too, on every system (1969): Windows would take v6 alone, and
   Linux and macOS take v4 unless the machine is set otherwise. */
static inline void sg_net_every_v6(int fd, const sg_sockaddr* at) {
    if (at->sa.sa_family != AF_INET6) return;
    static const uint8_t none[16] = { 0 };
    if (memcmp(&at->v6.sin6_addr, none, 16) != 0) return;
    int zero = 0;
    setsockopt(SG_SOCK(fd), IPPROTO_IPV6, IPV6_V6ONLY, (const char*)&zero, sizeof zero);
}
/* `TcpListener.bind(address)`: the host is a number, `localhost`, or nothing for every address
   of the machine (v4); it is not looked up, so binding never waits. */
static int sg_net_bind(sg_str address, sg_listener* out) {
    char host[256], port[6];
    if (!sg_net_split(address, host, port)) return SG_HOST_NOT_FOUND;
    sg_sockaddr at;
    memset(&at, 0, sizeof at);
    struct sockaddr_in* v4 = (struct sockaddr_in*)&at;
    struct sockaddr_in6* v6 = (struct sockaddr_in6*)&at;
    socklen_t len = sizeof *v4;
    uint16_t number = (uint16_t)atoi(port);
    if (host[0] == 0 || strcmp(host, "localhost") == 0) {
        v4->sin_family = AF_INET;
        v4->sin_addr.s_addr = htonl(host[0] == 0 ? INADDR_ANY : INADDR_LOOPBACK);
        v4->sin_port = htons(number);
    } else if (inet_pton(AF_INET, host, &v4->sin_addr) == 1) {
        v4->sin_family = AF_INET;
        v4->sin_port = htons(number);
    } else if (inet_pton(AF_INET6, host, &v6->sin6_addr) == 1) {
        v6->sin6_family = AF_INET6;
        v6->sin6_port = htons(number);
        len = sizeof *v6;
    } else {
        return SG_HOST_NOT_FOUND;
    }
    int fd = sg_net_socket(at.sa.sa_family, false);
    if (fd < 0) return sg_net_error();
    int one = 1;
#if defined(_WIN32)
    /* No other socket may take the port while this one has it: with `SO_REUSEADDR` on Windows,
       another program could. */
    setsockopt(SG_SOCK(fd), SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (const char*)&one, sizeof one);
#else
    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
#endif
    sg_net_every_v6(fd, &at);
    if (bind(SG_SOCK(fd), (struct sockaddr*)&at, len) != 0 || listen(SG_SOCK(fd), SOMAXCONN) != 0) {
        int code = sg_net_error();
        sg_net_close(fd);
        return code;
    }
    *out = (sg_listener){ fd, 0, 0 };
    return 0;
}
static int32_t sg_net_port(const sg_listener* l) {
    sg_sockaddr at;
    socklen_t len = sizeof at;
    if (getsockname(SG_SOCK(l->fd), (struct sockaddr*)&at, &len) != 0) return 0;
    if (at.sa.sa_family == AF_INET6) return ntohs(((struct sockaddr_in6*)&at)->sin6_port);
    return ntohs(((struct sockaddr_in*)&at)->sin_port);
}
/* Waits until the socket is ready, for code that is not async. */
static int sg_net_poll(int fd, bool write) {
#if defined(_WIN32)
    WSAPOLLFD p = { SG_SOCK(fd), write ? POLLWRNORM : POLLRDNORM, 0 };
    return WSAPoll(&p, 1, -1) >= 0 ? 0 : sg_net_error();
#else
    struct pollfd p = { fd, write ? POLLOUT : POLLIN, 0 };
    for (;;) {
        if (poll(&p, 1, -1) >= 0) return 0;
        if (errno != EINTR) return sg_os_error();
    }
#endif
}
/* One try of each call: 0, SG_E_AGAIN when the socket is not ready, or the code the system gave. */
#if defined(_WIN32)
/* At most what a call of Winsock takes. */
static inline int sg_net_most(int64_t len) { return len > 0x40000000 ? 0x40000000 : (int)len; }
static inline int64_t sg_net_part(int64_t len) { return sg_net_most(len); }
static int sg_net_accept_now(int lfd, int* out, bool nb) {
    SOCKET s = accept(SG_SOCK(lfd), NULL, NULL);
    if (s == INVALID_SOCKET) return sg_net_error();
    sg_net_setup((int)(intptr_t)s, nb);
    *out = (int)(intptr_t)s;
    return 0;
}
static int sg_net_recv_now(int fd, uint8_t* to, int64_t len, int64_t* got) {
    int n = recv(SG_SOCK(fd), (char*)to, sg_net_most(len), 0);
    if (n < 0) return sg_net_error();
    *got = n;
    return 0;
}
/* The pipe of another program is read on a thread of its own on Windows (`SG_LAPPED`), never here. */
static int sg_net_take_now(int fd, uint8_t* to, int64_t len, int64_t* got, bool pipe) {
    (void)pipe;
    return sg_net_recv_now(fd, to, len, got);
}
static int sg_net_send_now(int fd, const uint8_t* from, int64_t len, int64_t* sent) {
    int n = send(SG_SOCK(fd), (const char*)from, sg_net_most(len), 0);
    if (n < 0) return sg_net_error();
    *sent = n;
    return 0;
}
#else
/* What one call that sends is given of `len` bytes. */
static inline int64_t sg_net_part(int64_t len) { return (int64_t)sg_call_most(len); }
static int sg_net_accept_now(int lfd, int* out, bool nb) {
#if defined(__linux__)
    int fd = accept4(lfd, NULL, NULL, SOCK_CLOEXEC | (nb ? SOCK_NONBLOCK : 0));
#else
    int fd = accept(lfd, NULL, NULL);
#endif
    if (fd < 0) return errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
    sg_net_setup(fd, nb);
    *out = fd;
    return 0;
}
/* `recv` on a socket, and `read` on the pipe of another program (`pipe`), which `recv` does not
   take. `read` would do on a socket as well, but on Linux it is the longer way through the kernel:
   with SELinux on, it cost the store of the server lane 8% of its processor. */
static int sg_net_take_now(int fd, uint8_t* to, int64_t len, int64_t* got, bool pipe) {
    ssize_t n = pipe ? read(fd, to, sg_call_most(len)) : recv(fd, to, sg_call_most(len), 0);
    /* The end of a terminal made for a program says EIO on Linux once no program holds it: its
       end (2047). A pipe never says it. */
    if (n < 0 && pipe && errno == EIO) n = 0;
    if (n < 0) return errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
    *got = n;
    return 0;
}
static int sg_net_recv_now(int fd, uint8_t* to, int64_t len, int64_t* got) {
    return sg_net_take_now(fd, to, len, got, false);
}
static int sg_net_send_now(int fd, const uint8_t* from, int64_t len, int64_t* sent) {
#ifdef MSG_NOSIGNAL
    ssize_t n = send(fd, from, sg_call_most(len), MSG_NOSIGNAL);
#else
    ssize_t n = send(fd, from, sg_call_most(len), 0);
#endif
    if (n < 0) return errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
    *sent = n;
    return 0;
}
#endif
/* A connection that was refused before it was taken is not an error of the listener; Windows
   tells of one reset before it was taken too. */
static inline bool sg_net_again(int code, bool accepting) {
#if defined(_WIN32)
    if (accepting && code == WSAECONNRESET) return true;
#endif
    return code == SG_E_INTR || (accepting && code == SG_E_ABORTED);
}
static int sg_net_accept(const sg_listener* l, sg_socket* out) {
    for (;;) {
        int fd;
        int code = sg_net_accept_now(l->fd, &fd, false);
        if (!code) {
            if (!l->unix) sg_net_no_delay(fd);
            *out = (sg_socket){ fd, false };
            return 0;
        }
        if (sg_net_again(code, true)) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll(l->fd, false))) return code;
    }
}
/* `pipe`: the socket is the pipe of another program (see `sg_net_take_now`). */
static int sg_net_recv(sg_socket* s, uint8_t* to, int64_t len, int64_t* got, bool pipe) {
    for (;;) {
        int code = sg_net_take_now(s->fd, to, len, got, pipe);
        if (!code) return 0;
        if (sg_net_again(code, false)) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll(s->fd, false))) return code;
    }
}
static int sg_net_send(sg_socket* s, const uint8_t* from, int64_t len) {
    int64_t done = 0;
    while (done < len) {
        int64_t sent = 0;
        int code = sg_net_send_now(s->fd, from + done, len - done, &sent);
        if (!code) { done += sent; continue; }
        if (sg_net_again(code, false)) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll(s->fd, true))) return code;
    }
    return 0;
}
/* A window of bytes, as an item of a `List<read byte[]>` lies in memory. */
typedef struct sg_piece { const uint8_t* ptr; int64_t len; } sg_piece;
/* The most pieces one call of the system is given: `IOV_MAX` is 1,024 on Linux and macOS. */
#define SG_PIECES_AT_ONCE 1024
/* One call of the system for `sendPieces`, from piece `*at`, of which `*off` bytes went out
   before: what it sent moves them on. A piece sent in part sends its rest alone, so that the
   list is never written to. On Linux and macOS the items of the list are given to the system as
   they are, as an array of `iovec`, which a window is laid out as; on Windows they are copied into
   an array of `WSABUF`, whose fields lie the other way round. `*short_put`: the system took fewer
   bytes than it was given, so the connection is full. */
static int sg_net_sendv_now(int fd, const sg_piece* pieces, int64_t count, int64_t* at, int64_t* off, bool* short_put) {
    *short_put = false;
    while (*at < count && pieces[*at].len == *off) { (*at)++; *off = 0; }
    if (*at == count) return 0;
    int64_t sent = 0, given = 0;
    int code = 0;
    if (*off > 0) {
        given = sg_net_part(pieces[*at].len - *off);
        code = sg_net_send_now(fd, pieces[*at].ptr + *off, given, &sent);
    } else {
        int64_t n = count - *at < SG_PIECES_AT_ONCE ? count - *at : SG_PIECES_AT_ONCE;
#if defined(_WIN32)
        WSABUF bufs[64];
        DWORD k = 0;
        /* As many pieces as one call takes bytes of; a piece longer than that goes alone. */
        while (k < 64 && k < n && pieces[*at + k].len <= 0x40000000 - given) {
            bufs[k].buf = (CHAR*)pieces[*at + k].ptr;
            bufs[k].len = (ULONG)pieces[*at + k].len;
            given += bufs[k].len;
            k++;
        }
        if (k == 0) {
            given = sg_net_part(pieces[*at].len);
            code = sg_net_send_now(fd, pieces[*at].ptr, given, &sent);
        } else {
            DWORD put = 0;
            if (WSASend(SG_SOCK(fd), bufs, k, &put, 0, NULL, NULL) != 0) code = sg_net_error();
            else sent = (int64_t)put;
        }
#else
        struct msghdr m;
        memset(&m, 0, sizeof m);
        struct iovec copied[64];
        /* As many pieces as one call takes bytes of (`SG_CALL_MOST`); a piece longer than that goes alone. */
        int64_t k = 0;
        if (sizeof(struct iovec) != sizeof(sg_piece) || offsetof(struct iovec, iov_base) != offsetof(sg_piece, ptr) || offsetof(struct iovec, iov_len) != offsetof(sg_piece, len)) {
            if (n > 64) n = 64;
        }
        while (k < n && pieces[*at + k].len <= SG_CALL_MOST - given) given += pieces[*at + k++].len;
        if (k == 0) {
            given = sg_net_part(pieces[*at].len);
            code = sg_net_send_now(fd, pieces[*at].ptr, given, &sent);
        } else {
            if (sizeof(struct iovec) == sizeof(sg_piece) && offsetof(struct iovec, iov_base) == offsetof(sg_piece, ptr) && offsetof(struct iovec, iov_len) == offsetof(sg_piece, len)) {
                m.msg_iov = (struct iovec*)(uintptr_t)(pieces + *at);
            } else {
                for (int64_t i = 0; i < k; i++) copied[i] = (struct iovec){ (void*)(uintptr_t)pieces[*at + i].ptr, (size_t)pieces[*at + i].len };
                m.msg_iov = copied;
            }
            m.msg_iovlen = (size_t)k;
#ifdef MSG_NOSIGNAL
            ssize_t put = sendmsg(fd, &m, MSG_NOSIGNAL);
#else
            ssize_t put = sendmsg(fd, &m, 0);
#endif
            if (put < 0) code = errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
            else sent = put;
        }
#endif
    }
    if (code) return code;
    *short_put = sent < given;
    while (*at < count && sent >= pieces[*at].len - *off) {
        sent -= pieces[*at].len - *off;
        (*at)++;
        *off = 0;
    }
    *off += sent;
    return 0;
}
/* `sendPieces`: every piece goes out, in order, waiting with `poll` while the connection is full. */
static int sg_net_sendv(sg_socket* s, const sg_piece* pieces, int64_t count) {
    int64_t at = 0, off = 0;
    for (;;) {
        while (at < count && pieces[at].len == off) { at++; off = 0; }
        if (at == count) return 0;
        bool short_put = false;
        int code = sg_net_sendv_now(s->fd, pieces, count, &at, &off, &short_put);
        if (!code) continue;
        if (sg_net_again(code, false)) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll(s->fd, true))) return code;
    }
}
/* `closeSending` (kind 0), `setNoDelay` (1, `value` 1 or 0) and `setKeepAlive` (2, the idle time in
   milliseconds, 0 for off) of a connection: 0 or the code of the system. A side closed already, or a
   connection the other side broke off, has nothing left to close (1965). A keep-alive asks after the
   idle time rounded up to whole seconds, and again as often; how many asks go unanswered before the
   connection ends is the system's (1967). */
static int sg_net_option(int fd, int32_t kind, int64_t value) {
    if (kind == 0) {
#if defined(_WIN32)
        if (shutdown(SG_SOCK(fd), SD_SEND) == 0) return 0;
        int code = sg_net_error();
        return code == WSAENOTCONN ? 0 : code;
#else
        if (shutdown(fd, SHUT_WR) == 0) return 0;
        return errno == ENOTCONN ? 0 : sg_os_error();
#endif
    }
    if (kind == 1) {
        int on = value != 0;
        return setsockopt(SG_SOCK(fd), IPPROTO_TCP, TCP_NODELAY, (const char*)&on, sizeof on) == 0 ? 0 : sg_net_error();
    }
    int64_t seconds = value > 0 ? (value + 999) / 1000 : 0;
    if (seconds > 0x7fffffff / 1000) seconds = 0x7fffffff / 1000;
#if defined(_WIN32)
    struct tcp_keepalive set = { value > 0, (ULONG)(seconds * 1000), (ULONG)(seconds * 1000) };
    DWORD got = 0;
    return WSAIoctl(SG_SOCK(fd), SIO_KEEPALIVE_VALS, &set, sizeof set, NULL, 0, &got, NULL, NULL) == 0 ? 0 : sg_net_error();
#else
    int on = value > 0, idle = (int)seconds;
#if defined(TCP_KEEPIDLE)
    int idle_name = TCP_KEEPIDLE;
#else
    int idle_name = TCP_KEEPALIVE;
#endif
    if (on && (setsockopt(fd, IPPROTO_TCP, idle_name, &idle, sizeof idle) != 0 || setsockopt(fd, IPPROTO_TCP, TCP_KEEPINTVL, &idle, sizeof idle) != 0)) {
        return sg_os_error();
    }
    return setsockopt(fd, SOL_SOCKET, SO_KEEPALIVE, &on, sizeof on) == 0 ? 0 : sg_os_error();
#endif
}
/* The addresses of `host:port`, looked up by name (`numeric`: only if the host is a number,
   which never waits). */
static int sg_net_lookup(const char* host, const char* port, bool numeric, sg_addrinfo** list) {
    sg_addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
#if defined(_WIN32)
    /* Windows has no `AI_NUMERICSERV`: the port is digits always. */
    if (numeric) hints.ai_flags = AI_NUMERICHOST;
    sg_wsa_start();
    wchar_t wide_host[256], wide_port[6];
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, host, -1, wide_host, 256)) return SG_HOST_NOT_FOUND;
    if (!MultiByteToWideChar(CP_UTF8, 0, port, -1, wide_port, 6)) return SG_HOST_NOT_FOUND;
    int r = GetAddrInfoW(wide_host, wide_port, &hints, list);
    if (r == 0) return 0;
    if (r == WSA_NOT_ENOUGH_MEMORY) abort();
    return SG_HOST_NOT_FOUND;
#else
    if (numeric) hints.ai_flags = AI_NUMERICHOST | AI_NUMERICSERV;
    int r = getaddrinfo(host, port, &hints, list);
    if (r == 0) return 0;
    if (r == EAI_SYSTEM) return sg_os_error();
    return SG_HOST_NOT_FOUND;
#endif
}
/* A connect to one address is started: 0 when it is made at once, SG_E_PROGRESS when it goes on
   (`*fd` is the socket), or the code the system gave. Windows tells of a connect that goes on
   with `WSAEWOULDBLOCK`. */
static int sg_net_try(const sg_addrinfo* a, int* fd, bool nb) {
    *fd = sg_net_socket(a->ai_family, nb);
    if (*fd < 0) return sg_net_error();
    sg_net_no_delay(*fd);
    if (connect(SG_SOCK(*fd), a->ai_addr, (int)a->ai_addrlen) == 0) return 0;
    int code = sg_net_error();
    if (code == SG_E_PROGRESS || code == SG_E_INTR || code == SG_E_AGAIN) return SG_E_PROGRESS;
    sg_net_close(*fd);
    *fd = -1;
    return code;
}
static int sg_net_made(int fd) {
    int code = 0;
    socklen_t len = sizeof code;
    if (getsockopt(SG_SOCK(fd), SOL_SOCKET, SO_ERROR, (char*)&code, &len) != 0) return sg_net_error();
    return code;
}
/* `TcpStream.connect(address)`: each address of the host is tried in turn, until one takes
   the connection; the error is the last one met. */
static int sg_net_connect(sg_str address, sg_socket* out) {
    char host[256], port[6];
    if (!sg_net_split(address, host, port) || host[0] == 0) return SG_HOST_NOT_FOUND;
    sg_addrinfo* list = NULL;
    int code = sg_net_lookup(host, port, false, &list);
    if (code) return code;
    code = SG_E_REFUSED;
    for (sg_addrinfo* a = list; a; a = a->ai_next) {
        int fd = -1;
        code = sg_net_try(a, &fd, false);
        if (code == SG_E_PROGRESS) {
            code = sg_net_poll(fd, true);
            if (!code) code = sg_net_made(fd);
        }
        if (!code) {
            sg_freeaddrinfo(list);
            *out = (sg_socket){ fd, false };
            return 0;
        }
        if (fd >= 0) sg_net_close(fd);
    }
    sg_freeaddrinfo(list);
    return code;
}
/* A socket of the machine at a path (`UnixListener`, `UnixStream`, 1960-1962): its address holds the
   bytes of the path and a zero byte, 107 bytes at most (103 on macOS); Windows has it since 10 1803. */
#if defined(_WIN32)
typedef struct { ADDRESS_FAMILY sun_family; char sun_path[108]; } sg_sockaddr_un;
#define SG_NOT_THERE ERROR_FILE_NOT_FOUND
#else
#include <sys/un.h>
#include <sys/stat.h>
typedef struct sockaddr_un sg_sockaddr_un;
#define SG_NOT_THERE ENOENT
#endif
#define SG_UNIX_MOST ((int64_t)sizeof(((sg_sockaddr_un*)0)->sun_path) - 1)
/* The address of `path`: 0, `NotFound` for a path with a zero byte or none (no file has one, 1961),
   or `TooLong`. The path is the bytes it stands for (choice 1950). */
static int sg_unix_at(sg_str path, sg_sockaddr_un* at, socklen_t* len) {
    memset(at, 0, sizeof *at);
    if (path.len <= 0 || memchr(path.ptr, 0, (size_t)path.len)) return SG_NOT_THERE;
    /* A character of a name's escape is four bytes of the text for one of the path (choice 1950). */
    if (path.len > 4 * SG_UNIX_MOST) return SG_TOO_LONG;
#if defined(_WIN32)
    int64_t n = path.len;
    if (n > SG_UNIX_MOST) return SG_TOO_LONG;
    memcpy(at->sun_path, path.ptr, (size_t)n);
#else
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int64_t n = (int64_t)strlen(name);
    if (n > SG_UNIX_MOST) { free(name); return SG_TOO_LONG; }
    memcpy(at->sun_path, name, (size_t)n);
    free(name);
#endif
    at->sun_family = AF_UNIX;
    *len = (socklen_t)(offsetof(sg_sockaddr_un, sun_path) + (size_t)n + 1);
    return 0;
}
/* A listener at a path: the socket, and its file, which is taken away where the listener ends if it
   is still the one the bind made (1962): its device and number, or on Windows the time it was made. */
typedef struct { sg_listener l; void* path; uint64_t a, b; } sg_unix_listener;
static bool sg_unix_id(const void* path, uint64_t* a, uint64_t* b) {
#if defined(_WIN32)
    WIN32_FILE_ATTRIBUTE_DATA data;
    if (!GetFileAttributesExW((const wchar_t*)path, GetFileExInfoStandard, &data)) return false;
    *a = data.ftCreationTime.dwHighDateTime;
    *b = data.ftCreationTime.dwLowDateTime;
#else
    struct stat info;
    if (lstat((const char*)path, &info) != 0) return false;
    *a = (uint64_t)info.st_dev;
    *b = (uint64_t)info.st_ino;
#endif
    return true;
}
static inline void sg_drop_unix_listener(sg_unix_listener* u) {
    if (u->l.fd >= 0) sg_net_close(u->l.fd);
    u->l.fd = -1;
    if (!u->path) return;
    uint64_t a, b;
    if (sg_unix_id(u->path, &a, &b) && a == u->a && b == u->b) {
#if defined(_WIN32)
        DeleteFileW((const wchar_t*)u->path);
#else
        unlink((const char*)u->path);
#endif
    }
    free(u->path);
    u->path = NULL;
}
static inline sg_unix_listener sg_move_unix_listener(sg_unix_listener* u) {
    sg_unix_listener out = *u;
    u->l.fd = -1;
    u->path = NULL;
    return out;
}
/* `UnixListener.bind(path)`: a file there already is `AddressInUse`, as the system says. */
static int sg_net_unix_bind(sg_str path, sg_unix_listener* out) {
    sg_sockaddr_un at;
    socklen_t len = 0;
    int code = sg_unix_at(path, &at, &len);
    if (code) return code;
    int fd = sg_net_socket(AF_UNIX, false);
    if (fd < 0) return sg_net_error();
    if (bind(SG_SOCK(fd), (struct sockaddr*)&at, len) != 0 || listen(SG_SOCK(fd), SOMAXCONN) != 0) {
        code = sg_net_error();
        sg_net_close(fd);
        return code;
    }
#if defined(_WIN32)
    void* name = sg_wide(path, &code);
#else
    void* name = sg_path(path, &code);
#endif
    *out = (sg_unix_listener){ { fd, 0, 1 }, NULL, 0, 0 };
    if (name && sg_unix_id(name, &out->a, &out->b)) out->path = name;
    else free(name);
    return 0;
}
/* A connection to the listener at a path, made at once: nothing is looked up and nothing goes over
   the network. One that is not ready yet is waited for; a listener with no room left refuses, on
   Linux too, where its EAGAIN is said as macOS says it (`ConnectionRefused`), and so does a file that
   is not a socket. `nb`: the socket does not block after it. */
static int sg_net_unix_dial(sg_str path, int* out, bool nb) {
    sg_sockaddr_un at;
    socklen_t len = 0;
    int code = sg_unix_at(path, &at, &len);
    if (code) return code;
#if defined(_WIN32)
    int fd = sg_net_socket(AF_UNIX, false);
    if (fd < 0) return sg_net_error();
    if (connect(SG_SOCK(fd), (struct sockaddr*)&at, len) != 0) {
        code = sg_net_error();
        sg_net_close(fd);
        /* Windows refuses a path where nothing is; Linux and macOS say nothing is there. */
        if (code == WSAECONNREFUSED) {
            int c = 0;
            wchar_t* w = sg_wide(path, &c);
            if (w && GetFileAttributesW(w) == INVALID_FILE_ATTRIBUTES && GetLastError() == ERROR_FILE_NOT_FOUND) code = ERROR_FILE_NOT_FOUND;
            free(w);
        }
        return code;
    }
    if (nb) sg_net_nonblock(fd);
#else
    int fd = sg_net_socket(AF_UNIX, true);
    if (fd < 0) return sg_os_error();
    while (connect(fd, (struct sockaddr*)&at, len) != 0) {
        if (errno == EINTR) continue;
        /* A file that is not a socket has nobody listening at it: Linux says so, macOS says ENOTSOCK. */
        code = errno == EAGAIN || errno == ENOTSOCK ? ECONNREFUSED : errno;
        if (code == EINPROGRESS) code = sg_net_poll(fd, true);
        if (!code) code = sg_net_made(fd);
        if (code) { sg_net_close(fd); return code; }
        break;
    }
    if (!nb) fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) & ~O_NONBLOCK);
#endif
    *out = fd;
    return 0;
}
static int sg_net_unix_connect(sg_str path, sg_socket* out) {
    int fd = -1;
    int code = sg_net_unix_dial(path, &fd, false);
    if (!code) *out = (sg_socket){ fd, false };
    return code;
}
/* A datagram socket of `UdpSocket` is a number of the system, as the language's own module keeps
   it. It blocks until an async call first uses it (see `sg_udp_nonblock`), so a call that is not
   async is one call of the system; every call still waits with `poll` when the socket is not
   ready, so the two kinds of call share a socket. An address comes as the module gives it: whether it is v6, the high and the low 64 bits
   of the host (a v4 host is the last 32 of `low`), the port, and the zone of a v6 host (the number of its interface, 0 for
   none). */
static inline socklen_t sg_udp_at(bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope, sg_sockaddr* at) {
    memset(at, 0, sizeof *at);
    if (v6) {
        struct sockaddr_in6* a = (struct sockaddr_in6*)at;
        a->sin6_family = AF_INET6;
        a->sin6_port = htons((uint16_t)port);
        a->sin6_scope_id = scope;
        for (int i = 0; i < 8; i++) {
            a->sin6_addr.s6_addr[i] = (uint8_t)(high >> (56 - 8 * i));
            a->sin6_addr.s6_addr[8 + i] = (uint8_t)(low >> (56 - 8 * i));
        }
        return sizeof *a;
    }
    struct sockaddr_in* a = (struct sockaddr_in*)at;
    a->sin_family = AF_INET;
    a->sin_port = htons((uint16_t)port);
    a->sin_addr.s_addr = htonl((uint32_t)low);
    return sizeof *a;
}
/* One try of a send of one datagram (`to` NULL: to the address of `connect`) and of a receive:
   0, SG_E_AGAIN when the socket is not ready, or the code the system gave. A datagram longer than
   the buffer is SG_E_MSGSIZE, and is gone. */
#if defined(_WIN32)
/* Windows tells of a datagram that came back as "port unreachable" by a reset of the socket: on
   a connected socket, as Linux and macOS tell it, that is a refused connection (an unconnected one
   is not told, see `sg_udp_bind`). */
static inline int sg_udp_error(void) {
    int code = sg_net_error();
    return code == WSAECONNRESET ? WSAECONNREFUSED : code;
}
static inline int sg_udp_send_now(int fd, const uint8_t* from, int64_t len, const sg_sockaddr* to, socklen_t to_len, int flags) {
    int n = to ? sendto(SG_SOCK(fd), (const char*)from, sg_net_most(len), flags, (const struct sockaddr*)to, to_len) : send(SG_SOCK(fd), (const char*)from, sg_net_most(len), flags);
    if (n < 0) return sg_udp_error();
    return 0;
}
static inline int sg_udp_recv_now(int fd, uint8_t* to, int64_t len, sg_sockaddr* from, int64_t* got, int flags) {
    memset(from, 0, sizeof *from);
    int from_len = sizeof *from;
    int n = recvfrom(SG_SOCK(fd), (char*)to, sg_net_most(len), flags, (struct sockaddr*)from, &from_len);
    if (n < 0) return sg_udp_error();
    *got = n;
    return 0;
}
#else
static inline int sg_udp_send_now(int fd, const uint8_t* from, int64_t len, const sg_sockaddr* to, socklen_t to_len, int flags) {
    /* A datagram goes whole or not at all: one no call of the system takes is too long. */
    if (len > SG_CALL_MOST) return EMSGSIZE;
    ssize_t n = to ? sendto(fd, from, (size_t)len, flags, (const struct sockaddr*)to, to_len) : send(fd, from, (size_t)len, flags);
    if (n < 0) return errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
    return 0;
}
static inline int sg_udp_recv_now(int fd, uint8_t* to, int64_t len, sg_sockaddr* from, int64_t* got, int flags) {
    /* With no room at all macOS gives 0 at once and leaves the datagram where it is, for every
       receive after it to find again: one byte of our own is the room then, and a datagram that
       puts a byte there is too long, as Linux says of it (and takes it, unless it was a peek).
       No datagram is longer than one call takes, so more room than that is not shown. */
    uint8_t none = 0;
    struct iovec part = { len > 0 ? to : &none, len > 0 ? sg_call_most(len) : 1 };
    struct msghdr m;
    memset(&m, 0, sizeof m);
    memset(from, 0, sizeof *from);
    m.msg_name = from;
    m.msg_namelen = sizeof *from;
    m.msg_iov = &part;
    m.msg_iovlen = 1;
    ssize_t n = recvmsg(fd, &m, flags);
    if (n < 0) return errno == EWOULDBLOCK ? EAGAIN : sg_os_error();
    if ((m.msg_flags & MSG_TRUNC) || n > len) return EMSGSIZE;
    *got = n;
    return 0;
}
#endif
/* `conn.reader(limit)`: a reader of the connection, which it borrows (see `sg_reader`). Its block
   starts at 4 KB and doubles as it fills (1736). */
static sg_reader sg_net_reader(sg_socket* s, int64_t limit, const char* loc) {
    if (limit < 1) {
        SG_PANIC_START();
        fprintf(stderr, "panic: the longest line of a reader is at least 1 byte, and this is %lld\n", (long long)limit);
        sg_die(loc);
    }
    uint8_t* block = malloc(4096);
    if (!block) abort();
    return (sg_reader){ .block = block, .sock = s, .cap = 4096, .limit = limit, .fd = s->fd };
}
