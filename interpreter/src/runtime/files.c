#if defined(_WIN32)
#include <sddl.h>
#include <winioctl.h>
#pragma comment(lib, "advapi32")
#define SG_SHARE_ALL (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
/* A handle of the file or the folder itself, a link not followed. */
static HANDLE sg_win_itself(const wchar_t* name, DWORD access, DWORD share) {
    return CreateFileW(name, access, share, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
}
/* Whether the two paths name one file: a rename onto it is no move. */
static bool sg_win_same(const wchar_t* a, const wchar_t* b) {
    HANDLE x = sg_win_itself(a, 0, SG_SHARE_ALL);
    if (x == INVALID_HANDLE_VALUE) return false;
    HANDLE y = sg_win_itself(b, 0, SG_SHARE_ALL);
    BY_HANDLE_FILE_INFORMATION i, j;
    bool same = y != INVALID_HANDLE_VALUE && GetFileInformationByHandle(x, &i) && GetFileInformationByHandle(y, &j) && i.dwVolumeSerialNumber == j.dwVolumeSerialNumber && i.nFileIndexHigh == j.nFileIndexHigh && i.nFileIndexLow == j.nFileIndexLow;
    CloseHandle(x);
    if (y != INVALID_HANDLE_VALUE) CloseHandle(y);
    return same;
}
/* Deletes what the handle is of: the name goes at once, even while another program has the file
   open (POSIX semantics, from Windows 10 1809), and a file that may only be read goes too, as on
   Linux and macOS. A file system without POSIX semantics (FAT) deletes it the old way. */
static int sg_win_delete_handle(HANDLE h) {
    FILE_DISPOSITION_INFO_EX ex = { FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE };
    if (SetFileInformationByHandle(h, FileDispositionInfoEx, &ex, sizeof ex)) return 0;
    FILE_DISPOSITION_INFO plain = { TRUE };
    return SetFileInformationByHandle(h, FileDispositionInfo, &plain, sizeof plain) ? 0 : sg_win_error();
}
/* Deletes the file, a link itself and not what it points to; a folder is `IsDirectory`. */
static int sg_fs_delete(sg_str path) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    HANDLE h = sg_win_itself(name, DELETE, SG_SHARE_ALL);
    if (h == INVALID_HANDLE_VALUE) code = sg_win_refine(name, sg_win_error());
    else {
        BY_HANDLE_FILE_INFORMATION info;
        if (GetFileInformationByHandle(h, &info) && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !(info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) code = ERROR_DIRECTORY_NOT_SUPPORTED;
        else code = sg_win_delete_handle(h);
        CloseHandle(h);
    }
    free(name);
    return code;
}
/* A rename that takes the place of `to` while another handle has it open, or while it may only be
   read, as `rename` does on Linux and macOS (POSIX semantics, from Windows 10 1809): what
   `MoveFileExW` refuses as `ERROR_ACCESS_DENIED`. Rust's `fs::rename` does the same. The code of
   the system, or 0. */
static int sg_win_rename_over(const wchar_t* from, const wchar_t* to) {
    HANDLE h = sg_win_itself(from, DELETE, SG_SHARE_ALL);
    if (h == INVALID_HANDLE_VALUE) return sg_win_error();
    DWORD full = GetFullPathNameW(to, 0, NULL, NULL);
    if (full == 0) { int code = sg_win_error(); CloseHandle(h); return code; }
    size_t size = sizeof(FILE_RENAME_INFO) + (size_t)full * sizeof(wchar_t);
    FILE_RENAME_INFO* info = calloc(1, size);
    if (!info) abort();
    DWORD got = GetFullPathNameW(to, full, info->FileName, NULL);
    int code = 0;
    if (got == 0 || got >= full) code = got == 0 ? sg_win_error() : ERROR_FILENAME_EXCED_RANGE;
    else {
        info->Flags = FILE_RENAME_FLAG_REPLACE_IF_EXISTS | FILE_RENAME_FLAG_POSIX_SEMANTICS;
        info->RootDirectory = NULL;
        info->FileNameLength = got * (DWORD)sizeof(wchar_t);
        if (!SetFileInformationByHandle(h, FileRenameInfoEx, info, (DWORD)size)) code = sg_win_error();
    }
    free(info);
    CloseHandle(h);
    return code;
}
/* A rename. Without `replace` a target that is there is `AlreadyExists`, told in the same step of
   the system as the rename. With it, a target another handle has open is replaced too, as on Linux
   and macOS; a file system without POSIX semantics (FAT) keeps the code `MoveFileExW` gave. */
static int sg_fs_move(sg_str from, sg_str to, bool replace) {
    int code = 0;
    wchar_t* a = sg_wide(from, &code);
    if (!a) return code;
    wchar_t* b = sg_wide(to, &code);
    if (!b) { free(a); return code; }
    if (!replace && sg_win_same(a, b)) code = ERROR_ALREADY_EXISTS;
    else if (!MoveFileExW(a, b, replace ? MOVEFILE_REPLACE_EXISTING : 0)) {
        code = sg_win_error();
        if (replace && code == ERROR_ACCESS_DENIED) {
            int again = sg_win_rename_over(a, b);
            if (again == 0 || again == ERROR_DIR_NOT_EMPTY) code = again;
        }
        if (code != 0) code = sg_win_refine(a, code);
    }
    free(a);
    free(b);
    return code;
}
/* What the file holds into a new file, with its attributes: `CopyFileExW`, which removes a target
   it could not write whole. A target that is there is `AlreadyExists`, a folder `IsDirectory`. */
static int sg_fs_copy(sg_str from, sg_str to) {
    int code = 0;
    wchar_t* a = sg_wide(from, &code);
    if (!a) return code;
    wchar_t* b = sg_wide(to, &code);
    if (!b) { free(a); return code; }
    DWORD attributes = GetFileAttributesW(a);
    if (attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY)) code = ERROR_DIRECTORY_NOT_SUPPORTED;
    else if (!CopyFileExW(a, b, NULL, NULL, NULL, COPY_FILE_FAIL_IF_EXISTS)) code = sg_win_refine(a, sg_win_error());
    free(a);
    free(b);
    return code;
}
static int sg_fs_mkdir(sg_str path) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    if (!CreateDirectoryW(name, NULL)) code = sg_win_refine(name, sg_win_error());
    free(name);
    return code;
}
static int sg_fs_rmdir(sg_str path) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    if (!RemoveDirectoryW(name)) code = sg_win_refine(name, sg_win_error());
    free(name);
    return code;
}
/* `Directory.sync(path)`: Windows keeps the names of a folder with the files themselves, so only
   a path that is not a folder is told. */
static int sg_fs_sync_dir(sg_str path) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    DWORD kind = GetFileAttributesW(name);
    if (kind == INVALID_FILE_ATTRIBUTES) code = sg_win_refine(name, sg_win_error());
    else if (!(kind & FILE_ATTRIBUTE_DIRECTORY)) code = SG_E_NOT_DIR;
    free(name);
    return code;
}
/* The path made whole, with `\\?\` in front: the paths inside it may grow long. */
static wchar_t* sg_win_verbatim(const wchar_t* name) {
    if (wcsncmp(name, L"\\\\?\\", 4) == 0) {
        wchar_t* same = malloc((wcslen(name) + 1) * sizeof(wchar_t));
        if (!same) abort();
        wcscpy(same, name);
        return same;
    }
    DWORD full = GetFullPathNameW(name, 0, NULL, NULL);
    wchar_t* whole = malloc(((size_t)full + 8) * sizeof(wchar_t));
    if (!whole) abort();
    bool share = name[0] == L'\\' && name[1] == L'\\';
    wcscpy(whole, share ? L"\\\\?\\UNC" : L"\\\\?\\");
    size_t front = wcslen(whole);
    DWORD got = full ? GetFullPathNameW(name, full, whole + front, NULL) : 0;
    if (got == 0 || got >= full) { wcscpy(whole, name); return whole; }
    if (share) memmove(whole + front, whole + front + 1, (wcslen(whole + front + 1) + 1) * sizeof(wchar_t));
    size_t n = wcslen(whole);
    while (n > front && (whole[n - 1] == L'\\' || whole[n - 1] == L'/')) whole[--n] = 0;
    return whole;
}
/* Removes all that the folder `path` holds, whose handle the caller keeps open without letting
   others delete or rename it: no folder on the way can be swapped for a link while this works.
   Each name inside is opened itself, a link not followed: a link or a junction is removed, not
   what it points to. What another program removed first is no error. */
static int sg_win_clear(const wchar_t* path) {
    size_t n = wcslen(path);
    wchar_t* pattern = malloc((n + 3) * sizeof(wchar_t));
    if (!pattern) abort();
    wcscpy(pattern, path);
    wcscpy(pattern + n, L"\\*");
    WIN32_FIND_DATAW found;
    HANDLE search = FindFirstFileExW(pattern, FindExInfoBasic, &found, FindExSearchNameMatch, NULL, FIND_FIRST_EX_LARGE_FETCH);
    free(pattern);
    if (search == INVALID_HANDLE_VALUE) return sg_win_error();
    int code = 0;
    do {
        const wchar_t* name = found.cFileName;
        if (name[0] == L'.' && (name[1] == 0 || (name[1] == L'.' && name[2] == 0))) continue;
        size_t m = wcslen(name);
        wchar_t* child = malloc((n + m + 2) * sizeof(wchar_t));
        if (!child) abort();
        wcscpy(child, path);
        child[n] = L'\\';
        wcscpy(child + n + 1, name);
        HANDLE h = sg_win_itself(child, DELETE | FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE);
        if (h == INVALID_HANDLE_VALUE) {
            DWORD error = GetLastError();
            free(child);
            if (error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND) continue;
            code = (int)error;
            break;
        }
        BY_HANDLE_FILE_INFORMATION info;
        if (!GetFileInformationByHandle(h, &info)) code = sg_win_error();
        else if ((info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && !(info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) code = sg_win_clear(child);
        if (!code) code = sg_win_delete_handle(h);
        CloseHandle(h);
        free(child);
        if (code) break;
    } while (FindNextFileW(search, &found));
    if (!code && GetLastError() != ERROR_NO_MORE_FILES) code = sg_win_error();
    FindClose(search);
    return code;
}
/* A folder and all it holds; a path that is a link, or a file, is `NotDirectory`. */
static int sg_fs_remove_all(sg_str path) {
    int code = 0;
    wchar_t* written = sg_wide(path, &code);
    if (!written) return code;
    wchar_t* name = sg_win_verbatim(written);
    HANDLE h = sg_win_itself(name, DELETE | FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE);
    BY_HANDLE_FILE_INFORMATION info;
    if (h == INVALID_HANDLE_VALUE) code = sg_win_refine(written, sg_win_error());
    else if (!GetFileInformationByHandle(h, &info)) code = sg_win_error();
    else if (!(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) || (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) code = ERROR_DIRECTORY;
    else {
        code = sg_win_clear(name);
        if (!code) code = sg_win_delete_handle(h);
    }
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
    free(name);
    free(written);
    return code;
}
/* A name in a folder: its bytes, ended by a zero, and its kind (0 a file, 1 a folder, 2 a link,
   3 anything else). */
typedef struct { char* name; int64_t len; uint8_t kind; } sg_fs_entry;
/* In the order of the bytes, a name before a longer one it starts. */
static int sg_fs_order(const void* x, const void* y) {
    const sg_fs_entry* a = x;
    const sg_fs_entry* b = y;
    int64_t n = a->len < b->len ? a->len : b->len;
    int c = memcmp(a->name, b->name, (size_t)n);
    return c ? c : (a->len > b->len) - (a->len < b->len);
}
/* The names in the folder, without `.` and `..`, in the order of their bytes of UTF-8. A
   symbolic link and a junction are links. */
static int sg_fs_list(sg_str path, sg_fs_entry** out, int64_t* count) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    size_t n = wcslen(name);
    wchar_t* pattern = malloc((n + 3) * sizeof(wchar_t));
    if (!pattern) abort();
    wcscpy(pattern, name);
    wcscpy(pattern + n, n > 0 && (name[n - 1] == L'\\' || name[n - 1] == L'/') ? L"*" : L"\\*");
    WIN32_FIND_DATAW found;
    HANDLE search = FindFirstFileExW(pattern, FindExInfoBasic, &found, FindExSearchNameMatch, NULL, FIND_FIRST_EX_LARGE_FETCH);
    free(pattern);
    if (search == INVALID_HANDLE_VALUE) {
        code = sg_win_error();
        DWORD attributes = GetFileAttributesW(name);
        if (attributes != INVALID_FILE_ATTRIBUTES && !(attributes & FILE_ATTRIBUTE_DIRECTORY)) code = ERROR_DIRECTORY;
        else code = sg_win_refine(name, code);
        free(name);
        return code;
    }
    free(name);
    sg_fs_entry* entries = NULL;
    int64_t k = 0, cap = 0;
    do {
        const wchar_t* d = found.cFileName;
        if (d[0] == L'.' && (d[1] == 0 || (d[1] == L'.' && d[2] == 0))) continue;
        DWORD a = found.dwFileAttributes;
        bool link = (a & FILE_ATTRIBUTE_REPARSE_POINT) && (found.dwReserved0 == IO_REPARSE_TAG_SYMLINK || found.dwReserved0 == IO_REPARSE_TAG_MOUNT_POINT);
        int kind = link ? 2 : (a & FILE_ATTRIBUTE_DIRECTORY) ? 1 : (a & FILE_ATTRIBUTE_DEVICE) ? 3 : 0;
        if (k == cap) entries = sg_grow(entries, &cap, sizeof *entries, _Alignof(__typeof__(*entries)));
        int64_t len = 0;
        char* copy = sg_owned_from_wide(d, (int64_t)wcslen(d), &len);
        entries[k++] = (sg_fs_entry){ copy, len, (uint8_t)kind };
    } while (FindNextFileW(search, &found));
    if (GetLastError() != ERROR_NO_MORE_FILES) code = sg_win_error();
    FindClose(search);
    if (code) {
        for (int64_t i = 0; i < k; i++) free(entries[i].name);
        free(entries);
        return code;
    }
    if (k > 1) qsort(entries, (size_t)k, sizeof *entries, sg_fs_order);
    *out = entries;
    *count = k;
    return 0;
}
/* The kind, the size and the time of the last write in nanoseconds since 1970, of an open handle. */
static int sg_fs_status_of_handle(HANDLE h, int64_t* fields) {
    BY_HANDLE_FILE_INFORMATION info;
    if (!GetFileInformationByHandle(h, &info)) return sg_win_error();
    bool folder = info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY;
    fields[0] = folder ? 1 : GetFileType(h) == FILE_TYPE_DISK ? 0 : 3;
    fields[1] = folder ? 0 : (int64_t)(((uint64_t)info.nFileSizeHigh << 32) | info.nFileSizeLow);
    int64_t units = (int64_t)(((uint64_t)info.ftLastWriteTime.dwHighDateTime << 32) | info.ftLastWriteTime.dwLowDateTime);
    fields[2] = (units - INT64_C(116444736000000000)) * 100;
    /* The bits of the mode of Unix Windows is given as (1978): only the attribute of a file that
       may only be read, which takes the writing away from everyone. */
    bool fixed = info.dwFileAttributes & FILE_ATTRIBUTE_READONLY;
    fields[3] = folder ? (fixed ? 0555 : 0777) : (fixed ? 0444 : 0666);
    return 0;
}
/* The same of an open file (`reader.info()`, 1873). */
static int sg_fs_status_of(int fd, int64_t* fields) { return sg_fs_status_of_handle((HANDLE)(intptr_t)fd, fields); }
/* The kind, the size and the time of the last write in nanoseconds since 1970, a link followed. */
static int sg_fs_status(sg_str path, int64_t* fields) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    HANDLE h = CreateFileW(name, FILE_READ_ATTRIBUTES, SG_SHARE_ALL, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    /* A point Windows does not follow (`ERROR_CANT_ACCESS_FILE`), as the file of a socket of the
       machine: the point itself, of the kind `Other`, as a socket is on Linux and macOS. */
    bool unfollowed = false;
    if (h == INVALID_HANDLE_VALUE && GetLastError() == ERROR_CANT_ACCESS_FILE) {
        h = CreateFileW(name, FILE_READ_ATTRIBUTES, SG_SHARE_ALL, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, NULL);
        unfollowed = h != INVALID_HANDLE_VALUE;
    }
    if (h == INVALID_HANDLE_VALUE) {
        code = sg_win_refine(name, sg_win_error());
        free(name);
        return code;
    }
    free(name);
    code = sg_fs_status_of_handle(h, fields);
    if (!code && unfollowed) fields[0] = 3;
    CloseHandle(h);
    return code;
}
/* The same of the path itself, a link not followed (`File.linkInfo`, 1976): a symbolic link is of
   the kind `Link`; a point that stands for another name (a junction) and the file of a socket of
   the machine are `Other`; a point that only marks a file kept by a service (OneDrive) is the file. */
static int sg_fs_link_status(sg_str path, int64_t* fields) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    HANDLE h = sg_win_itself(name, FILE_READ_ATTRIBUTES, SG_SHARE_ALL);
    if (h == INVALID_HANDLE_VALUE) {
        code = sg_win_refine(name, sg_win_error());
        free(name);
        return code;
    }
    free(name);
    code = sg_fs_status_of_handle(h, fields);
    FILE_ATTRIBUTE_TAG_INFO tag;
    if (!code && GetFileInformationByHandleEx(h, FileAttributeTagInfo, &tag, sizeof tag) && (tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT)) {
        if (tag.ReparseTag == IO_REPARSE_TAG_SYMLINK) fields[0] = 2;
        else if ((tag.ReparseTag & 0x20000000) || tag.ReparseTag == 0x80000023) fields[0] = 3;
    }
    CloseHandle(h);
    return code;
}
/* Whether the target of a link to be made at `link` is a folder, looked for as Windows will look
   for it: a target that starts with `\` or a drive alone, any other from the folder of the link. */
static bool sg_win_target_folder(const wchar_t* target, const wchar_t* link) {
    bool alone = target[0] == L'\\' || (target[0] && target[1] == L':');
    const wchar_t* end = NULL;
    for (const wchar_t* c = link; *c; c++) if (*c == L'\\' || *c == L'/') end = c;
    DWORD attributes;
    if (alone || !end) attributes = GetFileAttributesW(target);
    else {
        size_t front = (size_t)(end - link) + 1, n = wcslen(target);
        wchar_t* seen = malloc((front + n + 1) * sizeof(wchar_t));
        if (!seen) abort();
        memcpy(seen, link, front * sizeof(wchar_t));
        memcpy(seen + front, target, (n + 1) * sizeof(wchar_t));
        attributes = GetFileAttributesW(seen);
        free(seen);
    }
    return attributes != INVALID_FILE_ATTRIBUTES && (attributes & FILE_ATTRIBUTE_DIRECTORY);
}
/* `File.createLink(target, path)` (1973): a symbolic link, made without the right of an
   administrator where Windows lets a user do so (the mode of a developer; without it the call is
   `PermissionDenied`), and of a folder when the target is one. The `/` of a target is written `\`,
   which Windows follows; the target is written into the link as it is given otherwise. With
   `hard`, `File.createHardLink(existing, path)` (1974). */
static int sg_fs_link(sg_str target, sg_str path, bool hard) {
    int code = 0;
    wchar_t* b = sg_wide(path, &code);
    if (!b) return code;
    if (hard) {
        wchar_t* a = sg_wide(target, &code);
        if (!a) { free(b); return code; }
        if (!CreateHardLinkW(b, a, NULL)) code = sg_win_refine(a, sg_win_error());
        free(a);
        free(b);
        return code;
    }
    if (target.len > 0 && memchr(target.ptr, 0, (size_t)target.len)) { free(b); return ERROR_FILE_NOT_FOUND; }
    int64_t n;
    wchar_t* a = sg_name_wide(target.ptr, target.len, &n);
    for (wchar_t* c = a; *c; c++) if (*c == L'/') *c = L'\\';
    DWORD flags = SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE;
    if (sg_win_target_folder(a, b)) flags |= SYMBOLIC_LINK_FLAG_DIRECTORY;
    if (!CreateSymbolicLinkW(b, a, flags)) code = sg_win_error();
    free(a);
    free(b);
    return code;
}
/* `File.readLink(path)` (1975): what a symbolic link holds, as Go reads it: the name it
   substitutes, with `\??\C:\` given as `C:\` and `\??\UNC\` as `\\`. A path that is no link (a
   junction too) is `InvalidInput`. */
static int sg_fs_read_link(sg_str path, uint8_t** bytes, int64_t* len) {
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    HANDLE h = sg_win_itself(name, FILE_READ_ATTRIBUTES, SG_SHARE_ALL);
    if (h == INVALID_HANDLE_VALUE) { code = sg_win_refine(name, sg_win_error()); free(name); return code; }
    free(name);
    uint8_t* buffer = malloc(MAXIMUM_REPARSE_DATA_BUFFER_SIZE);
    if (!buffer) abort();
    DWORD got = 0;
    if (!DeviceIoControl(h, FSCTL_GET_REPARSE_POINT, NULL, 0, buffer, MAXIMUM_REPARSE_DATA_BUFFER_SIZE, &got, NULL)) {
        code = sg_win_error();
        if (code == ERROR_NOT_A_REPARSE_POINT) code = SG_INVALID_INPUT;
    }
    CloseHandle(h);
    uint32_t tag;
    uint16_t offset, length;
    uint32_t flags;
    if (!code) {
        memcpy(&tag, buffer, 4);
        memcpy(&offset, buffer + 8, 2);
        memcpy(&length, buffer + 10, 2);
        memcpy(&flags, buffer + 16, 4);
        if (tag != IO_REPARSE_TAG_SYMLINK || got < 20 || 20 + (DWORD)offset + length > got) code = SG_INVALID_INPUT;
    }
    if (code) { free(buffer); return code; }
    int64_t n = length / 2;
    wchar_t* w = malloc(((size_t)n + 1) * sizeof(wchar_t));
    if (!w) abort();
    memcpy(w, buffer + 20 + offset, (size_t)n * sizeof(wchar_t));
    w[n] = 0;
    free(buffer);
    wchar_t* from = w;
    /* `SYMLINK_FLAG_RELATIVE`: a relative target is given as it is. */
    if (!(flags & 1) && wcsncmp(w, L"\\??\\", 4) == 0) {
        if (n >= 6 && w[5] == L':') from = w + 4;
        else if (wcsncmp(w + 4, L"UNC\\", 4) == 0) { from = w + 6; from[0] = L'\\'; from[1] = L'\\'; }
    }
    char* text = sg_owned_from_wide(from, n - (int64_t)(from - w), len);
    free(w);
    *bytes = (uint8_t*)text;
    return 0;
}
/* `File.setPermissions(path, mode)` (1978): the bit of the owner's writing kept as the attribute of
   a file that may only be read, Go's way; Windows keeps no other. */
static int sg_fs_chmod(sg_str path, int32_t mode) {
    if (mode < 0 || mode > 07777) return SG_INVALID_INPUT;
    int code = 0;
    wchar_t* name = sg_wide(path, &code);
    if (!name) return code;
    /* Through a handle of what the path leads to, so that a link is followed as `chmod` follows it. */
    HANDLE h = CreateFileW(name, FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES, SG_SHARE_ALL, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    if (h == INVALID_HANDLE_VALUE) { code = sg_win_refine(name, sg_win_error()); free(name); return code; }
    free(name);
    FILE_BASIC_INFO info;
    if (!GetFileInformationByHandleEx(h, FileBasicInfo, &info, sizeof info)) code = sg_win_error();
    else {
        DWORD a = info.FileAttributes;
        DWORD b = (mode & 0200) ? a & ~(DWORD)FILE_ATTRIBUTE_READONLY : a | FILE_ATTRIBUTE_READONLY;
        if (b == 0) b = FILE_ATTRIBUTE_NORMAL;
        if (b != a) {
            info.FileAttributes = b;
            /* Times of 0 are left as they are. */
            info.CreationTime.QuadPart = info.LastAccessTime.QuadPart = info.LastWriteTime.QuadPart = info.ChangeTime.QuadPart = 0;
            if (!SetFileInformationByHandle(h, FileBasicInfo, &info, sizeof info)) code = sg_win_error();
        }
    }
    CloseHandle(h);
    return code;
}
/* `File.mapRead(path)` (1980): a file of the disk, opened as `openRegular` opens it, put in the
   memory of the program to be read. The handles are closed at once; the view stays until
   `sg_fs_unmap`, and while it is there Windows lets no program cut the file short. An empty file
   is put nowhere. */
static int sg_fs_map(sg_str path, uint8_t** data, int64_t* len) {
    sg_reader r = { 0 };
    int code = sg_open_regular(path, &r);
    if (code) return code;
    free(r.block);
    HANDLE h = sg_handle(r.fd);
    LARGE_INTEGER size;
    *data = NULL;
    *len = 0;
    if (!GetFileSizeEx(h, &size)) code = sg_win_error();
    else if (size.QuadPart > 0) {
        HANDLE m = CreateFileMappingW(h, NULL, PAGE_READONLY, 0, 0, NULL);
        if (!m) code = sg_win_error();
        else {
            void* p = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
            if (!p) code = sg_win_error();
            else { *data = p; *len = size.QuadPart; }
            CloseHandle(m);
        }
    }
    sg_sys_close(r.fd);
    return code;
}
static void sg_fs_unmap(uint8_t* data, int64_t len) {
    (void)len;
    if (data) UnmapViewOfFile(data);
}
/* The folder the program works in, as bytes of its own. */
static int sg_fs_current(uint8_t** bytes, int64_t* len) {
    DWORD n = GetCurrentDirectoryW(0, NULL);
    if (n == 0) return sg_win_error();
    wchar_t* w = (malloc)((size_t)n * sizeof(wchar_t));
    if (!w) abort();
    DWORD got = GetCurrentDirectoryW(n, w);
    if (got == 0 || got >= n) { (free)(w); return got == 0 ? sg_win_error() : ERROR_INSUFFICIENT_BUFFER; }
    *bytes = (uint8_t*)sg_owned_from_wide(w, (int64_t)got, len);
    (free)(w);
    return 0;
}
/* A new folder, or with `file` a new empty file, named from the template, its `XXXXXX` made
   random, that only its owner may open: its list of access has one entry, full access for the
   owner, and inherits none. */
static int sg_fs_make_temp_kept(sg_str template, bool file, uint8_t** bytes, int64_t* len, HANDLE* keep) {
    static const char letters[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    if (template.len < 6 || memcmp(template.ptr + template.len - 6, "XXXXXX", 6) != 0) return ERROR_INVALID_PARAMETER;
    PSECURITY_DESCRIPTOR descriptor = NULL;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(file ? L"D:P(A;;FA;;;OW)" : L"D:P(A;OICI;FA;;;OW)", SDDL_REVISION_1, &descriptor, NULL)) return sg_win_error();
    SECURITY_ATTRIBUTES security = { sizeof security, descriptor, FALSE };
    char* name = malloc((size_t)template.len + 1);
    if (!name) abort();
    memcpy(name, template.ptr, (size_t)template.len);
    name[template.len] = 0;
    int code = ERROR_ALREADY_EXISTS;
    for (int attempt = 0; attempt < 100 && code == ERROR_ALREADY_EXISTS; attempt++) {
        uint8_t random[6];
        sg_entropy(random, 6, "  when a folder of its own was made\n");
        for (int i = 0; i < 6; i++) name[template.len - 6 + i] = letters[random[i] % (sizeof letters - 1)];
        wchar_t* w = sg_wide((sg_str){ (const uint8_t*)name, template.len }, &code);
        if (!w) break;
        if (file) {
            /* `keep`: the file stays open, to be read and written, and goes when it is closed. */
            HANDLE h = CreateFileW(w, keep ? GENERIC_READ | GENERIC_WRITE | DELETE : GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, &security, CREATE_NEW,
                keep ? FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE : FILE_ATTRIBUTE_NORMAL, NULL);
            code = h != INVALID_HANDLE_VALUE ? 0 : sg_win_refine(w, sg_win_error());
            if (!code && keep) *keep = h;
            else if (!code) CloseHandle(h);
            if (code == ERROR_FILE_EXISTS) code = ERROR_ALREADY_EXISTS;
        } else {
            code = CreateDirectoryW(w, &security) ? 0 : sg_win_refine(w, sg_win_error());
        }
        free(w);
    }
    LocalFree(descriptor);
    if (code) { free(name); return code; }
    *bytes = (uint8_t*)name;
    *len = template.len;
    return 0;
}
static int sg_fs_make_temp(sg_str template, bool file, uint8_t** bytes, int64_t* len) {
    return sg_fs_make_temp_kept(template, file, bytes, len, NULL);
}
/* `File.openTemp()` (2076): a file made from the template that only the user can read and write,
   kept open to be read and written, which Windows deletes when its last handle is closed
   (`FILE_FLAG_DELETE_ON_CLOSE`). Its name is seen in the folder until then. */
static int sg_open_temp(sg_str template, sg_writer* out) {
    uint8_t* bytes = NULL;
    int64_t n = 0;
    HANDLE h = NULL;
    int code = sg_fs_make_temp_kept(template, true, &bytes, &n, &h);
    if (code) return code;
    free(bytes);
    *out = (sg_writer){ (int)(intptr_t)h, 0, 0, { (uint8_t*)"", 0, 0 }, 0, 0, 1 };
    return 0;
}
/* The folder for files that do not have to stay, as `GetTempPath2W` gives it where Windows has
   it (a folder of the system's own for a service), else `GetTempPathW`; without the `\` at its
   end. As long as Windows lets a path be (32767 units), as the interpreter reads it (1956). */
static int sg_fs_temp_folder(uint8_t** bytes, int64_t* len) {
    typedef DWORD (WINAPI *sg_temp_fn)(DWORD, LPWSTR);
    sg_temp_fn get = (sg_temp_fn)(void (*)(void))GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "GetTempPath2W");
    if (!get) get = GetTempPathW;
    enum { room = 32768 };
    wchar_t* w = (malloc)(sizeof(wchar_t) * (room + 1));
    if (!w) abort();
    DWORD n = get(room, w);
    if (n == 0 || n > room) { int code = n == 0 ? sg_win_error() : ERROR_INSUFFICIENT_BUFFER; (free)(w); return code; }
    if (n > 3 && w[n - 1] == L'\\') n--;
    *bytes = (uint8_t*)sg_owned_from_wide(w, (int64_t)n, len);
    (free)(w);
    return 0;
}
/* The bytes of a variable of the environment, or NULL when it is not set; names are matched
   without case, as Windows matches them. A name with `=` or a zero byte in it is no variable's
   name. The bytes are kept for the thread until it asks again. */
static const char* sg_env_variable(sg_str name, int64_t* len) {
    /* Windows keeps names of at most 32767 characters; `MultiByteToWideChar` counts in `int`. */
    if (name.len == 0 || name.len > 0x7FFFFFFF || memchr(name.ptr, 0, (size_t)name.len) || memchr(name.ptr, '=', (size_t)name.len)) return NULL;
    /* The name as Windows writes it (choice 1950). */
    int64_t n;
    wchar_t* key = sg_name_wide(name.ptr, name.len, &n);
    static _Thread_local char* held = NULL;
    DWORD size = GetEnvironmentVariableW(key, NULL, 0);
    if (size == 0) { free(key); return NULL; }
    wchar_t* value = (malloc)((size_t)size * sizeof(wchar_t));
    if (!value) abort();
    DWORD got = GetEnvironmentVariableW(key, value, size);
    free(key);
    (free)(held);
    held = sg_from_wide(value, (int64_t)(got < size ? got : 0), len);
    (free)(value);
    return held;
}
#else
#include <dirent.h>
#include <stdio.h>
#if defined(__linux__) && !defined(RENAME_NOREPLACE)
#define RENAME_NOREPLACE 1
#endif
/* Whether the two paths name one file: a rename onto it is no move, and some systems would say
   it was done. */
static bool sg_fs_same(const char* a, const char* b) {
    struct stat x, y;
    return lstat(a, &x) == 0 && lstat(b, &y) == 0 && x.st_dev == y.st_dev && x.st_ino == y.st_ino;
}
/* `unlink`; a folder is EISDIR on every system (macOS says EPERM). */
static int sg_fs_delete(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    if (unlink(name) != 0) {
        code = sg_os_error();
        struct stat info;
        if ((code == EPERM || code == EISDIR) && lstat(name, &info) == 0 && S_ISDIR(info.st_mode)) code = EISDIR;
    }
    free(name);
    return code;
}
/* A rename. Without `replace` a target that is there is EEXIST, told in the same step of the
   system as the rename. */
static int sg_fs_move(sg_str from, sg_str to, bool replace) {
    int code = 0;
    char* a = sg_path(from, &code);
    if (!a) return code;
    char* b = sg_path(to, &code);
    if (!b) { free(a); return code; }
    int failed;
    if (replace) failed = rename(a, b);
    else if (sg_fs_same(a, b)) { failed = -1; errno = EEXIST; }
#ifdef __APPLE__
    else failed = renamex_np(a, b, RENAME_EXCL);
#else
    else failed = renameat2(AT_FDCWD, a, AT_FDCWD, b, RENAME_NOREPLACE);
#endif
    code = failed ? errno : 0;
    free(a);
    free(b);
    return code;
}
/* What the file holds into a new file, which gets its permissions without the bits of setuid,
   setgid and sticky. A target that is there is EEXIST; one that could not be written whole is
   removed. */
static int sg_fs_copy(sg_str from, sg_str to) {
    int code = 0;
    char* a = sg_path(from, &code);
    if (!a) return code;
    char* b = sg_path(to, &code);
    if (!b) { free(a); return code; }
    int in = open(a, O_RDONLY | O_CLOEXEC);
    struct stat info;
    if (in < 0) code = sg_os_error();
    else if (fstat(in, &info) != 0) code = sg_os_error();
    else if (S_ISDIR(info.st_mode)) code = EISDIR;
    int out = -1;
    if (!code) {
        out = open(b, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
        if (out < 0) code = sg_os_error();
    }
    if (out >= 0) {
        uint8_t* block = malloc(65536);
        if (!block) abort();
        for (;;) {
            ssize_t got = read(in, block, 65536);
            if (got < 0) { if (errno == EINTR) continue; code = sg_os_error(); break; }
            if (got == 0) break;
            ssize_t done = 0;
            while (done < got) {
                ssize_t put = write(out, block + done, (size_t)(got - done));
                if (put < 0) { if (errno == EINTR) continue; code = sg_os_error(); break; }
                if (put == 0) { code = EIO; break; }
                done += put;
            }
            if (code) break;
        }
        free(block);
        if (!code && fchmod(out, info.st_mode & 0777) != 0) code = sg_os_error();
        if (close(out) != 0 && !code) code = sg_os_error();
        if (code) unlink(b);
    }
    if (in >= 0) close(in);
    free(a);
    free(b);
    return code;
}
static int sg_fs_mkdir(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    if (mkdir(name, 0777) != 0) code = sg_os_error();
    free(name);
    return code;
}
static int sg_fs_rmdir(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    if (rmdir(name) != 0) code = sg_os_error();
    free(name);
    return code;
}
/* `Directory.sync(path)`: the folder opened and put on the disk as a file is, so that a name
   made, renamed or removed in it stays. */
static int sg_fs_sync_dir(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = open(name, O_RDONLY | O_CLOEXEC | O_DIRECTORY);
    free(name);
    if (fd < 0) return sg_os_error();
    code = sg_sys_sync(fd, false);
    close(fd);
    return code;
}
/* Removes all that the folder `fd` holds, and closes it. Each folder inside is opened through the
   one it is in, without following a link: a link is removed, also one that takes the place of a
   folder while this works. What another program removed first is no error. */
static int sg_fs_clear(int fd) {
    DIR* folder = fdopendir(fd);
    if (!folder) { int code = sg_os_error(); close(fd); return code; }
    int code = 0;
    for (;;) {
        errno = 0;
        struct dirent* entry = readdir(folder);
        if (!entry) { code = errno; break; }
        const char* name = entry->d_name;
        if (name[0] == '.' && (name[1] == 0 || (name[1] == '.' && name[2] == 0))) continue;
        bool sub = entry->d_type == DT_DIR;
        if (entry->d_type == DT_UNKNOWN) {
            struct stat info;
            sub = fstatat(dirfd(folder), name, &info, AT_SYMLINK_NOFOLLOW) == 0 && S_ISDIR(info.st_mode);
        }
        if (sub) {
            int inner = openat(dirfd(folder), name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
            if (inner >= 0) {
                code = sg_fs_clear(inner);
                if (code) break;
                if (unlinkat(dirfd(folder), name, AT_REMOVEDIR) != 0 && errno != ENOENT) { code = sg_os_error(); break; }
                continue;
            }
            if (errno == ENOENT) continue;
            if (errno != ENOTDIR && errno != ELOOP) { code = sg_os_error(); break; }
        }
        if (unlinkat(dirfd(folder), name, 0) != 0 && errno != ENOENT) { code = sg_os_error(); break; }
    }
    closedir(folder);
    return code;
}
/* A folder and all it holds; a path that is a link, or a file, is ENOTDIR. */
static int sg_fs_remove_all(sg_str path) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    int fd = open(name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) code = errno == ELOOP ? ENOTDIR : sg_os_error();
    else {
        code = sg_fs_clear(fd);
        if (!code && rmdir(name) != 0) code = sg_os_error();
    }
    free(name);
    return code;
}
/* A name in a folder: its bytes, ended by a zero, and its kind (0 a file, 1 a folder, 2 a link,
   3 anything else). */
typedef struct { char* name; int64_t len; uint8_t kind; } sg_fs_entry;
static int sg_fs_kind(mode_t mode) {
    return S_ISREG(mode) ? 0 : S_ISDIR(mode) ? 1 : S_ISLNK(mode) ? 2 : 3;
}
/* In the order of the bytes, a name before a longer one it starts. */
static int sg_fs_order(const void* x, const void* y) {
    const sg_fs_entry* a = x;
    const sg_fs_entry* b = y;
    int64_t n = a->len < b->len ? a->len : b->len;
    int c = memcmp(a->name, b->name, (size_t)n);
    return c ? c : (a->len > b->len) - (a->len < b->len);
}
/* The names in the open folder, without `.` and `..`, in the order of their bytes; the folder is
   closed. */
static int sg_fs_list_of(DIR* folder, sg_fs_entry** out, int64_t* count) {
    int code = 0;
    sg_fs_entry* entries = NULL;
    int64_t n = 0, cap = 0;
    for (;;) {
        errno = 0;
        struct dirent* entry = readdir(folder);
        if (!entry) { code = errno; break; }
        const char* d = entry->d_name;
        if (d[0] == '.' && (d[1] == 0 || (d[1] == '.' && d[2] == 0))) continue;
        int kind = entry->d_type == DT_REG ? 0 : entry->d_type == DT_DIR ? 1 : entry->d_type == DT_LNK ? 2 : 3;
        if (entry->d_type == DT_UNKNOWN) {
            struct stat info;
            kind = fstatat(dirfd(folder), d, &info, AT_SYMLINK_NOFOLLOW) == 0 ? sg_fs_kind(info.st_mode) : 3;
        }
        if (n == cap) entries = sg_grow(entries, &cap, sizeof *entries, _Alignof(__typeof__(*entries)));
        int64_t len = (int64_t)strlen(d);
        char* copy = malloc((size_t)len + 1);
        if (!copy) abort();
        memcpy(copy, d, (size_t)len + 1);
        entries[n++] = (sg_fs_entry){ copy, len, (uint8_t)kind };
    }
    closedir(folder);
    if (code) {
        for (int64_t i = 0; i < n; i++) free(entries[i].name);
        free(entries);
        return code;
    }
    if (n > 1) qsort(entries, (size_t)n, sizeof *entries, sg_fs_order);
    *out = entries;
    *count = n;
    return 0;
}
/* The names in the folder at the path. */
static int sg_fs_list(sg_str path, sg_fs_entry** out, int64_t* count) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    DIR* folder = opendir(name);
    int error = sg_os_error();
    free(name);
    if (!folder) return error;
    return sg_fs_list_of(folder, out, count);
}
/* The kind, the size and the time of the last write in nanoseconds since 1970, of what the system
   said of a file. */
static void sg_fs_fields(const struct stat* info, int64_t* fields) {
#ifdef __APPLE__
    int64_t seconds = (int64_t)info->st_mtimespec.tv_sec, ns = (int64_t)info->st_mtimespec.tv_nsec;
#else
    int64_t seconds = (int64_t)info->st_mtim.tv_sec, ns = (int64_t)info->st_mtim.tv_nsec;
#endif
    fields[0] = sg_fs_kind(info->st_mode);
    fields[1] = (int64_t)info->st_size;
    fields[3] = (int64_t)(info->st_mode & 07777);
    if (seconds >= INT64_MAX / 1000000000) fields[2] = INT64_MAX;
    else if (seconds <= INT64_MIN / 1000000000) fields[2] = INT64_MIN;
    else fields[2] = seconds * 1000000000 + ns;
}
/* The same of an open file (`reader.info()`, 1873): `fstat`, which walks no path. */
static int sg_fs_status_of(int fd, int64_t* fields) {
    struct stat info;
    if (fstat(fd, &info) != 0) return sg_os_error();
    sg_fs_fields(&info, fields);
    return 0;
}
/* The kind, the size and the time of the last write in nanoseconds since 1970, a link followed. */
static int sg_fs_status(sg_str path, int64_t* fields) {
    int code = 0;
    /* A short path is ended by its zero byte on the stack: a question asked often allocates nothing. */
    char local[256];
    char* name = local;
    if (path.len < (int64_t)sizeof local && !(path.len > 0 && memchr(path.ptr, 0, (size_t)path.len))) {
        local[sg_name_unescape(path.ptr, path.len, (uint8_t*)local)] = 0;
    } else {
        name = sg_path(path, &code);
        if (!name) return code;
    }
    struct stat info;
    int failed;
#if defined(__linux__)
    if (sg_nowait) {
        /* 1872: a path the cache holds, looked at through a descriptor of the path alone, which
           opens nothing (a FIFO is not waited for) */
        int fd = sg_open_cached(name, O_PATH | O_CLOEXEC);
        failed = fd < 0 || fstat(fd, &info) != 0;
        int error = sg_os_error();
        if (fd >= 0) close(fd);
        if (name != local) free(name);
        if (failed) return error;
    } else
#endif
    {
    failed = stat(name, &info);
    int error = sg_os_error();
    if (name != local) free(name);
    if (failed) return error;
    }
    sg_fs_fields(&info, fields);
    return 0;
}
/* The same of the path itself, a link not followed (`File.linkInfo`, 1976): `lstat`. */
static int sg_fs_link_status(sg_str path, int64_t* fields) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    struct stat info;
    if (lstat(name, &info) != 0) code = sg_os_error();
    else sg_fs_fields(&info, fields);
    free(name);
    return code;
}
/* `File.createLink(target, path)` (1973): `symlink`, the target written into the link as it is
   given. With `hard`, `File.createHardLink(existing, path)` (1974): `linkat`, which follows no
   link, as Rust's `hard_link`. */
static int sg_fs_link(sg_str target, sg_str path, bool hard) {
    int code = 0;
    char* a = sg_path(target, &code);
    if (!a) return code;
    char* b = sg_path(path, &code);
    if (!b) { free(a); return code; }
    int failed = hard ? linkat(AT_FDCWD, a, AT_FDCWD, b, 0) : symlink(a, b);
    code = failed ? sg_os_error() : 0;
    /* A folder has no second name: `IsDirectory` on every system, where Linux and macOS say EPERM. */
    struct stat info;
    if (hard && code == EPERM && stat(a, &info) == 0 && S_ISDIR(info.st_mode)) code = EISDIR;
    free(a);
    free(b);
    return code;
}
/* `File.readLink(path)` (1975): the bytes the link holds, as bytes of its own; a path that is no
   link is `InvalidInput` (`EINVAL`). */
static int sg_fs_read_link(sg_str path, uint8_t** bytes, int64_t* len) {
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    for (size_t cap = 256;; cap *= 2) {
        char* block = malloc(cap);
        if (!block) abort();
        ssize_t n = readlink(name, block, cap);
        if (n < 0) { code = errno == EINVAL ? SG_INVALID_INPUT : sg_os_error(); free(block); break; }
        if ((size_t)n < cap) { *bytes = (uint8_t*)block; *len = (int64_t)n; break; }
        free(block);
    }
    free(name);
    return code;
}
/* `File.setPermissions(path, mode)` (1978): `chmod`, a link followed. */
static int sg_fs_chmod(sg_str path, int32_t mode) {
    if (mode < 0 || mode > 07777) return SG_INVALID_INPUT;
    int code = 0;
    char* name = sg_path(path, &code);
    if (!name) return code;
    if (chmod(name, (mode_t)mode) != 0) code = sg_os_error();
    free(name);
    return code;
}
/* `File.mapRead(path)` (1980): a regular file, opened as `openRegular` opens it, put in the memory
   of the program to be read (`mmap`). The descriptor is closed at once; the pages stay until
   `sg_fs_unmap`. An empty file is put nowhere. */
#include <sys/mman.h>
static int sg_fs_map(sg_str path, uint8_t** data, int64_t* len) {
    sg_reader r = { 0 };
    int code = sg_open_regular(path, &r);
    if (code) return code;
    free(r.block);
    struct stat info;
    *data = NULL;
    *len = 0;
    if (fstat(r.fd, &info) != 0) code = sg_os_error();
    else if (info.st_size > 0) {
        void* p = mmap(NULL, (size_t)info.st_size, PROT_READ, MAP_PRIVATE, r.fd, 0);
        if (p == MAP_FAILED) code = sg_os_error();
        else { *data = p; *len = (int64_t)info.st_size; }
    }
    close(r.fd);
    return code;
}
static void sg_fs_unmap(uint8_t* data, int64_t len) {
    if (data) munmap(data, (size_t)len);
}
/* The folder the program works in, as bytes of its own. */
static int sg_fs_current(uint8_t** bytes, int64_t* len) {
    size_t cap = 256;
    for (;;) {
        char* block = malloc(cap);
        if (!block) abort();
        if (getcwd(block, cap)) { *bytes = (uint8_t*)block; *len = (int64_t)strlen(block); return 0; }
        int code = sg_os_error();
        free(block);
        if (code != ERANGE) return code;
        cap *= 2;
    }
}
/* `mkdtemp`: a new folder that only the user can go into, named from the template; with `file`,
   `mkstemp`: a new empty file only the user may read and write, closed again. */
static int sg_fs_make_temp(sg_str template, bool file, uint8_t** bytes, int64_t* len) {
    int code = 0;
    char* name = sg_path(template, &code);
    if (!name) return code;
    if (file) {
        int fd = mkstemp(name);
        if (fd < 0) { code = sg_os_error(); free(name); return code; }
        close(fd);
    } else if (!mkdtemp(name)) { code = sg_os_error(); free(name); return code; }
    *bytes = (uint8_t*)name;
    *len = (int64_t)strlen(name);
    return 0;
}
/* `File.openTemp()` (2076): a file with no name in the folder of the template, opened to be read
   and written, which is gone when its last descriptor is closed. Linux makes it without a name
   (`O_TMPFILE`) where the file system can; elsewhere it is made from the template as `mkstemp`
   makes it, and its name taken away at once. */
static int sg_open_temp(sg_str template, sg_writer* out) {
    int code = 0;
    char* name = sg_path(template, &code);
    if (!name) return code;
    int fd = -1;
#if defined(__linux__) && defined(O_TMPFILE)
    char* slash = strrchr(name, '/');
    if (slash) {
        *slash = 0;
        do { fd = open(slash == name ? "/" : name, O_TMPFILE | O_RDWR | O_CLOEXEC, 0600); } while (fd < 0 && errno == EINTR);
        *slash = '/';
    }
#endif
    if (fd < 0) {
        fd = mkostemp(name, O_CLOEXEC);
        if (fd < 0) { code = sg_os_error(); free(name); return code; }
        unlink(name);
    }
    free(name);
    *out = (sg_writer){ fd, 0, 0, { (uint8_t*)"", 0, 0 }, 0, 0, 1 };
    return 0;
}
/* The bytes of a variable of the environment, or NULL when it is not set. A name with `=` or a
   zero byte in it is no variable's name. The program never sets one, so reading is safe on any
   thread. */
static const char* sg_env_variable(sg_str name, int64_t* len) {
    if (name.len == 0 || memchr(name.ptr, 0, (size_t)name.len) || memchr(name.ptr, '=', (size_t)name.len)) return NULL;
    /* The name as the system writes it (choice 1950). */
    char* key = malloc((size_t)name.len + 1);
    if (!key) abort();
    key[sg_name_unescape(name.ptr, name.len, (uint8_t*)key)] = 0;
    const char* value = getenv(key);
    free(key);
    if (value) *len = (int64_t)strlen(value);
    return value;
}
#endif
