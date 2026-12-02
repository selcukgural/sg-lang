/* The five values of an address the system gave, into `out`: v6 (1 or 0), high, low, port, scope. */
static inline void sg_udp_bits(const sg_sockaddr* at, uint64_t* out, int64_t n) {
    uint64_t v[5] = { 0, 0, 0, 0, 0 };
    if (at->sa.sa_family == AF_INET6) {
        const struct sockaddr_in6* a = (const struct sockaddr_in6*)at;
        v[0] = 1;
        for (int i = 0; i < 8; i++) {
            v[1] = v[1] << 8 | a->sin6_addr.s6_addr[i];
            v[2] = v[2] << 8 | a->sin6_addr.s6_addr[8 + i];
        }
        v[3] = ntohs(a->sin6_port);
        v[4] = a->sin6_scope_id;
    } else if (at->sa.sa_family == AF_INET) {
        const struct sockaddr_in* a = (const struct sockaddr_in*)at;
        v[2] = ntohl(a->sin_addr.s_addr);
        v[3] = ntohs(a->sin_port);
    }
    for (int64_t i = 0; i < 5 && i < n; i++) out[i] = v[i];
}
/* A received datagram: how many bytes, then the address it came from. */
static inline void sg_udp_got(int64_t got, const sg_sockaddr* from, uint64_t* out, int64_t n) {
    if (n > 0) out[0] = (uint64_t)got;
    if (n > 1) sg_udp_bits(from, out + 1, n - 1);
}
/* `System.udpBind`: a socket of its own, not handed to programs this one starts. */
#if defined(_WIN32)
/* Whether Windows tells of a datagram that came back as "port unreachable" (`SIO_UDP_CONNRESET`)
   or as "time to live ran out" (`SIO_UDP_NETRESET`) at the next receive. */
#ifndef SIO_UDP_CONNRESET
#define SIO_UDP_CONNRESET _WSAIOW(IOC_VENDOR, 12)
#endif
#ifndef SIO_UDP_NETRESET
#define SIO_UDP_NETRESET _WSAIOW(IOC_VENDOR, 15)
#endif
static inline void sg_udp_tell(SOCKET s, DWORD code, BOOL on) {
    DWORD got = 0;
    WSAIoctl(s, code, &on, sizeof on, NULL, 0, &got, NULL, NULL);
}
/* No other socket may take the port while this one has it (`SO_EXCLUSIVEADDRUSE`); and, as on
   Linux and macOS, a datagram that came back undelivered is not told to an unconnected socket,
   which would otherwise see the next receive fail for a send to anyone. */
static inline int sg_udp_bind(bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope, int64_t* fd) {
    sg_sockaddr at;
    socklen_t len = sg_udp_at(v6, high, low, port, scope, &at);
    sg_wsa_start();
    SOCKET s = WSASocketW(at.sa.sa_family, SOCK_DGRAM, IPPROTO_UDP, NULL, 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
    if (s == INVALID_SOCKET) return sg_net_error();
    int one = 1;
    setsockopt(s, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (const char*)&one, sizeof one);
    sg_udp_tell(s, SIO_UDP_CONNRESET, FALSE);
    sg_udp_tell(s, SIO_UDP_NETRESET, FALSE);
    sg_net_every_v6((int)(intptr_t)s, &at);
    if (bind(s, (struct sockaddr*)&at, len) != 0) {
        int code = sg_net_error();
        closesocket(s);
        return code;
    }
    *fd = (int64_t)(int)(intptr_t)s;
    return 0;
}
/* A connected socket is told of a datagram that came back as "port unreachable", as on Linux
   and macOS (a refused connection, see `sg_udp_error`). */
static inline int sg_udp_connect(int64_t fd, bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope) {
    sg_sockaddr at;
    socklen_t len = sg_udp_at(v6, high, low, port, scope, &at);
    if (connect(SG_SOCK(fd), (struct sockaddr*)&at, len) != 0) return sg_net_error();
    sg_udp_tell(SG_SOCK(fd), SIO_UDP_CONNRESET, TRUE);
    return 0;
}
#else
static inline int sg_udp_bind(bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope, int64_t* fd) {
    sg_sockaddr at;
    socklen_t len = sg_udp_at(v6, high, low, port, scope, &at);
#if defined(__linux__)
    int s = socket(at.sa.sa_family, SOCK_DGRAM | SOCK_CLOEXEC, 0);
#else
    int s = socket(at.sa.sa_family, SOCK_DGRAM, 0);
    if (s >= 0) fcntl(s, F_SETFD, FD_CLOEXEC);
#endif
    if (s < 0) return sg_os_error();
    sg_net_every_v6(s, &at);
    if (bind(s, (struct sockaddr*)&at, len) != 0) {
        int code = sg_os_error();
        close(s);
        return code;
    }
    *fd = s;
    return 0;
}
static inline int sg_udp_connect(int64_t fd, bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope) {
    sg_sockaddr at;
    socklen_t len = sg_udp_at(v6, high, low, port, scope, &at);
    while (connect((int)fd, (struct sockaddr*)&at, len) != 0) {
        if (errno != EINTR) return sg_os_error();
    }
    return 0;
}
#endif
static inline int sg_udp_send(int64_t fd, const uint8_t* from, int64_t len, bool to, bool v6, uint64_t high, uint64_t low, int32_t port, uint32_t scope) {
    sg_sockaddr at;
    socklen_t at_len = to ? sg_udp_at(v6, high, low, port, scope, &at) : 0;
    for (;;) {
        int code = sg_udp_send_now((int)fd, from, len, to ? &at : NULL, at_len, 0);
        if (code == SG_E_INTR) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll((int)fd, true))) return code;
    }
}
static inline int sg_udp_recv(int64_t fd, uint8_t* to, int64_t len, uint64_t* out, int64_t n, bool peek) {
    sg_sockaddr from;
    for (;;) {
        int64_t got = 0;
        int code = sg_udp_recv_now((int)fd, to, len, &from, &got, peek ? MSG_PEEK : 0);
        if (!code) {
            sg_udp_got(got, &from, out, n);
            return 0;
        }
        if (code == SG_E_INTR) continue;
        if (code != SG_E_AGAIN) return code;
        if ((code = sg_net_poll((int)fd, false))) return code;
    }
}
/* `System.udpAdopt`: a socket the program made itself, taken as `sg_udp_bind` makes one (not handed
   to programs this one starts; on Windows, not told of a datagram that came back while it is not
   connected); whether it is v6. `InvalidInput` for a handle that is not a datagram socket of v4 or v6,
   which is left as it was. A socket that blocks or one that does not are both used as they are,
   since every call waits with `poll` when it is not ready. */
static inline int sg_udp_adopt(int64_t fd, bool* v6) {
    int kind = 0;
    socklen_t kind_len = sizeof kind;
    sg_sockaddr at;
    memset(&at, 0, sizeof at);
    socklen_t len = sizeof at;
#if defined(_WIN32)
    sg_wsa_start();
    if (fd < 0 || getsockopt(SG_SOCK(fd), SOL_SOCKET, SO_TYPE, (char*)&kind, &kind_len) != 0 || kind != SOCK_DGRAM) return SG_INVALID_INPUT;
    if (getsockname(SG_SOCK(fd), (struct sockaddr*)&at, &len) != 0) {
        /* A socket not bound yet has no name on Windows (Linux and macOS give 0.0.0.0:0): its
           family is in what Winsock says of its protocol. */
        WSAPROTOCOL_INFOW info;
        int info_len = sizeof info;
        if (getsockopt(SG_SOCK(fd), SOL_SOCKET, SO_PROTOCOL_INFOW, (char*)&info, &info_len) == 0) at.sa.sa_family = (ADDRESS_FAMILY)info.iAddressFamily;
    }
    if (at.sa.sa_family != AF_INET && at.sa.sa_family != AF_INET6) return SG_INVALID_INPUT;
    if (!SetHandleInformation((HANDLE)SG_SOCK(fd), HANDLE_FLAG_INHERIT, 0)) return (int)GetLastError();
    sg_sockaddr peer;
    socklen_t peer_len = sizeof peer;
    sg_udp_tell(SG_SOCK(fd), SIO_UDP_CONNRESET, getpeername(SG_SOCK(fd), (struct sockaddr*)&peer, &peer_len) == 0);
    sg_udp_tell(SG_SOCK(fd), SIO_UDP_NETRESET, FALSE);
#else
    if (fd < 0 || fd > 0x7fffffff || getsockopt((int)fd, SOL_SOCKET, SO_TYPE, &kind, &kind_len) != 0 || kind != SOCK_DGRAM) return SG_INVALID_INPUT;
    if (getsockname((int)fd, (struct sockaddr*)&at, &len) != 0 || (at.sa.sa_family != AF_INET && at.sa.sa_family != AF_INET6)) return SG_INVALID_INPUT;
    if (fcntl((int)fd, F_SETFD, FD_CLOEXEC) != 0) return sg_os_error();
#endif
    *v6 = at.sa.sa_family == AF_INET6;
    return 0;
}
/* `System.interfaceIndex`: the number of the network interface of that name, 0 for none. */
static inline uint32_t sg_udp_interface(sg_str name) {
    char text[256];
    if (name.len < 1 || name.len > 255 || memchr(name.ptr, 0, (size_t)name.len)) return 0;
    memcpy(text, name.ptr, (size_t)name.len);
    text[name.len] = 0;
    return (uint32_t)if_nametoindex(text);
}
/* `System.socketAddress` and `System.streamAddress`: false when the socket has no such address. */
static inline bool sg_udp_name(int fd, bool remote, uint64_t* out, int64_t n) {
    sg_sockaddr at;
    memset(&at, 0, sizeof at);
    socklen_t len = sizeof at;
    int r = remote ? getpeername(SG_SOCK(fd), (struct sockaddr*)&at, &len) : getsockname(SG_SOCK(fd), (struct sockaddr*)&at, &len);
    if (r != 0) return false;
    sg_udp_bits(&at, out, n);
    return true;
}
/* The host of `System.lookup`, ended by a zero byte: false for one no name can be. */
static inline bool sg_udp_host(sg_str host, char out[256]) {
    if (host.len < 1 || host.len > 255 || memchr(host.ptr, 0, (size_t)host.len)) return false;
    memcpy(out, host.ptr, (size_t)host.len);
    out[host.len] = 0;
    return true;
}
/* The addresses a lookup found, three numbers each, into `out` when it is not NULL; how many
   numbers. */
static inline int64_t sg_udp_found(const sg_addrinfo* list, uint64_t* out) {
    int64_t n = 0;
    for (const sg_addrinfo* a = list; a; a = a->ai_next) {
        if (a->ai_family != AF_INET && a->ai_family != AF_INET6) continue;
        sg_sockaddr at;
        memset(&at, 0, sizeof at);
        memcpy(&at, a->ai_addr, a->ai_addrlen <= sizeof at ? a->ai_addrlen : sizeof at);
        uint64_t bits[4];
        sg_udp_bits(&at, bits, 4);
        if (out) {
            out[n] = bits[0];
            out[n + 1] = bits[1];
            out[n + 2] = bits[2];
        }
        n += 3;
    }
    return n;
}
