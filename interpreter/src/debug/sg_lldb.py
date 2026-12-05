# How lldb shows the values of a program compiled by sg: a text as its text, a list as its
# items, a map as its keys and values, an optional value as `null` or the value, a `Result` as
# `Ok(...)` or `Error(...)`, a struct with the names of its fields.
#
#     (lldb) command script import /path/to/sg_lldb.py
#
# or the same line in `~/.lldbinit`. It reads the C types sg writes (`sg_string`, `sg_L_int`,
# `S_Point`, ...) by their names, and nothing of the program is called: every value is read
# from memory, a bounded number of bytes and of items, and what cannot be read, or cannot be
# what its type says (a variable not yet given its value, a pointer to nowhere), is shown as
# `<invalid>`.
#
# The limits, which a session may change:
#
#     (lldb) script sg_lldb.MAX_TEXT = 4096
#     (lldb) script sg_lldb.MAX_CHILDREN = 100000
#
# A debug build names more than a release build given `-g` does: the variant an enum is
# (`Label`, where the other has `tag 2`), a `char` (`'a'`) and a `shared` value with its counts
# (`owners=2 weak=0`). For the build that does not, `sg-rc <expression>` gives the counts in
# front of a `shared` value and `sg-char <expression>` the `char` a number is. A value that was
# moved out is told only of an enum and a `Result`; a moved text, list or map is left empty or
# as it was. `frame variable --raw` shows a value as the C has it.
#
# `sg-locals` shows the parameters and the variables of the frame without what the C computes
# on the way (`sg_t4`): `frame variable` of the names that start as a name of SG does. In an
# `async` function they lie in its frame, `sg_f`, and are shown from there.
#
# A debug build stops where it panics: a breakpoint is set on `sg_panic_stop`, which every
# panic calls first (`thread backtrace` then shows where). `sg-panic-stop off` takes it away,
# `sg-panic-stop on` sets it again.
#
# The stack names a function as SG does, `shapes.area` for `f_6shapes_area` and
# `Point.length` for `f_Point_length`, and a test by its name; a frame that is not SG's is
# written as lldb writes it. `sg-frame-names off` gives lldb's own lines back.

import re

import lldb

# The bytes of a text that are shown, and the items of a list, an array, a slice, a map or a
# set that are given as children. The lengths that are shown are the real ones.
MAX_TEXT = 200
MAX_CHILDREN = 1000

INVALID = "<invalid>"

# No address of a program is longer than this.
_MOST = 1 << 48
# The tag of an enum or a `Result` whose value was moved out.
_MOVED = 255


class _Invalid(Exception):
    """The value cannot be what its type says."""


def _guarded(summary):
    """A summary that says `<invalid>` rather than fail, whatever it met."""

    def guarded(valobj, internal_dict):
        try:
            return summary(valobj, internal_dict)
        except Exception:  # noqa: BLE001: nothing a value holds may stop the debugger
            return INVALID

    guarded.__name__ = summary.__name__
    return guarded


def _raw(valobj):
    """The value as the C has it, not as a provider of this file shows it."""
    raw = valobj.GetNonSyntheticValue()
    return raw if raw.IsValid() else valobj


def _type_name(valobj):
    """The name of the C type, of what is pointed at when it is a pointer."""
    ty = valobj.GetType()
    if ty.IsPointerType() or ty.IsReferenceType():
        ty = ty.GetPointeeType()
    return ty.GetUnqualifiedType().GetName() or ""


def _is_null(valobj):
    """A pointer to a value of sg that points at nothing."""
    ty = valobj.GetType()
    return ty.IsPointerType() and valobj.GetValueAsUnsigned(1) == 0


def _member(valobj, name):
    child = valobj.GetChildMemberWithName(name)
    if not child.IsValid():
        raise _Invalid(name)
    return child


def _signed(valobj, name):
    error = lldb.SBError()
    number = _member(valobj, name).GetValueAsSigned(error)
    if error.Fail():
        raise _Invalid(name)
    return number


def _unsigned(valobj, name):
    error = lldb.SBError()
    number = _member(valobj, name).GetValueAsUnsigned(error)
    if error.Fail():
        raise _Invalid(name)
    return number


def _read(valobj, address, count):
    """`count` bytes of the program's memory, all of them or none."""
    if count == 0:
        return b""
    if address == 0 or address >= _MOST or count < 0:
        raise _Invalid("address")
    error = lldb.SBError()
    data = valobj.GetProcess().ReadMemory(address, count, error)
    if error.Fail() or data is None or len(data) != count:
        raise _Invalid("memory")
    return data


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
    return "".join(out)


def _text(valobj, owned):
    """The summary of a `sg_string` (`owned`) or of a `sg_str`."""
    if _is_null(valobj):
        return "null"
    raw = _raw(valobj)
    length = _signed(raw, "len")
    if not owned and length == -1:
        # A text that may be missing, and is.
        return "null"
    if length < 0 or length >= _MOST:
        return INVALID
    if owned:
        room = _signed(raw, "cap")
        # A text the program's own bytes hold (a constant) has no room of its own: 0.
        if room < 0 or room >= _MOST or (room > 0 and length > room):
            return INVALID
    shown = min(length, max(MAX_TEXT, 0))
    start = _unsigned(raw, "ptr")
    data = _read(raw, start, shown)
    if shown < length:
        # The last byte of a text can be read, as the first ones can.
        _read(raw, start + length - 1, 1)
    # The length is said only of a text that is not shown whole.
    return "%s len=%d" % (_quoted(data, True), length) if shown < length else _quoted(data, False)


@_guarded
def string_summary(valobj, internal_dict):
    return _text(valobj, True)


@_guarded
def str_summary(valobj, internal_dict):
    return _text(valobj, False)


def _brief(valobj):
    """A value in a few words, for the summary of what holds it; None when it has none."""
    if not valobj.IsValid():
        return INVALID
    return valobj.GetSummary() or valobj.GetValue() or None


def _char_type(valobj):
    """The type lldb shows as a character of Unicode: a `char` of sg is a `uint32_t` in C."""
    return valobj.GetTarget().GetBasicType(lldb.eBasicTypeChar32)


def _index_of(name):
    """`[3]` or `3` as 3; -1 for anything else."""
    found = re.match(r"^\[?(\d+)\]?$", name or "")
    return int(found.group(1)) if found else -1


class _Items:
    """What a provider of items shares: `[0]` to `[len - 1]`, `MAX_CHILDREN` of them at most
    listed, each of them reached by its number."""

    def __init__(self, valobj, internal_dict):
        self.valobj = valobj
        self.length = 0
        self.update()

    def num_children(self, most=None):
        return min(self.length, max(MAX_CHILDREN, 0))

    def has_children(self):
        return True

    def get_child_index(self, name):
        at = _index_of(name)
        return at if 0 <= at < self.length else -1

    def get_child_at_index(self, at):
        if at < 0 or at >= self.length:
            return None
        try:
            return self.item(at)
        except Exception:  # noqa: BLE001
            return None

    def update(self):
        self.length = 0
        try:
            self.read()
        except Exception:  # noqa: BLE001
            self.length = 0
        return False


def _window(raw, has_room):
    """The pointer, the length and the room of a list or a slice, checked: the length and the
    room are not below 0, the length is not beyond the room, and the first item, the last one
    that would be shown and the last one of all can be read."""
    length = _signed(raw, "len")
    room = _signed(raw, "cap") if has_room else 0
    if length < 0 or length >= _MOST or room < 0 or room >= _MOST or (room > 0 and length > room):
        raise _Invalid("len")
    ptr = _member(raw, "ptr")
    item = ptr.GetType().GetPointeeType()
    size = item.GetByteSize()
    if length > 0:
        base = ptr.GetValueAsUnsigned(0)
        shown = min(length, max(MAX_CHILDREN, 1))
        _read(raw, base, 1)
        if size > 0:
            _read(raw, base + shown * size - 1, 1)
            _read(raw, base + length * size - 1, 1)
    return ptr, length, room, item, size


class ListProvider(_Items):
    """A `List<T>` (`sg_L_T`: `ptr`, `len`, `cap`) or a slice (`sg_V_T`: `ptr`, `len`)."""

    def read(self):
        raw = self.valobj
        has_room = raw.GetChildMemberWithName("cap").IsValid()
        self.ptr, self.length, _, self.item_type, self.size = _window(raw, has_room)
        if re.match(r"^sg_[LV]_char$", _type_name(raw)) and self.item_type.GetName() != "sg_char":
            self.item_type = _char_type(raw)

    def item(self, at):
        return self.ptr.CreateChildAtOffset("[%d]" % at, at * self.size, self.item_type)


@_guarded
def list_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    _, length, room, _, _ = _window(_raw(valobj), True)
    return "len=%d cap=%d" % (length, room)


@_guarded
def slice_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    raw = _raw(valobj)
    if _signed(raw, "len") == -1:
        # A slice that may be missing, and is.
        return "null"
    _, length, _, _, _ = _window(raw, False)
    return "len=%d" % length


class ArrayProvider(_Items):
    """A `T[N]` (`sg_AN_T`: `items`, an array of C)."""

    def read(self):
        self.items = _member(self.valobj, "items")
        self.char = _char_type(self.valobj) if re.match(r"^sg_A\d+_char$", _type_name(self.valobj)) else None
        if self.items.GetType().GetArrayElementType().GetName() == "sg_char":
            self.char = None
        self.length = self.items.GetNumChildren()

    def item(self, at):
        child = self.items.GetChildAtIndex(at)
        if self.char is not None:
            return self.items.CreateChildAtOffset("[%d]" % at, at * child.GetByteSize(), self.char)
        return child


@_guarded
def array_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    return "len=%d" % _member(_raw(valobj), "items").GetNumChildren()


def _has(raw):
    """Whether an optional value (`sg_O_T`: `has`, `value`) holds one."""
    has = _unsigned(raw, "has")
    if has > 1:
        raise _Invalid("has")
    return has == 1


class _Holder:
    """A value that holds one other value at most (a `T?`, a `Result`): opened, it shows what
    the value it holds shows. A number, a character or a text is said in the summary and has
    nothing to open."""

    def __init__(self, valobj, internal_dict):
        self.valobj = valobj
        self.value = None
        self.update()

    def update(self):
        self.value = None
        try:
            value = self.held()
            if value is not None and _type_name(value) not in ("sg_string", "sg_str"):
                # What the value's own provider shows, not what the C has.
                value.SetPreferSyntheticValue(True)
                self.value = value
        except Exception:  # noqa: BLE001
            self.value = None
        return False

    def num_children(self, most=None):
        if self.value is None:
            return 0
        return min(self.value.GetNumChildren(), max(MAX_CHILDREN, 0))

    def has_children(self):
        return self.value is not None and self.value.MightHaveChildren()

    def get_child_index(self, name):
        if self.value is None:
            return -1
        at = self.value.GetIndexOfChildWithName(name)
        return at if at != 0xFFFFFFFF else -1

    def get_child_at_index(self, at):
        if self.value is None:
            return None
        return self.value.GetChildAtIndex(at)


class OptionProvider(_Holder):
    """A `T?` (`sg_O_T`: `has`, `value`): nothing when it is `null`, and what the value itself
    shows when it is not."""

    def held(self):
        if not _has(self.valobj) or _type_name(self.valobj) == "sg_O_char":
            return None
        return _member(self.valobj, "value")


@_guarded
def option_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    raw = _raw(valobj)
    if not _has(raw):
        return "null"
    value = _member(raw, "value")
    if _type_name(raw) == "sg_O_char":
        return _char(value.GetValueAsUnsigned(0))
    return value.GetSummary() or value.GetValue() or ""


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
    return "'%s'" % letter


def _fields(valobj, holder, strip=True):
    """The fields of a struct of C as children named as sg names them: `m_x` is `x`. A bit
    field is given as it is, since it has no address of its own."""
    out = []
    for at in range(min(holder.GetNumChildren(), 4096)):
        child = holder.GetChildAtIndex(at)
        name = child.GetName() or ""
        if strip and name.startswith("m_") and len(name) > 2:
            field = holder.GetType().GetFieldAtIndex(at)
            if not (field.IsValid() and field.IsBitfield()) and child.GetAddress().IsValid():
                renamed = child.CreateChildAtOffset(name[2:], 0, child.GetType())
                if renamed.IsValid():
                    child = renamed
        out.append(child)
    return out


class _Fields:
    """What a provider of named children shares."""

    def __init__(self, valobj, internal_dict):
        self.valobj = valobj
        self.children = []
        self.update()

    def update(self):
        try:
            self.children = self.read()
        except Exception:  # noqa: BLE001
            self.children = []
        return False

    def num_children(self, most=None):
        return len(self.children)

    def has_children(self):
        return True

    def get_child_index(self, name):
        for at, child in enumerate(self.children):
            if child.GetName() == name:
                return at
        # The name the C has finds it too.
        for at, child in enumerate(self.children):
            if "m_" + (child.GetName() or "") == name:
                return at
        return -1

    def get_child_at_index(self, at):
        if 0 <= at < len(self.children):
            return self.children[at]
        return None


class StructProvider(_Fields):
    """A struct (`S_Name`) or an entry of a map (`sg_E_M...`): its fields, by their names."""

    def read(self):
        return _fields(self.valobj, self.valobj)


# The C a tuple's struct is named by (`S__attuple0`), and the types of SG of the items whose
# C is a type of its own.
_TUPLE = re.compile(r"^S__attuple[0-9]+$")
_SG_TYPES = {
    "int8_t": "sbyte",
    "uint8_t": "byte",
    "int16_t": "short",
    "uint16_t": "ushort",
    "int32_t": "int",
    "uint32_t": "uint",
    "int64_t": "long",
    "uint64_t": "ulong",
    "intptr_t": "nint",
    "uintptr_t": "nuint",
    "float": "float",
    "double": "double",
    "bool": "bool",
    "_Bool": "bool",
    "sg_char": "char",
    "sg_string": "string",
}


def _sg_type(ty):
    """The type of SG a type of C is, as far as its name tells: a tuple as `(int, string)`, a
    type of the language by its name, and any other by the name the C has."""
    name = ty.GetUnqualifiedType().GetName() or ""
    if _TUPLE.match(name):
        ty = ty.GetCanonicalType()
        return "(%s)" % ", ".join(_sg_type(ty.GetFieldAtIndex(at).GetType()) for at in range(ty.GetNumberOfFields()))
    if name in _SG_TYPES:
        return _SG_TYPES[name]
    # A struct or an enum of the program: `S_6shapes_Point` is `shapes.Point`.
    if re.match(r"^[SE]_[0-9A-Za-z]", name):
        modules, rest = _modules(name[2:])
        return modules + rest
    return name


class TupleProvider(StructProvider):
    """A tuple (`S__attupleN`, choice 2776): its items by their places, `0`, `1`, and its type
    as SG writes it."""

    def get_type_name(self):
        return _sg_type(_raw(self.valobj).GetType())


@_guarded
def tuple_summary(valobj, internal_dict):
    """A tuple as `print` writes it: `(3, "one")`."""
    raw = _raw(valobj)
    items = []
    for at in range(raw.GetNumChildren()):
        child = valobj.GetChildAtIndex(at)
        items.append(_brief(child) or _inline(child))
    return "(%s)" % ", ".join(items)


def _inline(valobj):
    """A struct inside a summary, as gdb writes one: `{x = 1, y = 2}`; what is deeper, `{...}`."""
    fields = []
    for at in range(min(valobj.GetNumChildren(), 16)):
        child = valobj.GetChildAtIndex(at)
        fields.append("%s = %s" % (child.GetName(), _brief(child) or "{...}"))
    return "{%s}" % ", ".join(fields)


def _tag(raw):
    """The tag of an enum or a `Result`, and whether it says the value was moved out: an enum
    that carries values, or a `Result`, is left with 255 where its value was taken."""
    tag = _unsigned(raw, "tag")
    carries = raw.GetChildMemberWithName("u").IsValid() or raw.GetChildMemberWithName("path").IsValid()
    return tag, carries and tag == _MOVED


def _variant(raw):
    """The name of the variant an enum is, where the C names it: a debug build has the tag as
    an enum of C whose words are `T_<enum>_<Variant>`. None where the tag is a number; raises
    for a tag that is no variant."""
    tag = _member(raw, "tag")
    ty = tag.GetType().GetCanonicalType()
    if ty.GetTypeClass() != lldb.eTypeClassEnumeration:
        return None
    number = _unsigned(raw, "tag")
    start = "T_" + _type_name(raw)[2:] + "_"
    members = ty.GetEnumMembers()
    for at in range(members.GetSize()):
        member = members.GetTypeEnumMemberAtIndex(at)
        if member.GetValueAsUnsigned() == number:
            name = member.GetName() or ""
            return name[len(start) :] if name.startswith(start) else name
    raise _Invalid("tag")


def _payload(raw, tag):
    """What the variant `tag` carries (`u.vN`), or None when it carries nothing."""
    union = raw.GetChildMemberWithName("u")
    if not union.IsValid():
        return None
    held = union.GetChildMemberWithName("v%d" % tag)
    return held if held.IsValid() else None


class EnumProvider(_Fields):
    """An enum (`E_Name`: `tag`, and `u.vN` for a variant that carries values): what the
    variant it is carries."""

    def read(self):
        raw = self.valobj
        if not raw.GetChildMemberWithName("tag").IsValid():
            # Not an enum of sg: as it is.
            return _fields(raw, raw, strip=False)
        tag, moved = _tag(raw)
        held = None if moved else _payload(raw, tag)
        return _fields(raw, held) if held is not None else []

    def has_children(self):
        return len(self.children) > 0


@_guarded
def enum_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    raw = _raw(valobj)
    if not raw.GetChildMemberWithName("tag").IsValid():
        return ""
    tag, moved = _tag(raw)
    if moved:
        return "moved"
    return _variant(raw) or "tag %d" % tag


def _carried(raw):
    """What a `Result` holds: its value or its cause, or None for one that holds nothing."""
    tag, moved = _tag(raw)
    if moved or tag > 1:
        return None
    held = _payload(raw, tag)
    return held.GetChildAtIndex(0) if held is not None and held.GetNumChildren() > 0 else None


class ResultProvider(_Holder):
    """A `Result<T, E>` (`sg_RN_T_E`: `tag`, `u.v0.m_value`, `u.v1.m_cause`): what the value
    or the cause shows, whichever it holds."""

    def held(self):
        return _carried(self.valobj)


@_guarded
def result_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    raw = _raw(valobj)
    tag, moved = _tag(raw)
    if moved:
        return "moved"
    if tag > 1:
        return INVALID
    word = "Ok" if tag == 0 else "Error"
    held = _carried(raw)
    said = _brief(held) if held is not None else None
    return "%s(%s)" % (word, said) if said else word


def _table(raw):
    """The entries and the length of a map or a set (`entries`, `ctrl`, `index`, `len`, `cap`,
    `mask`, `room`), checked. The entries lie one after the other in the order they were added,
    `len` of them: the control bytes only find them, and are not needed to list them."""
    length = _signed(raw, "len")
    room = _signed(raw, "cap")
    if length < 0 or room < 0 or length > room or room > 0x7FFFFFFF:
        raise _Invalid("len")
    entries = _member(raw, "entries")
    entry = entries.GetType().GetPointeeType()
    size = entry.GetByteSize()
    if length > 0:
        if size == 0:
            raise _Invalid("entry")
        base = entries.GetValueAsUnsigned(0)
        shown = min(length, max(MAX_CHILDREN, 1))
        _read(raw, base, 1)
        _read(raw, base + shown * size - 1, 1)
        _read(raw, base + length * size - 1, 1)
    return entries, length, entry, size


class TableProvider(_Items):
    """A `HashMap<K, V>` (`sg_MN_K_V`): each value under its key, `["ada"] = ...`, in the
    order the entries were added. A `HashSet<K>` (`sg_H_K`): its keys, `[0]`, `[1]`, ..."""

    def read(self):
        raw = self.valobj
        self.names = {}
        self.entries, self.length, entry, self.size = _table(raw)
        name = _type_name(raw)
        self.key_type = self.value_type = None
        self.value_at = 0
        for at in range(entry.GetNumberOfFields()):
            field = entry.GetFieldAtIndex(at)
            if field.GetName() == "m_key":
                self.key_type = field.GetType()
            elif field.GetName() == "m_value":
                self.value_type = field.GetType()
                self.value_at = field.GetOffsetInBytes()
        if self.key_type is None:
            raise _Invalid("entry")
        # A debug build names a `char` itself (`sg_char`); in the other it is told by the name
        # of the map.
        found = re.match(r"^sg_M(\d+)_", name)
        if found:
            key = name[found.end() : found.end() + int(found.group(1))]
            if key == "char" and self.key_type.GetName() != "sg_char":
                self.key_type = _char_type(raw)
            if name[found.end() + int(found.group(1)) + 1 :] == "char" and self.value_type.GetName() != "sg_char":
                self.value_type = _char_type(raw)
        elif name == "sg_H_char" and self.key_type.GetName() != "sg_char":
            self.key_type = _char_type(raw)

    def key(self, at, name):
        return self.entries.CreateChildAtOffset(name, at * self.size, self.key_type)

    def item(self, at):
        if self.value_type is None:
            return self.key(at, "[%d]" % at)
        return self.entries.CreateChildAtOffset(self.name(at), at * self.size + self.value_at, self.value_type)

    def name(self, at):
        """The name of the child of an entry of a map: its key when the key is said in a few
        words (a number, a text, a character), its place when not."""
        if at not in self.names:
            key = self.key(at, "key")
            said = key.GetSummary() or key.GetValue()
            self.names[at] = "[%s]" % said if said and len(said) <= 80 else "[entry %d]" % at
        return self.names[at]

    def get_child_index(self, name):
        if self.value_type is None:
            return _Items.get_child_index(self, name)
        for at in range(self.num_children()):
            if self.name(at) == name:
                return at
        return -1


@_guarded
def table_summary(valobj, internal_dict):
    if _is_null(valobj):
        return "null"
    _, length, _, _ = _table(_raw(valobj))
    return "len=%d" % length


@_guarded
def char_summary(valobj, internal_dict):
    """A `char` (`sg_char`, in a debug build)."""
    error = lldb.SBError()
    code = _raw(valobj).GetValueAsUnsigned(error)
    return INVALID if error.Fail() else _char(code)


def _counts(valobj, address):
    """The owners of a `shared` value and those that look at it with `weak`: the two counts
    in the 16 bytes in front of it, among the second of which the owners together are one."""
    data = _read(valobj, address - 16, 16) if address >= 16 else b""
    order = "little" if valobj.GetProcess().GetByteOrder() == lldb.eByteOrderLittle else "big"
    strong, weak = int.from_bytes(data[:8], order), int.from_bytes(data[8:], order)
    if not (0 <= strong < 1 << 40) or not (0 < weak < 1 << 40):
        raise _Invalid("counts")
    return strong, weak


@_guarded
def shared_summary(valobj, internal_dict):
    """A `shared` value (`sg_SH_T`, `sg_SC_T`) or a `weak` one (`sg_WK_T`, `sg_WC_T`), which a
    debug build names: the counts in front of what it points at."""
    raw = _raw(valobj)
    error = lldb.SBError()
    address = raw.GetValueAsUnsigned(error)
    if error.Fail():
        return INVALID
    if address == 0:
        return "null"
    strong, weak = _counts(raw, address)
    looks = re.match(r"^sg_W[KC]_", raw.GetType().GetName() or "") is not None
    if strong == 0:
        # Its owners are gone; the block is kept for those that still look at it.
        return "weak, gone" if looks else INVALID
    return "%sowners=%d weak=%d" % ("weak, " if looks else "", strong, weak - 1)


def _sg_field(name):
    """The name SG gives a variable the C has as `v_name` or `v_name_7`; None for what the C
    computes on the way."""
    if not name.startswith("v_") or len(name) < 3:
        return None
    return re.sub(r"_\d+$", "", name[2:]) or name[2:]


def _polled(valobj):
    """The frames of `async` functions that are running on the thread: where the `sg_f` of
    each frame of the stack points."""
    found = set()
    thread = valobj.GetThread()
    if not thread.IsValid():
        thread = valobj.GetProcess().GetSelectedThread()
    for at in range(min(thread.GetNumFrames(), 256)):
        frame = thread.GetFrameAtIndex(at)
        if (frame.GetFunctionName() or "").startswith("a_poll_"):
            pointer = frame.FindVariable("sg_f")
            if pointer.IsValid():
                found.add(pointer.GetValueAsUnsigned(0))
    found.discard(0)
    return found


def _awaited(frame_value):
    """The frame of the function an `async` function awaits now, which lies inside its own
    (`sg_u`): the one a frame of the stack runs on. None when it awaits none, or one that is
    not running (the C does not say which of `sg_u` it is then)."""
    union = frame_value.GetChildMemberWithName("sg_u")
    if not union.IsValid():
        return None
    polled = None
    for at in range(min(union.GetNumChildren(), 256)):
        child = union.GetChildAtIndex(at)
        if not (child.GetType().GetName() or "").startswith("F_"):
            continue
        if polled is None:
            polled = _polled(frame_value)
        if child.GetLoadAddress() in polled:
            return child
    return None


class FrameProvider(_Fields):
    """The frame of an `async` function (`F_name`), where its parameters and variables lie:
    each by the name SG gives it, without what the C computes on the way (`sg_t4`) and the
    place it goes on from (`sg_state`); and the frame of the function it awaits, as `awaits`."""

    def read(self):
        raw = self.valobj
        out, taken = [], {}
        for at in range(min(raw.GetNumChildren(), 4096)):
            child = raw.GetChildAtIndex(at)
            field = child.GetName() or ""
            name = _sg_field(field)
            if name is None:
                continue
            # Two variables of one name, of two blocks: the second keeps its number.
            if name in taken:
                name = field[2:]
            taken[name] = True
            renamed = child.CreateChildAtOffset(name, 0, child.GetType()) if child.GetAddress().IsValid() else child
            out.append(renamed if renamed.IsValid() else child)
        awaited = _awaited(raw)
        if awaited is not None:
            renamed = awaited.CreateChildAtOffset("awaits", 0, awaited.GetType())
            out.append(renamed if renamed.IsValid() else awaited)
        return out


def rc_command(debugger, command, result, internal_dict):
    """sg-rc <expression>: the counts in front of a `shared` value. The expression gives the
    pointer the C has for it (`v_node_3`, `v_list_1.ptr[0]`)."""
    target = debugger.GetSelectedTarget()
    frame = target.GetProcess().GetSelectedThread().GetSelectedFrame()
    value = frame.EvaluateExpression(command) if frame.IsValid() else target.EvaluateExpression(command)
    if not value.IsValid() or value.GetError().Fail() or not value.GetType().IsPointerType():
        result.SetError("sg-rc: `%s` is not a pointer to a `shared` value" % command.strip())
        return
    address = value.GetValueAsUnsigned(0)
    if address == 0:
        result.AppendMessage("null")
        return
    # The counts lie in the 16 bytes in front of the value: the owners, and those that look
    # at it with `weak`, among which the owners together count as one.
    error = lldb.SBError()
    process = target.GetProcess()
    strong = process.ReadUnsignedFromMemory(address - 16, 8, error) if address >= 16 else 0
    weak = process.ReadUnsignedFromMemory(address - 8, 8, error) if address >= 16 else 0
    if address < 16 or error.Fail() or not (0 < strong < 1 << 40) or not (0 < weak < 1 << 40):
        result.AppendMessage("%s: no counts in front of it: not a `shared` value, or one that is gone" % INVALID)
        return
    result.AppendMessage("owners=%d weak=%d" % (strong, weak - 1))


def char_command(debugger, command, result, internal_dict):
    """sg-char <expression>: a number as the `char` it is. A `char` of sg is a `uint32_t` in C,
    as a `uint` is, so a variable that holds one is shown as a number."""
    target = debugger.GetSelectedTarget()
    frame = target.GetProcess().GetSelectedThread().GetSelectedFrame()
    value = frame.EvaluateExpression(command) if frame.IsValid() else target.EvaluateExpression(command)
    error = lldb.SBError()
    code = value.GetValueAsUnsigned(error) if value.IsValid() and not value.GetError().Fail() else 0
    if not value.IsValid() or value.GetError().Fail() or error.Fail():
        result.SetError("sg-char: `%s` is not a number" % command.strip())
        return
    result.AppendMessage("%s U+%04X" % (_char(code), code) if _char(code) != INVALID else "%s: %d is no character of Unicode" % (INVALID, code))


def locals_command(debugger, command, result, internal_dict):
    """sg-locals: the parameters and the variables of the frame, without what the C computes
    on the way (`sg_t4`, `sg_t5`). In an `async` function they lie in its frame, `sg_f`."""
    frame = debugger.GetSelectedTarget().GetProcess().GetSelectedThread().GetSelectedFrame()
    if not frame.IsValid():
        result.SetError("sg-locals: no frame is selected")
        return
    # Those in scope where the frame is, as `frame variable` lists them: a pattern given to
    # `frame variable` would list those of the other blocks of the function too.
    names = []
    for value in frame.GetVariables(True, True, False, True):
        name = value.GetName() or ""
        if name == "sg_f" and (frame.GetFunctionName() or "").startswith("a_poll_"):
            # An `async` function: its variables are the fields of its frame.
            held = value.GetNonSyntheticValue()
            for at in range(min(held.GetNumChildren(), 4096)):
                field = held.GetChildAtIndex(at).GetName() or ""
                if _sg_field(field) is not None:
                    names.append("sg_f->" + field)
            awaited = _awaited(held)
            if awaited is not None:
                names.append("sg_f->sg_u." + awaited.GetName())
        elif name.startswith("v_") and name not in names:
            names.append(name)
    if names:
        debugger.GetCommandInterpreter().HandleCommand("frame variable " + " ".join(names), result)


# ---- a stop where a debug build panics (`sg_panic_stop`) ----

_PANIC_NAME = "sg_panic"
_PANIC_FUNCTION = "sg_panic_stop"


def _panic_targets(debugger):
    """The target new targets are made after, and every target there is."""
    targets = [debugger.GetDummyTarget()]
    for at in range(debugger.GetNumTargets()):
        targets.append(debugger.GetTargetAtIndex(at))
    return [target for target in targets if target.IsValid()]


def _panic_stops(target):
    found = lldb.SBBreakpointList(target)
    target.FindBreakpointsByName(_PANIC_NAME, found)
    return [found.GetBreakpointAtIndex(at) for at in range(found.GetSize())]


def _panic_stop(debugger, on):
    for target in _panic_targets(debugger):
        stops = _panic_stops(target)
        if on and not stops:
            stop = target.BreakpointCreateByName(_PANIC_FUNCTION)
            stop.AddName(_PANIC_NAME)
        for stop in [] if on else stops:
            target.BreakpointDelete(stop.GetID())


def panic_command(debugger, command, result, internal_dict):
    """sg-panic-stop on|off: whether a debug build stops where it panics, on `sg_panic_stop`,
    which every panic calls first. On when this file is loaded."""
    word = command.strip()
    if word not in ("on", "off"):
        result.SetError("sg-panic-stop: `on` or `off`")
        return
    _panic_stop(debugger, word == "on")


# ---- the names of functions in a stack ----

_FRAME_FORMATS = {}
_NAME_WITH_ARGS = "${function.name-with-args}"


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
    this = frame.FindVariable("v_this")
    if not this.IsValid():
        return None
    ty = this.GetType().GetCanonicalType()
    if ty.IsPointerType():
        ty = ty.GetPointeeType()
    name = ty.GetUnqualifiedType().GetName() or ""
    name = name[7:] if name.startswith("struct ") else name
    return name[2:] if name.startswith(("S_", "E_")) and len(name) > 2 else None


# The bytes of the name of a test that are read, its end counted.
_MOST_NAME = 512


def _test_name(frame, number):
    """The name of the test `number`, from the table of tests the program has."""
    found = frame.GetThread().GetProcess().GetTarget().FindGlobalVariables("sg_tests", 1)
    if found.GetSize() == 0:
        return None
    entry = found.GetValueAtIndex(0).GetChildAtIndex(number)
    name = entry.GetChildMemberWithName("name")
    error = lldb.SBError()
    address = name.GetValueAsUnsigned(error)
    if error.Fail() or address == 0:
        return None
    # In quotes as a text is shown: what the program holds there is not written as it is.
    try:
        text = frame.GetThread().GetProcess().ReadCStringFromMemory(address, _MOST_NAME, error)
    except Exception:  # noqa: BLE001
        return None
    if error.Fail() or text is None:
        return None
    data = text.encode("utf-8", "replace")
    return _quoted(data, len(data) >= _MOST_NAME - 1)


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
        if rest.endswith("_body") and frame.GetParent().IsValid() and frame.GetParent().GetFunctionName() == name[:-5]:
            rest = rest[:-5]
    elif name.startswith("a_poll_"):
        rest = name[7:]
    elif re.match(r"^t_\d+$", name):
        test = _test_name(frame, int(name[2:]))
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


def frame_function(frame, internal_dict):
    """What a line of the stack says of a frame's function: lldb's own words, with the name
    SG gives the function in place of C's."""
    try:
        name = frame.GetFunctionName() or ""
        stream = lldb.SBStream()
        error = lldb.SBError()
        frame.GetDescriptionWithFormat(lldb.SBFormat(_NAME_WITH_ARGS, error), stream)
        said = stream.GetData() or name
        shown = sg_function(name, frame)
        if shown is None:
            return said
        return shown + said[len(name) :] if said.startswith(name) else shown
    except Exception:  # noqa: BLE001
        return frame.GetFunctionName() or ""


def _frame_names(debugger, on):
    """Sets the lines of a stack to name functions as SG does, or gives lldb's own back. Only
    the part of the format that names the function is changed, so a format the user wrote is
    kept; a version of lldb that cannot write its own words for a frame is left as it is."""
    if not (hasattr(lldb.SBFrame, "GetDescriptionWithFormat") and hasattr(lldb, "SBFormat")):
        return False
    instance = debugger.GetInstanceName()
    for setting in ("frame-format", "thread-format"):
        if on and setting not in _FRAME_FORMATS:
            values = lldb.SBDebugger.GetInternalVariableValue(setting, instance)
            text = values.GetStringAtIndex(0) if values.GetSize() > 0 else ""
            if _NAME_WITH_ARGS in text:
                _FRAME_FORMATS[setting] = text
                ours = text.replace(_NAME_WITH_ARGS, "${script.frame:%s.frame_function}" % __name__)
                lldb.SBDebugger.SetInternalVariable(setting, ours, instance)
        elif not on and setting in _FRAME_FORMATS:
            lldb.SBDebugger.SetInternalVariable(setting, _FRAME_FORMATS.pop(setting), instance)
    return True


def frames_command(debugger, command, result, internal_dict):
    """sg-frame-names on|off: whether the stack names a function as SG does (`shapes.area`)
    or as the C does (`f_6shapes_area`). On when this file is loaded."""
    word = command.strip()
    if word not in ("on", "off"):
        result.SetError("sg-frame-names: `on` or `off`")
        return
    if not _frame_names(debugger, word == "on"):
        result.SetError("sg-frame-names: this lldb cannot write a frame with a format of its own")


def __lldb_init_module(debugger, internal_dict):
    module = __name__
    run = debugger.HandleCommand
    # The types of C that sg writes, by their names. A type the program itself names in C
    # (`extern`) and that starts as one of these is shown as it is when it has none of the
    # fields looked for.
    summaries = [
        ("^sg_string$", "string_summary", False),
        ("^sg_str$", "str_summary", False),
        ("^sg_L_.+$", "list_summary", True),
        ("^sg_V_.+$", "slice_summary", True),
        ("^sg_A[0-9]+_.+$", "array_summary", True),
        ("^sg_O_.+$", "option_summary", True),
        ("^sg_R[0-9]+_.+$", "result_summary", True),
        ("^sg_[MH][0-9]*_.+$", "table_summary", True),
        ("^E_.+$", "enum_summary", True),
        ("^sg_(SH|SC|WK|WC)_.+$", "shared_summary", True),
        (_TUPLE.pattern, "tuple_summary", False),
    ]
    for pattern, function, expand in summaries:
        run('type summary add -w sg -x "%s" %s -F %s.%s' % (pattern, "-e" if expand else "", module, function))
    # A `char` is its summary alone: the number under it is not written beside it.
    run('type summary add -w sg -v -x "^sg_char$" -F %s.char_summary' % module)
    providers = [
        ("^sg_[LV]_.+$", "ListProvider"),
        ("^sg_A[0-9]+_.+$", "ArrayProvider"),
        ("^sg_O_.+$", "OptionProvider"),
        ("^sg_R[0-9]+_.+$", "ResultProvider"),
        ("^sg_[MH][0-9]*_.+$", "TableProvider"),
        ("^E_.+$", "EnumProvider"),
        ("^(S_|sg_E_[MH]).+$", "StructProvider"),
        (_TUPLE.pattern, "TupleProvider"),
        ("^F_.+$", "FrameProvider"),
    ]
    for pattern, provider in providers:
        run('type synthetic add -w sg -x "%s" -l %s.%s' % (pattern, module, provider))
    run("type category enable sg")
    run("command script add -o -f %s.rc_command sg-rc" % module)
    run("command script add -o -f %s.char_command sg-char" % module)
    run("command script add -o -f %s.locals_command sg-locals" % module)
    run("command script add -o -f %s.panic_command sg-panic-stop" % module)
    run("command script add -o -f %s.frames_command sg-frame-names" % module)
    _panic_stop(debugger, True)
    _frame_names(debugger, True)
