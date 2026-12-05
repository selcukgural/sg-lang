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
# A debug build names more than a release build given `-g` does: the variant an enum is
# (`Label`, where the other has `tag 2`), a `char` (`'a'`) and a `shared` value with its counts
# (`owners=2 weak=0`). For the build that does not, `sg-rc <expression>` gives the counts in
# front of a `shared` value and `sg-char <expression>` the `char` a number is. A value that was
# moved out is told only of an enum and a `Result`; a moved text, list or map is left empty or
# as it was. `print /r` shows a value as the C has it.
#
# `sg-locals` shows the parameters and the variables of the frame without what the C computes
# on the way (`sg_t4`): `info args`, and `info locals` with the names that start as a name of
# SG does. In an `async` function they lie in its frame, `sg_f`, and are shown from there.
#
# A debug build stops where it panics: a breakpoint is set on `sg_panic_stop`, which every
# panic calls first (`bt` then shows where). `sg-panic-stop off` takes it away, `sg-panic-stop
# on` sets it again.
#
# `bt` names a function as SG does, `shapes.area` for `f_6shapes_area` and `Point.length` for
# `f_Point_length`, and a test by its name; a frame that is not SG's is written as gdb writes
# it. `sg-frame-names off` (or `bt -no-filters`) gives gdb's own lines back.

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


# The characters a reader does not see, or that drive the terminal or turn the text around them,
# as ranges (first, last): the same as `HIDDEN` of `plain.rs`, where a test holds the lists
# together. A text and a character of the program are shown with them written by their code.
_HIDDEN = (
    (0x0000, 0x001F), (0x007F, 0x009F), (0x00AD, 0x00AD), (0x034F, 0x034F), (0x0600, 0x0605),
    (0x061C, 0x061C), (0x06DD, 0x06DD), (0x070F, 0x070F), (0x0890, 0x0891), (0x08E2, 0x08E2),
    (0x115F, 0x1160), (0x17B4, 0x17B5), (0x180B, 0x180F), (0x200B, 0x200F), (0x2028, 0x202E),
    (0x2060, 0x206F), (0x3164, 0x3164), (0xFEFF, 0xFEFF), (0xFFA0, 0xFFA0), (0xFFF0, 0xFFFB),
    (0x110BD, 0x110BD), (0x110CD, 0x110CD), (0x13430, 0x1343F), (0x1BCA0, 0x1BCA3), (0x1D173, 0x1D17A),
    (0xE0000, 0xE0FFF),
)


def _hides(code):
    return any(first <= code <= last for first, last in _HIDDEN)


def _quoted(data, cut):
    """Bytes of UTF-8 as sg writes a text inside a value: in quotes, with its escapes, and
    what is not seen or drives the terminal by its code."""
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
        elif _hides(code):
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
    if _hides(code):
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
    # A debug build names a `char` itself (`sg_char`), and it has a printer of its own.
    if char is None or _name(value.type) == "sg_char":
        return value
    return value.cast(char)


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


def _variant(val, name):
    """The name of the variant an enum is, where the C names it: a debug build has the tag as
    an enum of C whose words are `T_<enum>_<Variant>`. None where the tag is a number; raises
    for a tag that is no variant."""
    tag = val["tag"]
    ty = tag.type.strip_typedefs()
    if ty.code != gdb.TYPE_CODE_ENUM:
        return None
    number = int(tag)
    start = "T_" + name[2:] + "_"
    for field in ty.fields():
        if field.enumval == number:
            word = field.name or ""
            return word[len(start) :] if word.startswith(start) else word
    raise _Invalid("tag")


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
        if moved:
            return "moved"
        return _variant(self.val, self.name) or "tag %d" % tag

    def children(self):
        try:
            tag, moved = _tag(self.val)
            _variant(self.val, self.name)
            payload = None if moved else _payload(self.val, tag)
        except Exception:  # noqa: BLE001
            return iter(())
        return _fields(payload) if payload is not None else iter(())


class TuplePrinter(object):
    """A tuple (`S__attupleN`, choice 2776): its items by their places, as `print` writes it,
    `(3, "one")`."""

    def __init__(self, val, name):
        self.val = val

    def to_string(self):
        return "(%s)" % ", ".join(str(item) for _, item in _fields(self.val))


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


class CharPrinter(_Printer):
    """A `char` (`sg_char`, in a debug build)."""

    def said(self):
        return _char(int(self.val))


def _counts(address):
    """The owners of a `shared` value and those that look at it with `weak`: the two counts
    in the 16 bytes in front of it, among the second of which the owners together are one."""
    data = _read(address - 16, 16) if address >= 16 else b""
    order = "big" if "big" in gdb.execute("show endian", to_string=True) else "little"
    strong, weak = int.from_bytes(data[:8], order), int.from_bytes(data[8:], order)
    if not (0 <= strong < 1 << 40) or not (0 < weak < 1 << 40):
        raise _Invalid("counts")
    return strong, weak


_OPEN = [0]


class SharedPrinter(_Printer):
    """A `shared` value (`sg_SH_T`, `sg_SC_T`) or a `weak` one (`sg_WK_T`, `sg_WC_T`), which a
    debug build names: the counts in front of what it points at, and what it points at. A
    `shared` value inside another one that is open is not opened in turn, so that a chain of
    them (a list of nodes) ends."""

    def alive(self):
        address = int(self.val)
        if address == 0:
            return False
        strong, _ = _counts(address)
        return strong > 0

    def said(self):
        address = int(self.val)
        if address == 0:
            return "null"
        strong, weak = _counts(address)
        looks = re.match(r"^sg_W[KC]_", self.name) is not None
        if strong == 0:
            # Its owners are gone; the block is kept for those that still look at it.
            return "weak, gone" if looks else INVALID
        return "%sowners=%d weak=%d" % ("weak, " if looks else "", strong, weak - 1)

    def children(self):
        try:
            if _OPEN[0] > 0 or not self.alive():
                return
            held = self.val.dereference()
            inner = _opens(held)
        except Exception:  # noqa: BLE001
            return
        _OPEN[0] += 1
        try:
            if inner is not None:
                for child in inner.children():
                    yield child
            elif held.type.strip_typedefs().code not in (gdb.TYPE_CODE_STRUCT, gdb.TYPE_CODE_UNION):
                yield "value", held
        finally:
            _OPEN[0] -= 1


def _sg_field(name):
    """The name SG gives a variable the C has as `v_name` or `v_name_7`; None for what the C
    computes on the way."""
    if not name.startswith("v_") or len(name) < 3:
        return None
    return re.sub(r"_\d+$", "", name[2:]) or name[2:]


def _polled():
    """The frames of `async` functions that are running on the thread: where the `sg_f` of
    each frame of the stack points."""
    found = set()
    try:
        frame = gdb.newest_frame()
    except Exception:  # noqa: BLE001
        return found
    for _ in range(256):
        if frame is None:
            break
        try:
            if (frame.name() or "").startswith("a_poll_"):
                found.add(int(frame.read_var("sg_f")))
        except Exception:  # noqa: BLE001
            pass
        frame = frame.older()
    found.discard(0)
    return found


def _awaited(val):
    """The frame of the function an `async` function awaits now, which lies inside its own
    (`sg_u`), as (the name the C gives it, the frame): the one a frame of the stack runs on.
    None when it awaits none, or one that is not running (the C does not say which of `sg_u`
    it is then)."""
    if not _has_field(val, "sg_u"):
        return None
    union = val["sg_u"]
    polled = None
    for field in union.type.strip_typedefs().fields():
        if not _name(field.type).startswith("F_"):
            continue
        if polled is None:
            polled = _polled()
        child = union[field]
        if child.address is not None and int(child.address) in polled:
            return field.name, child
    return None


class FramePrinter(object):
    """The frame of an `async` function (`F_name`), where its parameters and variables lie:
    each by the name SG gives it, without what the C computes on the way (`sg_t4`) and the
    place it goes on from (`sg_state`); and the frame of the function it awaits, as `awaits`."""

    def __init__(self, val, name):
        self.val = val

    def children(self):
        taken = set()
        for field in self.val.type.strip_typedefs().fields():
            name = _sg_field(field.name or "")
            if name is None:
                continue
            # Two variables of one name, of two blocks: the second keeps its number.
            if name in taken:
                name = field.name[2:]
            taken.add(name)
            yield name, self.val[field]
        try:
            awaited = _awaited(self.val)
        except Exception:  # noqa: BLE001
            awaited = None
        if awaited is not None:
            yield "awaits", awaited[1]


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
    (re.compile(r"^S__attuple[0-9]+$"), TuplePrinter, ()),
    (re.compile(r"^(S_|sg_E_[MH]).+$"), StructPrinter, ()),
    (re.compile(r"^F_.+$"), FramePrinter, ("sg_state",)),
]
# What a debug build names that is not a struct: a `char`, and a `shared` or a `weak` pointer.
_SHARED = re.compile(r"^sg_(SH|SC|WK|WC)_.+$")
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
        if name == "sg_char" and plain.code == gdb.TYPE_CODE_INT:
            return CharPrinter(val, name)
        if plain.code == gdb.TYPE_CODE_PTR and _SHARED.match(name):
            return SharedPrinter(val, name)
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
            frame = gdb.selected_frame()
            if (frame.name() or "").startswith("a_poll_"):
                # An `async` function: its variables are the fields of its frame.
                held = frame.read_var("sg_f").dereference()
                for field in held.type.strip_typedefs().fields():
                    if _sg_field(field.name or "") is not None:
                        gdb.write("sg_f->%s = %s\n" % (field.name, held[field].format_string()))
                awaited = _awaited(held)
                if awaited is not None:
                    gdb.write("sg_f->sg_u.%s = %s\n" % (awaited[0], awaited[1].format_string()))
                gdb.execute("info locals -q ^v_", from_tty)
                return
        except gdb.error as error:
            raise gdb.GdbError("sg-locals: %s" % error)
        try:
            gdb.execute("info args -q", from_tty)
            gdb.execute("info locals -q ^v_", from_tty)
        except gdb.error:
            # A gdb that takes no pattern after `info locals`: all of them.
            gdb.execute("info args", from_tty)
            gdb.execute("info locals", from_tty)


# ---- a stop where a debug build panics (`sg_panic_stop`) ----

_PANIC_FUNCTION = "sg_panic_stop"
_PANIC = {"on": True, "stop": None}


class PanicStop(gdb.Breakpoint):
    """The breakpoint on the function every panic of a debug build calls first. It is one of
    gdb's own (`maint info breakpoints` lists it), so the numbers of the breakpoints a session
    sets are those it would have without this file."""

    def stop(self):
        gdb.write("A panic of SG: `bt` shows where, `sg-panic-stop off` takes this stop away.\n")
        return True


def _has_panic_stop(objfile):
    try:
        return objfile.is_valid() and objfile.lookup_static_symbol(_PANIC_FUNCTION) is not None
    except Exception:  # noqa: BLE001
        return False


def _set_panic_stop():
    stop = _PANIC["stop"]
    if not _PANIC["on"] or (stop is not None and stop.is_valid()):
        return
    if any(_has_panic_stop(objfile) for objfile in gdb.objfiles()):
        try:
            _PANIC["stop"] = PanicStop(_PANIC_FUNCTION, internal=True)
        except Exception:  # noqa: BLE001
            _PANIC["stop"] = None


def _is_sg(objfile):
    """A program or a library sg built: it has the function every panic calls, or SG's `main`."""
    try:
        return objfile.is_valid() and any(objfile.lookup_static_symbol(name) is not None for name in (_PANIC_FUNCTION, "sg_main"))
    except Exception:  # noqa: BLE001
        return False


def _program_read(event):
    # A program that has the function is one of SG's debug builds; no other is touched.
    if _has_panic_stop(event.new_objfile):
        gdb.post_event(_set_panic_stop)
    _name_frames_of(event.new_objfile)


class PanicCommand(gdb.Command):
    """sg-panic-stop on|off: whether a debug build of SG stops where it panics.
    The stop is on `sg_panic_stop`, which every panic calls first. On when this file is read."""

    def __init__(self):
        super(PanicCommand, self).__init__("sg-panic-stop", gdb.COMMAND_BREAKPOINTS)

    def invoke(self, argument, from_tty):
        word = argument.strip()
        if word not in ("on", "off"):
            raise gdb.GdbError("sg-panic-stop: `on` or `off`")
        _PANIC["on"] = word == "on"
        stop = _PANIC["stop"]
        if not _PANIC["on"] and stop is not None and stop.is_valid():
            stop.delete()
            _PANIC["stop"] = None
        _set_panic_stop()


# ---- the names of functions in a stack ----


def _modules(name):
    """`6shapes_area` as (`shapes.`, `area`): each folder of a module is written with its
    length in front."""
    parts = []
    while True:
        found = re.match(r"(\d+)", name)
        if not found:
            break
        width = int(found.group(1))
        part = name[found.end() : found.end() + width]
        if len(part) != width or name[found.end() + width : found.end() + width + 1] != "_":
            break
        parts.append(part)
        name = name[found.end() + width + 1 :]
    return "".join(part + "." for part in parts), name


def _copy_end(rest):
    """Where the copy written at the start of `rest` ends, `0Stack_3cint_3e` of
    `0Stack_3cint_3e_push`: after the `_3e` that closes its first `_3c`. None when no copy
    starts there."""
    if not rest.startswith("0"):
        return None
    at = rest.find("_3c")
    if at < 0:
        return None
    depth = 0
    while at < len(rest):
        if rest[at] != "_":
            at += 1
            continue
        sign = rest[at + 1 : at + 3]
        at += 3
        if sign == "3c":
            depth += 1
        elif sign == "3e":
            depth -= 1
            if depth == 0:
                return at
    return None


def _copy(rest):
    """`0larger_3cint_3e` as `larger<int>`: a copy of a generic function, struct or union is
    written with `0` in front, its name, and its types with each sign as `_` and its code in
    hex. None for any other name."""
    if _copy_end(rest) != len(rest):
        return None
    types = rest.find("_3c")
    modules, name = _modules(rest[1:types])
    return modules + name + re.sub(r"_([0-9a-f]{2})", lambda sign: chr(int(sign.group(1), 16)), rest[types:])


def _method(name):
    """The name of a method as SG writes it: a copy of one with type parameters of its own,
    `0pick_3cint_3e`, as `pick<int>`."""
    return _copy(name) or name


def _owner_of(frame):
    """The C name of the type whose method the frame runs, from its `this`; None when it has
    none."""
    try:
        ty = frame.read_var("v_this").type.strip_typedefs()
        if ty.code == gdb.TYPE_CODE_PTR:
            ty = ty.target().strip_typedefs()
        name = _name(ty)
        return name[2:] if name.startswith(("S_", "E_")) and len(name) > 2 else None
    except Exception:  # noqa: BLE001
        return None


# The bytes of the name of a test that are read: a name is short, and what stands where one
# should be may have no end.
_MOST_NAME = 512


def _c_text(address, most):
    """The bytes of a text of C before its end, at most `most` of them, and whether it goes
    on past them. Read a block at a time, and a byte at a time where a block cannot be read:
    the text may end just before memory that is not there."""
    out = bytearray()
    while len(out) < most:
        try:
            block = _read(address + len(out), min(64, most - len(out)))
        except Exception:  # noqa: BLE001
            try:
                block = _read(address + len(out), 1)
            except Exception:  # noqa: BLE001
                return bytes(out), False
        end = block.find(b"\0")
        if end >= 0:
            return bytes(out + block[:end]), False
        out += block
    return bytes(out), True


def _test_name(number):
    """The name of the test `number`, from the table of tests the program has, in quotes as a
    text is shown: what the program holds there is not written as it is."""
    try:
        table = gdb.lookup_static_symbol("sg_tests")
        if table is None:
            return None
        data, cut = _c_text(int(table.value()[number]["name"]), _MOST_NAME)
        return _quoted(data, cut)
    except Exception:  # noqa: BLE001
        return None


def sg_function(name, frame):
    """The name SG gives the function of a frame; None for a frame that is not SG's."""
    if not name:
        return None
    # The copy of an iterator function made for a loop, `f_multiples_y3`, is that function, and
    # the body of a loop written as a function, `f_main_b3`, is the function the loop is
    # written in (choice 2881).
    name = re.sub(r"(_[yb]\d+)+$", "", name)
    if name.startswith("f_"):
        rest = name[2:]
        # A function whose frame is large is called through a small one of its name.
        older = frame.older()
        if rest.endswith("_body") and older is not None and older.name() == name[:-5]:
            rest = rest[:-5]
    elif name.startswith("a_poll_"):
        rest = name[7:]
    elif re.match(r"^t_\d+$", name):
        test = _test_name(int(name[2:]))
        return "test %s" % test if test is not None else None
    else:
        return None
    # A method of a copy of a generic struct or union, `0Stack_3cint_3e_push`: the copy by the
    # name of the type and its types, then the method (choice 2829).
    end = _copy_end(rest)
    if end is not None and rest[end : end + 1] == "_":
        return "%s.%s" % (_copy(rest[:end]), _method(rest[end + 1 :]))
    copy = _copy(rest)
    if copy is not None:
        return copy
    owner = _owner_of(frame)
    if owner is not None and rest.startswith(owner + "_"):
        method = rest[len(owner) + 1 :]
        modules, owner = _modules(owner)
        return "%s%s.%s" % (modules, owner, _method(method))
    modules, rest = _modules(rest)
    # A method without `this`: a type is written with a capital letter first, and no name
    # has a `_` inside.
    if rest[:1].isupper() and "_" in rest:
        owner, method = rest.split("_", 1)
        return "%s%s.%s" % (modules, owner, _method(method))
    return modules + rest


try:
    from gdb.FrameDecorator import FrameDecorator

    class _Named(FrameDecorator):
        """A frame of the stack under the name SG gives its function; any other frame as gdb
        writes it."""

        def function(self):
            name = super(_Named, self).function()
            try:
                shown = sg_function(name, self.inferior_frame()) if isinstance(name, str) else None
            except Exception:  # noqa: BLE001
                shown = None
            # A frame gdb has no name for is `??`, as gdb writes it without a filter.
            return shown if shown is not None else "??" if name is None else name

    class _FrameNames(object):
        """The filter `bt` passes its frames through (`info frame-filter` lists it as `sg`)."""

        def __init__(self):
            self.name = "sg"
            self.priority = 100
            # Turned on when a program of SG is read: with a filter on, gdb writes every frame
            # through Python, and the stack of a program that is not SG's is left to gdb.
            self.enabled = False
            self.wanted = True
            gdb.frame_filters[self.name] = self

        def filter(self, frames):
            return (_Named(frame) for frame in frames)

    _FRAME_NAMES = _FrameNames()
except Exception:  # noqa: BLE001: a gdb without frame filters keeps its own lines
    _FRAME_NAMES = None


def _name_frames_of(objfile):
    if _FRAME_NAMES is not None and _FRAME_NAMES.wanted and not _FRAME_NAMES.enabled and _is_sg(objfile):
        _FRAME_NAMES.enabled = True


class FramesCommand(gdb.Command):
    """sg-frame-names on|off: whether `bt` names a function as SG does (`shapes.area`) or as
    the C does (`f_6shapes_area`). On when this file is read."""

    def __init__(self):
        super(FramesCommand, self).__init__("sg-frame-names", gdb.COMMAND_STACK)

    def invoke(self, argument, from_tty):
        word = argument.strip()
        if word not in ("on", "off"):
            raise gdb.GdbError("sg-frame-names: `on` or `off`")
        if _FRAME_NAMES is None:
            raise gdb.GdbError("sg-frame-names: this gdb has no frame filters")
        _FRAME_NAMES.wanted = word == "on"
        _FRAME_NAMES.enabled = False
        for objfile in gdb.objfiles():
            _name_frames_of(objfile)
        gdb.invalidate_cached_frames()


gdb.printing.register_pretty_printer(gdb.current_objfile(), SgPrinters(), replace=True)
PanicCommand()
FramesCommand()
gdb.events.new_objfile.connect(_program_read)
_set_panic_stop()
for _objfile in gdb.objfiles():
    _name_frames_of(_objfile)
LocalsCommand()
RcCommand()
CharCommand()
