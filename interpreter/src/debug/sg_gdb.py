# How gdb shows the values of a program compiled by sg: a text as its text, a list as its
# items, a map as its keys and values, an optional value as `null` or the value, a `Result` as
# `Ok(...)` or `Error(...)`, a struct with the names of its fields.
#
#     (gdb) source /path/to/sg_gdb.py
#
# or the same line in `~/.gdbinit`, or `gdb -iex "source /path/to/sg_gdb.py" ./program`. It
# reads the C types sg writes (`sg_string`, `sg_L_int`, `S_Point`, ...) by their names, and
# nothing of the program is called: every value is read from memory, a bounded number of bytes
# and of items, and what cannot be read, or cannot be what its type says (a variable not yet
# given its value, a pointer to nowhere), is shown as `<invalid>`.
#
# The limits, which a session may change (`set print elements` bounds the items gdb writes
# too, as for any array):
#
#     (gdb) set sg-max-text 4096
#     (gdb) set sg-max-children 100000
#
# Two things the types of C do not say, and a command for each: `sg-rc <expression>` gives the
# counts in front of a `shared` value, which is a plain pointer in C, and `sg-char <expression>`
# the `char` a number is, a `char` being a `uint32_t` as a `uint` is (inside a list, an array,
# a map or a `char?` it is shown as a character, since their types name it). A value that was
# moved out is told only of an enum and a `Result`; a moved text, list or map is left empty or
# as it was. `print /r` shows a value as the C has it.
#
# `sg-locals` shows the parameters and the variables of the frame without what the C computes
# on the way (`sg_t4`): `info args`, and `info locals` with the names that start as a name of
# SG does.

import re

import gdb
import gdb.printing

INVALID = "<invalid>"

# No address of a program is longer than this.
_MOST = 1 << 48
# The tag of an enum or a `Result` whose value was moved out.
_MOVED = 255


class _Limit(gdb.Parameter):
    """A limit of this file, set with `set` and shown with `show`."""

    def __init__(self, name, value, doc):
        self.__doc__ = doc
        self.set_doc = doc
        self.show_doc = doc
        super(_Limit, self).__init__(name, gdb.COMMAND_DATA, gdb.PARAM_ZINTEGER)
        self.value = value

    def most(self):
        value = self.value
        return value if isinstance(value, int) and value > 0 else 0


# The bytes of a text that are shown, and the items of a list, an array, a slice, a map or a
# set that are given as children. The lengths that are shown are the real ones.
MAX_TEXT = _Limit("sg-max-text", 200, "The bytes of a text of sg that are shown.")
MAX_CHILDREN = _Limit("sg-max-children", 1000, "The items of a list, an array, a slice, a map or a set of sg that are shown.")


class _Invalid(Exception):
    """The value cannot be what its type says."""


def _read(address, count):
    """`count` bytes of the program's memory, all of them or none."""
    if count == 0:
        return b""
    if address == 0 or address >= _MOST or count < 0:
        raise _Invalid("address")
    return bytes(gdb.selected_inferior().read_memory(address, count))


def _shown(text):
    """A text as gdb can write it: as it is where the terminal takes its letters, with the
    letters that are not ASCII as `\\u{...}` where it does not."""
    try:
        charset = gdb.host_charset()
        if charset == "auto":
            charset = "utf-8"
        text.encode(charset)
        return text
    except Exception:  # noqa: BLE001
        return "".join(letter if ord(letter) < 128 else "\\u{%x}" % ord(letter) for letter in text)


def _quoted(data, cut):
    """Bytes of UTF-8 as sg writes a text inside a value: in quotes, with its escapes."""
    if cut:
        # A character cut in the middle is left out, not shown as a wrong one.
        at, back = len(data) - 1, 0
        while at >= 0 and back < 3 and (data[at] & 0xC0) == 0x80:
            at -= 1
            back += 1
        if at >= 0 and data[at] >= 0xC0:
            need = 2 if data[at] < 0xE0 else 3 if data[at] < 0xF0 else 4
            if back + 1 < need:
                data = data[:at]
    out = ['"']
    for letter in data.decode("utf-8", "replace"):
        code = ord(letter)
        if letter in ('"', "\\"):
            out.append("\\" + letter)
        elif letter == "\n":
            out.append("\\n")
        elif letter == "\t":
            out.append("\\t")
        elif letter == "\r":
            out.append("\\r")
        elif code == 0:
            out.append("\\0")
        elif code < 32 or code == 127:
            out.append("\\u{%x}" % code)
        else:
            out.append(letter)
    out.append('"...' if cut else '"')
    return _shown("".join(out))


def _char(code):
    """A `char` as sg writes one inside a value."""
    if code > 0x10FFFF or 0xD800 <= code < 0xE000:
        return INVALID
    letter = chr(code)
    if letter in ("'", "\\"):
        return "'\\%s'" % letter
    if letter == "\n":
        return "'\\n'"
    if letter == "\t":
        return "'\\t'"
    if letter == "\r":
        return "'\\r'"
    if code == 0:
        return "'\\0'"
    if code < 32 or code == 127:
        return "'\\u{%x}'" % code
    return _shown("'%s'" % letter)


def _name(ty):
    """The name of a C type: of the typedef, or of the struct."""
    ty = ty.unqualified()
    return ty.name or getattr(ty, "tag", None) or ""


def _has_field(val, name):
    try:
        return any(field.name == name for field in val.type.strip_typedefs().fields())
    except Exception:  # noqa: BLE001
        return False


def _text(val, owned):
    """A `sg_string` (`owned`) or a `sg_str` in words."""
    length = int(val["len"])
    if not owned and length == -1:
        # A text that may be missing, and is.
        return "null"
    if length < 0 or length >= _MOST:
        return INVALID
    if owned:
        room = int(val["cap"])
        # A text the program's own bytes hold (a constant) has no room of its own: 0.
        if room < 0 or room >= _MOST or (room > 0 and length > room):
            return INVALID
    shown = min(length, MAX_TEXT.most())
    start = int(val["ptr"])
    data = _read(start, shown)
    if shown < length:
        # The last byte of a text can be read, as the first ones can.
        _read(start + length - 1, 1)
    quoted = _quoted(data, shown < length)
    # The length is said only of a text that is not shown whole.
    return "%s len=%d" % (quoted, length) if shown < length else quoted


class _Printer(object):
    """What the printers share: the value, the name of its type, and a `to_string` that says
    `<invalid>` rather than fail, whatever it met."""

    def __init__(self, val, name):
        self.val = val
        self.name = name

    def to_string(self):
        try:
            return self.said()
        except Exception:  # noqa: BLE001: nothing a value holds may stop the debugger
            return INVALID


class TextPrinter(_Printer):
    """A `string` (`sg_string`: `ptr`, `len`, `cap`) or a look at one (`sg_str`: `ptr`, `len`)."""

    def said(self):
        return _text(self.val, self.name == "sg_string")


_CHAR = []


def _char_type():
    """The type gdb shows as a character of Unicode: a `char` of sg is a `uint32_t` in C. C
    has no name for it, so it is asked for as C++ names it; None where gdb has none."""
    if not _CHAR:
        found = None
        try:
            found = gdb.lookup_type("char32_t")
        except Exception:  # noqa: BLE001
            try:
                language = gdb.parameter("language") or "auto"
                gdb.execute("set language c++", to_string=True)
                try:
                    found = gdb.lookup_type("char32_t")
                finally:
                    gdb.execute("set language %s" % language, to_string=True)
            except Exception:  # noqa: BLE001
                found = None
        _CHAR.append(found)
    return _CHAR[0]


def _as_char(value, char):
    return value.cast(char) if char is not None else value


def _window(val, has_room):
    """The pointer, the length and the room of a list or a slice, checked: the length and the
    room are not below 0, the length is not beyond the room, and the first item, the last one
    that would be shown and the last one of all can be read."""
    length = int(val["len"])
    room = int(val["cap"]) if has_room else 0
    if length < 0 or length >= _MOST or room < 0 or room >= _MOST or (room > 0 and length > room):
        raise _Invalid("len")
    ptr = val["ptr"]
    if length > 0:
        base = int(ptr)
        size = ptr.type.target().sizeof
        shown = min(length, max(MAX_CHILDREN.most(), 1))
        _read(base, 1)
        if size > 0:
            _read(base + shown * size - 1, 1)
            _read(base + length * size - 1, 1)
    return ptr, length, room


class ListPrinter(_Printer):
    """A `List<T>` (`sg_L_T`: `ptr`, `len`, `cap`) or a slice (`sg_V_T`: `ptr`, `len`)."""

    def said(self):
        owned = self.name.startswith("sg_L_")
        if not owned and int(self.val["len"]) == -1:
            # A slice that may be missing, and is.
            return "null"
        _, length, room = _window(self.val, owned)
        return "len=%d cap=%d" % (length, room) if owned else "len=%d" % length

    def children(self):
        try:
            ptr, length, _ = _window(self.val, self.name.startswith("sg_L_"))
        except Exception:  # noqa: BLE001
            return
        char = _char_type() if re.match(r"^sg_[LV]_char$", self.name) else None
        for at in range(min(length, MAX_CHILDREN.most())):
            yield "[%d]" % at, _as_char((ptr + at).dereference(), char)

    def display_hint(self):
        return "array"


class ArrayPrinter(_Printer):
    """A `T[N]` (`sg_AN_T`: `items`, an array of C)."""

    def count(self):
        low, high = self.val["items"].type.strip_typedefs().range()
        return max(high - low + 1, 0)

    def said(self):
        return "len=%d" % self.count()

    def children(self):
        try:
            count = self.count()
            items = self.val["items"]
        except Exception:  # noqa: BLE001
            return
        char = _char_type() if re.match(r"^sg_A\d+_char$", self.name) else None
        for at in range(min(count, MAX_CHILDREN.most())):
            yield "[%d]" % at, _as_char(items[at], char)

    def display_hint(self):
        return "array"


def _brief(value):
    """A value in a few words, for the line of what holds it; None when it has none."""
    printer = _lookup(value)
    if printer is not None:
        said = printer.to_string() if hasattr(printer, "to_string") else None
        return said if isinstance(said, str) else None
    code = value.type.strip_typedefs().code
    if code in (gdb.TYPE_CODE_STRUCT, gdb.TYPE_CODE_UNION, gdb.TYPE_CODE_ARRAY):
        return None
    return str(value)


def _opens(value):
    """The printer whose children stand for the value's own, when it has any."""
    printer = _lookup(value)
    return printer if printer is not None and hasattr(printer, "children") else None


class _Holder(_Printer):
    """A value that holds one other value at most (a `T?`, a `Result`): opened, it shows what
    the value it holds shows."""

    def held(self):
        """The value it holds, or None."""
        raise NotImplementedError

    def inner(self):
        try:
            value = self.held()
        except Exception:  # noqa: BLE001
            return None
        return _opens(value) if value is not None else None

    def children(self):
        inner = self.inner()
        if inner is None:
            return iter(())
        return inner.children()

    def display_hint(self):
        inner = self.inner()
        if inner is not None and hasattr(inner, "display_hint"):
            return inner.display_hint()
        return None


class OptionPrinter(_Holder):
    """A `T?` (`sg_O_T`: `has`, `value`): `null`, or the value."""

    def held(self):
        has = int(self.val["has"].cast(gdb.lookup_type("unsigned char")))
        if has > 1:
            raise _Invalid("has")
        return self.val["value"] if has == 1 else None

    def said(self):
        value = self.held()
        if value is None:
            return "null"
        if self.name == "sg_O_char":
            return _char(int(value))
        printer = _lookup(value)
        if printer is None:
            return value
        return printer.to_string() if hasattr(printer, "to_string") else None


def _tag(val):
    """The tag of an enum or a `Result`, and whether it says the value was moved out: an enum
    that carries values, or a `Result`, is left with 255 where its value was taken."""
    tag = int(val["tag"])
    carries = _has_field(val, "u") or _has_field(val, "path")
    return tag, carries and tag == _MOVED


def _payload(val, tag):
    """What the variant `tag` carries (`u.vN`), or None when it carries nothing."""
    if not _has_field(val, "u"):
        return None
    union = val["u"]
    return union["v%d" % tag] if _has_field(union, "v%d" % tag) else None


def _fields(val):
    """The fields of a struct of C named as sg names them: `m_x` is `x`."""
    for field in val.type.strip_typedefs().fields():
        name = field.name or ""
        if name.startswith("m_") and len(name) > 2:
            name = name[2:]
        yield name, val[field]


class ResultPrinter(_Holder):
    """A `Result<T, E>` (`sg_RN_T_E`: `tag`, `u.v0.m_value`, `u.v1.m_cause`): `Ok(...)` or
    `Error(...)`."""

    def held(self):
        tag, moved = _tag(self.val)
        if moved or tag > 1:
            return None
        payload = _payload(self.val, tag)
        if payload is None:
            return None
        return payload[payload.type.fields()[0]]

    def said(self):
        tag, moved = _tag(self.val)
        if moved:
            return "moved"
        if tag > 1:
            return INVALID
        word = "Ok" if tag == 0 else "Error"
        value = self.held()
        if value is None:
            return word
        brief = _brief(value)
        return "%s(%s)" % (word, brief) if brief else word


class EnumPrinter(_Printer):
    """An enum (`E_Name`: `tag`, and `u.vN` for a variant that carries values): its tag, and
    what the variant it is carries."""

    def said(self):
        tag, moved = _tag(self.val)
        return "moved" if moved else "tag %d" % tag

    def children(self):
        try:
            tag, moved = _tag(self.val)
            payload = None if moved else _payload(self.val, tag)
        except Exception:  # noqa: BLE001
            return iter(())
        return _fields(payload) if payload is not None else iter(())


class StructPrinter(object):
    """A struct (`S_Name`) or an entry of a map (`sg_E_M...`): its fields, by their names."""

    def __init__(self, val, name):
        self.val = val

    def children(self):
        return _fields(self.val)


def _table(val):
    """The entries and the length of a map or a set (`entries`, `ctrl`, `index`, `len`, `cap`,
    `mask`, `room`), checked. The entries lie one after the other in the order they were added,
    `len` of them: the control bytes only find them, and are not needed to list them."""
    length = int(val["len"])
    room = int(val["cap"])
    if length < 0 or room < 0 or length > room or room > 0x7FFFFFFF:
        raise _Invalid("len")
    entries = val["entries"]
    if length > 0:
        size = entries.type.target().sizeof
        if size == 0:
            raise _Invalid("entry")
        base = int(entries)
        shown = min(length, max(MAX_CHILDREN.most(), 1))
        _read(base, 1)
        _read(base + shown * size - 1, 1)
        _read(base + length * size - 1, 1)
    return entries, length


class TablePrinter(_Printer):
    """A `HashMap<K, V>` (`sg_MN_K_V`): each value under its key, in the order the entries
    were added. A `HashSet<K>` (`sg_H_K`): its keys."""

    def __init__(self, val, name):
        super(TablePrinter, self).__init__(val, name)
        self.is_map = name.startswith("sg_M")

    def said(self):
        _, length = _table(self.val)
        return "len=%d" % length

    def children(self):
        try:
            entries, length = _table(self.val)
        except Exception:  # noqa: BLE001
            return
        key_char = value_char = None
        found = re.match(r"^sg_M(\d+)_", self.name)
        if found:
            width = int(found.group(1))
            if self.name[found.end() : found.end() + width] == "char":
                key_char = _char_type()
            if self.name[found.end() + width + 1 :] == "char":
                value_char = _char_type()
        elif self.name == "sg_H_char":
            key_char = _char_type()
        for at in range(min(length, MAX_CHILDREN.most())):
            entry = (entries + at).dereference()
            if self.is_map:
                yield "key %d" % at, _as_char(entry["m_key"], key_char)
                yield "value %d" % at, _as_char(entry["m_value"], value_char)
            else:
                yield "[%d]" % at, _as_char(entry["m_key"], key_char)

    def display_hint(self):
        return "map" if self.is_map else "array"


class PointerPrinter(_Holder):
    """A pointer to a text, a list, a map or another value of this file, which is how a
    borrowed one is given (`read List<int> xs`): `null`, or what it points at."""

    def held(self):
        return self.val.dereference() if int(self.val) != 0 else None

    def said(self):
        if int(self.val) == 0:
            return "null"
        # The first byte is read before anything is said of it.
        _read(int(self.val), 1)
        printer = _lookup(self.val.dereference())
        return printer.to_string() if printer is not None and hasattr(printer, "to_string") else None


# The types of C that sg writes, by their names. A type the program itself names in C (`extern`)
# and that starts as one of these is shown as it is when it has none of the fields looked for.
_PRINTERS = [
    (re.compile(r"^sg_(string|str)$"), TextPrinter, ("ptr", "len")),
    (re.compile(r"^sg_[LV]_.+$"), ListPrinter, ("ptr", "len")),
    (re.compile(r"^sg_A[0-9]+_.+$"), ArrayPrinter, ("items",)),
    (re.compile(r"^sg_O_.+$"), OptionPrinter, ("has", "value")),
    (re.compile(r"^sg_R[0-9]+_.+$"), ResultPrinter, ("tag",)),
    (re.compile(r"^sg_(M[0-9]+|H)_.+$"), TablePrinter, ("entries", "len", "cap")),
    (re.compile(r"^E_.+$"), EnumPrinter, ("tag",)),
    (re.compile(r"^(S_|sg_E_[MH]).+$"), StructPrinter, ()),
]
# Of these a pointer is shown as what it points at; a pointer to a struct or an enum is left
# a pointer, since a chain of them (a list of nodes) has no end a printer can see.
_POINTED = re.compile(r"^sg_(string|str|[LVO]_.+|A[0-9]+_.+|R[0-9]+_.+|M[0-9]+_.+|H_.+)$")


def _lookup(val):
    """The printer of a value, or None for a value that is not one of sg's."""
    try:
        ty = val.type
        if ty.code == gdb.TYPE_CODE_REF:
            ty = ty.target()
        ty = ty.unqualified()
        if ty.code == gdb.TYPE_CODE_PTR:
            name = _name(ty.target())
            return PointerPrinter(val, name) if _POINTED.match(name) else None
        name = _name(ty)
        if not name:
            return None
        plain = ty.strip_typedefs()
        if plain.code != gdb.TYPE_CODE_STRUCT:
            return None
        for pattern, printer, needs in _PRINTERS:
            if pattern.match(name):
                has = set(field.name for field in plain.fields())
                return printer(val, name) if all(field in has for field in needs) else None
    except Exception:  # noqa: BLE001
        return None
    return None


class SgPrinters(gdb.printing.PrettyPrinter):
    """The printers of sg, as one entry of `info pretty-printer` (`disable pretty-printer
    global sg` turns them off)."""

    def __init__(self):
        super(SgPrinters, self).__init__("sg")

    def __call__(self, val):
        return _lookup(val)


class RcCommand(gdb.Command):
    """sg-rc <expression>: the counts in front of a `shared` value of sg.
    The expression gives the pointer the C has for it (`v_node_3`, `v_list_1.ptr[0]`)."""

    def __init__(self):
        super(RcCommand, self).__init__("sg-rc", gdb.COMMAND_DATA, gdb.COMPLETE_EXPRESSION)

    def invoke(self, argument, from_tty):
        value = gdb.parse_and_eval(argument)
        if value.type.strip_typedefs().code != gdb.TYPE_CODE_PTR:
            raise gdb.GdbError("sg-rc: `%s` is not a pointer to a `shared` value" % argument.strip())
        address = int(value)
        if address == 0:
            gdb.write("null\n")
            return
        # The counts lie in the 16 bytes in front of the value: the owners, and those that
        # look at it with `weak`, among which the owners together count as one.
        try:
            data = _read(address - 16, 16) if address >= 16 else b""
        except Exception:  # noqa: BLE001
            data = b""
        order = "big" if "big" in gdb.execute("show endian", to_string=True) else "little"
        strong = int.from_bytes(data[:8], order) if len(data) == 16 else 0
        weak = int.from_bytes(data[8:], order) if len(data) == 16 else 0
        if not (0 < strong < 1 << 40) or not (0 < weak < 1 << 40):
            gdb.write("%s: no counts in front of it: not a `shared` value, or one that is gone\n" % INVALID)
            return
        gdb.write("owners=%d weak=%d\n" % (strong, weak - 1))


class CharCommand(gdb.Command):
    """sg-char <expression>: a number as the `char` of sg it is.
    A `char` of sg is a `uint32_t` in C, as a `uint` is, so a variable that holds one is shown
    as a number."""

    def __init__(self):
        super(CharCommand, self).__init__("sg-char", gdb.COMMAND_DATA, gdb.COMPLETE_EXPRESSION)

    def invoke(self, argument, from_tty):
        try:
            code = int(gdb.parse_and_eval(argument))
        except Exception:  # noqa: BLE001
            raise gdb.GdbError("sg-char: `%s` is not a number" % argument.strip())
        said = _char(code)
        if said == INVALID:
            gdb.write("%s: %d is no character of Unicode\n" % (INVALID, code))
        else:
            gdb.write("%s U+%04X\n" % (said, code))


class LocalsCommand(gdb.Command):
    """sg-locals: the parameters and the variables of the frame, without what the C computes
    on the way (`sg_t4`, `sg_t5`). In an `async` function they lie in its frame, `sg_f`."""

    def __init__(self):
        super(LocalsCommand, self).__init__("sg-locals", gdb.COMMAND_STACK)

    def invoke(self, argument, from_tty):
        try:
            gdb.execute("info args -q", from_tty)
            gdb.execute("info locals -q ^v_", from_tty)
        except gdb.error:
            # A gdb that takes no pattern after `info locals`: all of them.
            gdb.execute("info args", from_tty)
            gdb.execute("info locals", from_tty)


gdb.printing.register_pretty_printer(gdb.current_objfile(), SgPrinters(), replace=True)
LocalsCommand()
RcCommand()
CharCommand()
