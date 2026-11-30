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
# Two things the types of C do not say, and a command for each: `sg-rc <expression>` gives the
# counts in front of a `shared` value, which is a plain pointer in C, and `sg-char <expression>`
# the `char` a number is, a `char` being a `uint32_t` as a `uint` is (inside a list, an array,
# a map or a `char?` it is shown as a character, since their types name it). A value that was
# moved out is told only of an enum and a `Result`; a moved text, list or map is left empty or
# as it was. `frame variable --raw` shows a value as the C has it.
#
# `sg-locals` shows the parameters and the variables of the frame without what the C computes
# on the way (`sg_t4`): `frame variable` of the names that start as a name of SG does.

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
        if re.match(r"^sg_[LV]_char$", _type_name(raw)):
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
    if code < 32 or code == 127:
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


def _tag(raw):
    """The tag of an enum or a `Result`, and whether it says the value was moved out: an enum
    that carries values, or a `Result`, is left with 255 where its value was taken."""
    tag = _unsigned(raw, "tag")
    carries = raw.GetChildMemberWithName("u").IsValid() or raw.GetChildMemberWithName("path").IsValid()
    return tag, carries and tag == _MOVED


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
    return "moved" if moved else "tag %d" % tag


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
        found = re.match(r"^sg_M(\d+)_", name)
        if found:
            key = name[found.end() : found.end() + int(found.group(1))]
            if key == "char":
                self.key_type = _char_type(raw)
            if name[found.end() + int(found.group(1)) + 1 :] == "char":
                self.value_type = _char_type(raw)
        elif name == "sg_H_char":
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
        if (name.startswith("v_") or name == "sg_f") and name not in names:
            names.append(name)
    if names:
        debugger.GetCommandInterpreter().HandleCommand("frame variable " + " ".join(names), result)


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
    ]
    for pattern, function, expand in summaries:
        run('type summary add -w sg -x "%s" %s -F %s.%s' % (pattern, "-e" if expand else "", module, function))
    providers = [
        ("^sg_[LV]_.+$", "ListProvider"),
        ("^sg_A[0-9]+_.+$", "ArrayProvider"),
        ("^sg_O_.+$", "OptionProvider"),
        ("^sg_R[0-9]+_.+$", "ResultProvider"),
        ("^sg_[MH][0-9]*_.+$", "TableProvider"),
        ("^E_.+$", "EnumProvider"),
        ("^(S_|sg_E_[MH]).+$", "StructProvider"),
    ]
    for pattern, provider in providers:
        run('type synthetic add -w sg -x "%s" -l %s.%s' % (pattern, module, provider))
    run("type category enable sg")
    run("command script add -o -f %s.rc_command sg-rc" % module)
    run("command script add -o -f %s.char_command sg-char" % module)
    run("command script add -o -f %s.locals_command sg-locals" % module)
